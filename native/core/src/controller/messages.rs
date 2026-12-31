//! The message pipeline (`Controller._processMessage` and its callers in [`controller.py`]): a
//! typed message (`/run/send_message_box`) and the text the microphone, the speaker and OCR
//! recognise go through the same steps.
//!
//! word filter (recognised text only) → repeat check → speech of the original → translation →
//! readings → chatbox → speech of the translation → VR overlay → clipboard (microphone only) →
//! the UI → WebSocket → the conversation log → translation history.
//!
//! A chatbox line that goes through a plugin leaves its place: the plugin runs beside the steps
//! after it, and the line is sent, and the UI told how that went, before the translation history.
//!
//! Only a typed message and the microphone's text are spoken. The translation is spoken before
//! the VR overlay because drawing the overlay's picture takes tens of milliseconds (#556).
//!
//! Every output runs on its own: one that fails is reported (`/run/message_output_error`,
//! `MESSAGE_OUTPUT_FAILED`) and the others still run. Nothing here writes the user's text to the
//! diagnostic log; the conversation log is written only while the user has it on.
//!
//! Other areas use [`Core::deliver_transcription`] (recognition and OCR), and get the
//! messages through the hooks of [`MessageHooks`] (the VR overlay and speech), which do
//! nothing until those areas set them.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

pub mod plan;
pub(crate) mod lang_detect;
pub(crate) mod local_sinks;
pub(crate) mod regex_lite;
pub(crate) mod utility;
pub use utility::{
    AudioDelayLine, SCREEN_REGION_MAX_LONG_EDGE, apply_gain_db, crop_and_bound_bgr, mix_pcm_f32,
};

use super::routes::{Builder, WAIT};
use super::{ok, Core};
use crate::errors::{ErrorReply, UiErrorCode};
use crate::plugin::{Branch, Fault, MAX_CHAIN_TIMEOUT, StageCache};
use crate::protocol::Reply;
use serde_json::{json, Map, Value};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::Instant;
use astarot_ocr_runtime::pipeline::Reading;
use astarot_transcription::diagnostics::{Event as Diagnosed, Stage};
use astarot_translation::transliteration::Tokenizer;
use crate::config::{MessageFormat, Setting, TabSlots, keys};

// ------------------------------------------------------------------------- readings

/// The analyzer of the readings for the settings' environment.
pub type ReadingsSource = Arc<dyn Fn(&crate::config::Environment) -> Arc<dyn Tokenizer> + Send + Sync>;

/// The SudachiDict system dictionary inside the shipped files (decision 3 in
/// `docs/records/core-integration.md`).
pub const READINGS_DICTIONARY: &str = "build/sudachi/system.dic";

/// Sudachi with the dictionary shipped beside the app, opened on the first message that asks
/// for readings. Without it messages go out without readings.
pub fn shipped_readings(env: &crate::config::Environment) -> Arc<dyn Tokenizer> {
    Arc::new(astarot_translation::transliteration::sudachi::SudachiFile::new(crate::resources::locate(
        &env.app_dir,
        READINGS_DICTIONARY,
    )))
}

// ------------------------------------------------------------------------- directions

/// What differs between the directions of the pipeline (`MessageDirectionSpec`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// "mic", "speaker", "ocr" or "chat" (history, log lines, failures).
    pub kind: &'static str,
    pub word_filter: bool,
    /// `Some(true)` checks repeats of sent messages, `Some(false)` of received ones.
    pub repeat_of_sent: Option<bool>,
    /// The own languages translate to every enabled target (mic, chat); else the first own
    /// language is the target (speaker, OCR).
    pub multi_target: bool,
    /// Readings of the original when the own language is Japanese (mic, chat); else when the
    /// detected language is.
    pub readings_by_own_language: bool,
    pub vram_code: UiErrorCode,
    pub vram_notification: &'static str,
    /// The switch that must be on for the outputs; `None` for always.
    pub feature: Option<Setting<bool>>,
    /// The switch that sends to the chatbox; `None` never sends (OCR, the other party).
    pub chatbox: Option<Setting<bool>>,
    /// "SEND" or "RECEIVED" (the format parts).
    pub format: &'static str,
    pub overlay_direction: &'static str,
    /// The pipeline draws the message on the VR small log (the other party's speech only).
    pub small_log: bool,
    pub clipboard: bool,
    pub websocket_type: &'static str,
    pub log_prefix: &'static str,
    /// The `run_mapping` name the result is pushed on; `None` returns it instead.
    pub push: Option<&'static str>,
    pub payload_source: Option<&'static str>,
    /// The pipeline draws the message on the VR large log; realtime captions draw their own rows
    /// there.
    pub large_log: bool,
    /// Realtime recognition: delivery outcomes in the result.
    pub realtime: bool,
}

pub const MIC: Spec = Spec {
    kind: "mic",
    word_filter: true,
    repeat_of_sent: Some(true),
    multi_target: true,
    readings_by_own_language: true,
    vram_code: UiErrorCode::TranslationVramMic,
    vram_notification: "error_translation_mic_vram_overflow",
    feature: Some(keys::ENABLE_TRANSCRIPTION_SEND),
    chatbox: Some(keys::SEND_MESSAGE_TO_VRC),
    format: "SEND",
    overlay_direction: "send",
    small_log: false,
    clipboard: true,
    websocket_type: "SENT",
    log_prefix: "[SENT]",
    push: Some("transcription_mic"),
    payload_source: None,
    large_log: true,
    realtime: false,
};

pub const SPEAKER: Spec = Spec {
    kind: "speaker",
    word_filter: true,
    repeat_of_sent: Some(false),
    multi_target: false,
    readings_by_own_language: false,
    vram_code: UiErrorCode::TranslationVramSpeaker,
    vram_notification: "error_translation_speaker_vram_overflow",
    feature: Some(keys::ENABLE_TRANSCRIPTION_RECEIVE),
    chatbox: Some(keys::SEND_RECEIVED_MESSAGE_TO_VRC),
    format: "RECEIVED",
    overlay_direction: "receive",
    small_log: true,
    clipboard: false,
    websocket_type: "RECEIVED",
    log_prefix: "[RECEIVED]",
    push: Some("transcription_speaker"),
    payload_source: None,
    large_log: true,
    realtime: false,
};

/// Realtime recognition updates its own caption rows on the large log; it returns the result.
/// The small log shows a final of the game audio as it shows a message, once translated (#447).
pub const REALTIME_MIC: Spec = Spec {
    repeat_of_sent: None,
    readings_by_own_language: false,
    feature: None,
    push: None,
    websocket_type: "REALTIME_MIC",
    large_log: false,
    realtime: true,
    ..MIC
};

pub const REALTIME_SPEAKER: Spec = Spec {
    repeat_of_sent: None,
    feature: None,
    chatbox: None,
    push: None,
    websocket_type: "REALTIME_SPEAKER",
    large_log: false,
    realtime: true,
    ..SPEAKER
};

/// OCR reads the other party: never to the chatbox, only the large log.
pub const OCR: Spec = Spec {
    kind: "ocr",
    repeat_of_sent: None,
    feature: Some(keys::ENABLE_OCR_CAPTURE),
    chatbox: None,
    small_log: false,
    log_prefix: "[OCR]",
    push: Some("transcription_ocr"),
    payload_source: Some("ocr"),
    ..SPEAKER
};

/// Active text emitted by a resident `text.input` plugin node (ADR-034, Decision 9).
/// Strictly receiver-side: word-filtered, never routed to Chatbox or speech synthesis.
pub const PLUGIN_INPUT: Spec = Spec {
    kind: "plugin_input",
    word_filter: true,
    repeat_of_sent: None,
    feature: None,
    chatbox: None,
    small_log: false,
    large_log: true,
    log_prefix: "[PLUGIN]",
    push: Some("transcription_plugin"),
    payload_source: Some("plugin_input"),
    ..SPEAKER
};

pub const CHAT: Spec = Spec {
    kind: "chat",
    word_filter: false,
    repeat_of_sent: None,
    vram_code: UiErrorCode::TranslationVramChat,
    vram_notification: "error_translation_chat_vram_overflow",
    feature: None,
    clipboard: false,
    websocket_type: "CHAT",
    log_prefix: "[CHAT]",
    push: None,
    ..MIC
};

const FOCUSED_TEXT_INPUT: Spec = Spec {
    kind: "focused_text_input",
    word_filter: true,
    log_prefix: "[Keyboard]",
    payload_source: Some("focused_text_input"),
    ..CHAT
};

fn keyboard_node(source: &str) -> Option<&str> {
    source.strip_prefix("focused_text_input:").or_else(|| source.strip_prefix("trimasel_input:"))
}

/// Confirmed text received from TRIMASEL over local IPC (ADR-044).
/// Treated as the user's own outgoing text input, word-filtered, and routed strictly along
/// enabled graph paths from the active `core.trimasel_input` node.
pub const TRIMASEL_INPUT: Spec = Spec {
    kind: "trimasel_input",
    word_filter: true,
    log_prefix: "[TRIMASEL]",
    payload_source: Some("trimasel_input"),
    ..CHAT
};

impl Spec {
    /// The route switch (#1077, `ROUTE_SWITCHES`) of this direction's own chatbox: the user's voice
    /// and typed chat. The other party's speech sent on has none (`SEND_RECEIVED_MESSAGE_TO_VRC`).
    pub(crate) fn chatbox_route(&self) -> Option<&'static str> {
        match (self.kind, self.format) {
            ("mic", "SEND") => Some("mic_chatbox"),
            ("chat", "SEND") => Some("chat_chatbox"),
            _ => None,
        }
    }

    /// Where the direction's text comes from, for the settings a workflow gives each source.
    pub(crate) fn source(&self) -> plan::node_values::TextSource {
        use plan::node_values::TextSource;
        match self.kind {
            "mic" => TextSource::Mic,
            "speaker" => TextSource::Speaker,
            "ocr" | "plugin_input" => TextSource::Ocr,
            _ => TextSource::Chat,
        }
    }

    /// The route switch (#1077) of the other party's subtitles on the VR logs: their voice and their
    /// chatbox. The user's own lines on the large log have none.
    pub(crate) fn caption_route(&self) -> Option<&'static str> {
        match self.kind {
            "speaker" => Some("speaker_caption"),
            "ocr" => Some("ocr_caption"),
            _ => None,
        }
    }
}

/// Where recognised text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Mic,
    Speaker,
    Ocr,
}

/// Text a recognition or OCR produced.
#[derive(Clone, Debug, Default)]
pub struct Recognized {
    pub text: String,
    /// The detected language by name (`Japanese`), if known.
    pub language: Option<String>,
    /// An id to carry to the UI (OCR: `transcription-ocr-<segment>`).
    pub id: Option<String>,
    /// How long the recognition took, for the latency line and the message's times.
    pub asr_ms: Option<u64>,
    /// How long chat reading took to read it, for the message's times.
    pub reading: Option<Reading>,
}

/// What is known of a message's way to the pipeline: its times are counted from the start of it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Upstream {
    Unknown,
    /// A realtime final, with when it arrived on speech's clock.
    Final { received_ns: i64 },
    /// A recorder's line, with how long its recognition took.
    Recognized { ms: u64 },
    /// A line read in the chat.
    Read(Reading),
}

impl Upstream {
    fn asr_ms(self) -> Option<u64> {
        if let Self::Recognized { ms } = self { Some(ms) } else { None }
    }
}

/// Recorder, OCR and submitted chat lines are complete at admission. The realtime
/// pipeline must explicitly mark a final. Never project the conversation JSON.
fn obs_caption(
    spec: &Spec,
    upstream: Upstream,
    outcomes: &[super::translation::Translated],
    speakers: &[String],
    allowed: impl Fn(Setting<bool>) -> bool,
) -> Option<Value> {
    if spec.realtime && !matches!(upstream, Upstream::Final { .. }) {
        return None;
    }
    let permitted = match spec.kind {
        "mic" => true,
        "chat" => allowed(keys::OBS_CHAT),
        "speaker" => allowed(keys::OBS_SPEAKER),
        "ocr" => allowed(keys::OBS_OCR),
        _ => false,
    };
    if !permitted {
        return None;
    }
    let translations: Vec<_> = outcomes
        .iter()
        .filter(|t| t.success && t.provenance == "translated" && !t.text.trim().is_empty())
        .map(|t| &t.text)
        .collect();
    if translations.is_empty() {
        return None;
    }
    Some(json!({"type":spec.websocket_type, "translation":translations, "speakers":speakers}))
}

/// Whether a message may still be published (a stop or a mute after it was admitted).
pub type Guard = Arc<dyn Fn() -> bool + Send + Sync>;

// ------------------------------------------------------------------------- hooks

/// The log of the VR overlay a message goes to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayLog {
    Small,
    #[default]
    Large,
}

/// A message for the VR overlay (`createOverlayImageSmallLog`, `publishMessageOverlayLargeLog`).
/// The overlay area decides whether it can show it.
#[derive(Clone, Debug, Default)]
pub struct OverlayMessage {
    pub log: OverlayLog,
    pub kind: &'static str,
    /// "send" or "receive".
    pub direction: &'static str,
    /// `None` when only translations are shown.
    pub message: Option<String>,
    pub source_language: Option<String>,
    pub translations: Vec<String>,
    /// The destination languages by slot (`language_payload`).
    pub languages: Value,
    pub transliteration_message: Value,
    pub transliteration_translations: Value,
    /// Only the translations are shown: the setting as the message was admitted with it, not as
    /// it is when the log is drawn.
    pub only_translated: bool,
    /// Who spoke a realtime final of the game audio, by the speech server's labels (#447).
    pub speakers: Vec<String>,
    /// The realtime session the labels belong to, whose names the user gave.
    pub session: Option<String>,
    /// Optional deadline for redrawing a partial realtime caption before it expires.
    pub(crate) redraw_until: Option<std::time::Instant>,
    /// Explicit target language list for realtime captions (when `languages` is not populated).
    pub(crate) target_languages: Vec<String>,
}

impl OverlayMessage {
    fn for_route(mut self, route: crate::config::RouteSwitch, translation_enabled: bool) -> Option<Self> {
        if !route.on {
            return None;
        }
        if translation_enabled && !route.translate {
            self.only_translated = false;
            self.translations.clear();
            self.transliteration_translations = Value::Array(Vec::new());
        } else if self.only_translated {
            if self.translations.is_empty() {
                return None;
            }
            self.message = None;
            self.source_language = None;
        }
        Some(self)
    }

    /// Enabled destination languages in slot order: uses `target_languages` when set, otherwise
    /// reads the enabled entries from `languages` (`language_payload`).
    pub(crate) fn enabled_target_languages(&self) -> Vec<String> {
        if !self.target_languages.is_empty() {
            return self.target_languages.clone();
        }
        self.languages
            .as_object()
            .map(|slots| {
                slots
                    .values()
                    .filter(|slot| slot["enable"] == true)
                    .filter_map(|slot| slot["language"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Who spoke a realtime final (#447): the session its labels belong to and the labels, in the
/// order they spoke. Empty when the voices were not told apart.
#[derive(Clone, Debug, Default)]
pub(crate) struct Voices {
    pub session: String,
    pub speakers: Vec<String>,
    /// For a final of the listening device, how long its sound lasted as loud as the listening
    /// threshold (#1516), for proxy conversation, which does not take one with too little voice
    /// (#1561). `None` for the microphone and for a final the server did not place in the audio.
    pub voiced_ms: Option<u64>,
    /// For a final of the listening device, the vocabulary hint its session gave the model, which
    /// proxy conversation screens it against (#1508, #1561); empty when it gave none.
    pub hint: String,
}

/// What a realtime microphone final needs to become speech after its translation: the voice
/// settings when it arrived and the final itself.
pub(crate) struct MicVoice {
    pub snapshot: super::voice::MicVoiceSnapshot,
    pub update: astarot_tts::message_hook::TranscriptUpdate,
}

/// When a message reaches speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechStage {
    /// Before translation: the original only ("original" voice mode).
    Original,
    /// After translation and before the other outputs ("translated" voice mode). The chatbox goes
    /// before it, unless a plugin has yet to answer.
    Translated,
}

/// A message for speech (TTS and voice conversion; `_publishChatVoice`, `_publishMicVoice`).
#[derive(Clone, Debug)]
pub struct SpokenMessage {
    pub stage: SpeechStage,
    /// Source of this speech request, including individually wired keyboard inputs.
    pub kind: &'static str,
    pub id: Option<String>,
    pub message: String,
    pub translations: Vec<String>,
    pub success: Vec<bool>,
    /// "translated", "unsupported" or "failed" for each translation.
    pub provenance: Vec<&'static str>,
    /// The enabled target slots, in the order of `translations`.
    pub target_slots: Vec<String>,
    /// The slots the translations went to, as the message was admitted with them.
    pub destinations: TabSlots,
    pub translation_enabled: bool,
    /// The speech generation at admission (stamped by the receiver for typed chat): a stop or a
    /// settings change since then refuses the speech.
    pub voice_generation: Option<u64>,
    /// When the pipeline took the message, on the speech clock.
    pub started_ns: i64,
    pub file_run: Option<u64>,
    pub source_language: Option<String>,
}

/// An output the other areas plug in. `Err` reports a failed output.
pub type Hook<T> = Arc<dyn Fn(&T) -> Result<(), ()> + Send + Sync>;

/// Runs an output of a realtime final through its delivery (`output_progress`): the action
/// gives true when what it sent went out ([`astarot_transcription::realtime::delivery::Output`]).
pub(crate) type RunOutput<'a> = &'a dyn Fn(&mut dyn FnMut() -> bool) -> bool;

/// Only delivery has a deadline. A queued log picture still belongs to the session.
pub(crate) struct RealtimeOutput<'a> {
    pub send: RunOutput<'a>,
    pub valid: Guard,
}

/// The outbound hooks; unset ones do nothing.
#[derive(Clone, Default)]
pub struct MessageHooks {
    pub overlay: Option<Hook<OverlayMessage>>,
    pub speech: Option<Hook<SpokenMessage>>,
}

// ------------------------------------------------------------------------- state

/// The conversation log (`ConversationLogger`): one file per start under `logs/`, written only
/// while `LOGGER_FEATURE` is on, emptied past 10 MB.
#[derive(Default)]
struct ConversationLog {
    file: Option<(PathBuf, Option<File>)>,
    destination_error: Option<UiErrorCode>,
}

const LOG_LIMIT: u64 = 10 * 1024 * 1024;

impl ConversationLog {
    fn start(&mut self, directory: &Path) {
        let name = crate::local_time::conversation_log_name(&crate::local_time::now());
        self.file = Some((directory.join(name), None));
    }

    fn stop(&mut self) {
        self.file = None;
    }

    fn write(&mut self, text: &str) -> std::io::Result<bool> {
        let Some((path, file)) = self.file.as_mut() else { return Ok(false) };
        if file.is_none() {
            *file = Some(OpenOptions::new().create(true).append(true).open(&*path)?);
        }
        let handle = file.as_mut().expect("opened above");
        let line = format!("{} - log - INFO - {text}\n", crate::local_time::conversation_log_stamp(&crate::local_time::now()));
        if handle.metadata().map(|m| m.len()).unwrap_or(0) + line.len() as u64 > LOG_LIMIT {
            *handle = OpenOptions::new().create(true).write(true).truncate(true).open(&*path)?;
        }
        handle.write_all(line.as_bytes())?;
        Ok(true)
    }
}

/// The order messages reach the chatbox in (`model.chatbox_order`): a message admitted earlier
/// is not sent after a later one.
#[derive(Default)]
struct ChatboxOrder {
    sent: u64,
}

/// What became of a message at the chatbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chatbox {
    /// It went out.
    Sent,
    /// It was not sent at the last moment: a stop, or VRChat or its route turned off.
    Withheld,
    /// Message `newer`, admitted after it, had already gone out, so it was not sent (RR-10, #1999).
    Superseded { newer: u64 },
}

impl ChatboxOrder {
    /// Sends message `sequence` unless a later one already reached the chatbox. Only a message
    /// that went out moves the order on: one skipped at the last moment (a stop, VRChat turned
    /// off) leaves room for an earlier one still on its way, as Python did.
    fn send(&mut self, sequence: u64, send: impl FnOnce() -> std::io::Result<bool>) -> std::io::Result<Chatbox> {
        if sequence < self.sent {
            return Ok(Chatbox::Superseded { newer: self.sent });
        }
        let sent = send()?;
        if sent {
            self.sent = sequence;
            return Ok(Chatbox::Sent);
        }
        Ok(Chatbox::Withheld)
    }
}

/// A plugin at work on a chatbox line, beside the message's other outputs.
struct Transform {
    branch: Arc<Branch>,
    answer: std::io::Result<std::thread::JoinHandle<Result<String, Fault>>>,
}

impl Transform {
    fn start(branch: Branch, line: String, budget: std::time::Duration) -> Self {
        let branch = Arc::new(branch);
        let worker = Arc::clone(&branch);
        Self {
            branch,
            answer: std::thread::Builder::new()
                .name("chatbox-plugin".into())
                .spawn(move || worker.run_with_budget(&line, budget).map(|(out, _)| out)),
        }
    }

    /// Waits for the answer, for as long as [`Branch::run`] does. Without a thread there is none,
    /// and the line is not sent, as when the plugin fails.
    fn finish(self) -> (Arc<Branch>, Result<String, Fault>) {
        let answer = self.answer.map_err(|_| Fault::Exit).and_then(|worker| worker.join().unwrap_or(Err(Fault::Exit)));
        (self.branch, answer)
    }
}

/// A caption plugin chain running asynchronously beside the other outputs.
struct CaptionTask {
    branch: Arc<Branch>,
    transforms_translation: bool,
    answer: std::io::Result<std::thread::JoinHandle<Result<Vec<String>, Fault>>>,
}

impl CaptionTask {
    fn start(
        branch: Branch,
        inputs: Vec<String>,
        transforms_translation: bool,
        budget: std::time::Duration,
        alive: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        let branch = Arc::new(branch.with_cancel(alive));
        let worker = Arc::clone(&branch);
        Self {
            branch,
            transforms_translation,
            answer: std::thread::Builder::new()
                .name("caption-plugin".into())
                .spawn(move || {
                    let mut remaining = budget;
                    let mut outputs = Vec::with_capacity(inputs.len());
                    for input in inputs {
                        if input.trim().is_empty() {
                            outputs.push(String::new());
                            continue;
                        }
                        let (out, left) = worker.run_with_budget(&input, remaining)?;
                        remaining = left;
                        outputs.push(out);
                    }
                    Ok(outputs)
                }),
        }
    }

    fn finish(self) -> (Arc<Branch>, bool, Result<Vec<String>, Fault>) {
        let answer = self
            .answer
            .map_err(|_| Fault::Exit)
            .and_then(|worker| worker.join().unwrap_or(Err(Fault::Exit)));
        (self.branch, self.transforms_translation, answer)
    }
}

/// A pre-TTS plugin chain running asynchronously beside the other outputs (Tier 4, ADR-032).
struct TtsTask {
    branch: Arc<Branch>,
    stage: SpeechStage,
    answer: std::io::Result<std::thread::JoinHandle<Result<String, Fault>>>,
}

impl TtsTask {
    fn start(
        branch: Branch,
        stage: SpeechStage,
        text: String,
        budget: std::time::Duration,
    ) -> Self {
        let branch = Arc::new(branch);
        let worker = Arc::clone(&branch);
        Self {
            branch,
            stage,
            answer: std::thread::Builder::new()
                .name("tts-plugin".into())
                .spawn(move || worker.run_with_budget(&text, budget).map(|(out, _)| out)),
        }
    }

    fn finish(self) -> (Arc<Branch>, SpeechStage, Result<String, Fault>) {
        let answer = self
            .answer
            .map_err(|_| Fault::Exit)
            .and_then(|worker| worker.join().unwrap_or(Err(Fault::Exit)));
        (self.branch, self.stage, answer)
    }
}

/// An output-only sink plugin chain running asynchronously beside the other outputs.
struct SinkTask {
    cancelled: Arc<AtomicBool>,
    answer: Option<std::io::Result<std::thread::JoinHandle<Result<(), Fault>>>>,
}

impl SinkTask {
    fn start(
        branch: Branch,
        text: String,
        budget: std::time::Duration,
        alive: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let branch = branch.with_cancel(Arc::new(move || !flag.load(Ordering::Acquire) && alive()));
        Self {
            cancelled,
            answer: Some(
                std::thread::Builder::new()
                    .name("sink-plugin".into())
                    .spawn(move || branch.run_sink_with_budget(&text, budget)),
            ),
        }
    }

    fn finish(mut self) -> Result<(), Fault> {
        self.answer
            .take()
            .unwrap_or(Err(std::io::Error::other("sink task already finished")))
            .map_err(|_| Fault::Exit)
            .and_then(|worker| worker.join().unwrap_or(Err(Fault::Exit)))
    }
}

impl Drop for SinkTask {
    fn drop(&mut self) {
        if let Some(Ok(worker)) = self.answer.take() {
            self.cancelled.store(true, Ordering::Release);
            let _ = worker.join();
        }
    }
}

/// Concurrent typed lines can overlap while translation is pending.
struct ManualChat<'a>(&'a AtomicU64);

impl<'a> ManualChat<'a> {
    fn enter(count: &'a AtomicU64) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for ManualChat<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Maximum packed RGBA8 payload allowed for one screen-region frame (4 MiB, ADR-039).
pub const SCREEN_REGION_MAX_RGBA_BYTES: usize = 4 * 1024 * 1024;

/// A cropped, ADR-039-bounded single-shot BGR frame produced by `core.screen_region`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenRegionFrame {
    pub width: u32,
    pub height: u32,
    pub bgr: Vec<u8>,
}

impl ScreenRegionFrame {
    /// Crops a packed BGR image to normalized permille bounds and enforces ADR-039 1280 px & 4 MiB caps.
    pub fn crop_from_bgr(
        pixels: &[u8],
        width: u32,
        height: u32,
        region_permille: (u64, u64, u64, u64),
    ) -> Option<Self> {
        let (mut bgr, mut out_w, mut out_h) =
            utility::crop_and_bound_bgr(pixels, width, height, region_permille)?;
        let max_pixels = SCREEN_REGION_MAX_RGBA_BYTES / 4;
        let count = (out_w as usize).saturating_mul(out_h as usize);
        if count > max_pixels && count > 0 {
            let scale = (max_pixels as f64 / count as f64).sqrt();
            let nw = ((f64::from(out_w) * scale).floor() as u32).max(1);
            let nh = ((f64::from(out_h) * scale).floor() as u32).max(1);
            let mut down = vec![0u8; (nw as usize) * (nh as usize) * 3];
            for oy in 0..nh {
                let sy = ((u64::from(oy) * u64::from(out_h)) / u64::from(nh)) as u32;
                for ox in 0..nw {
                    let sx = ((u64::from(ox) * u64::from(out_w)) / u64::from(nw)) as u32;
                    let src_idx = ((sy as usize) * (out_w as usize) + (sx as usize)) * 3;
                    let dst_idx = ((oy as usize) * (nw as usize) + (ox as usize)) * 3;
                    down[dst_idx..dst_idx + 3].copy_from_slice(&bgr[src_idx..src_idx + 3]);
                }
            }
            bgr = down;
            out_w = nw;
            out_h = nh;
        }
        let frame = Self { width: out_w, height: out_h, bgr };
        frame.within_bounds().then_some(frame)
    }

    /// Whether this frame obeys ADR-039 dimension (<= 1280 px) and payload (<= 4 MiB RGBA8) caps.
    pub fn within_bounds(&self) -> bool {
        let Some(pixels) = (self.width as usize).checked_mul(self.height as usize) else {
            return false;
        };
        let Some(bgr_len) = pixels.checked_mul(3) else {
            return false;
        };
        let Some(rgba_len) = pixels.checked_mul(4) else {
            return false;
        };
        self.width > 0
            && self.height > 0
            && self.width.max(self.height) <= utility::SCREEN_REGION_MAX_LONG_EDGE
            && rgba_len <= SCREEN_REGION_MAX_RGBA_BYTES
            && self.bgr.len() == bgr_len
    }
}

type ScreenRegionImageHook = Arc<dyn Fn(&str, ScreenRegionFrame) + Send + Sync>;

/// At most one pending level check per source, even when a phrase stalls the worker.
struct LevelInputs {
    epoch: u64,
    peaks: [u32; 2],
}

/// What the pipeline keeps between messages.
#[derive(Default)]
pub(crate) struct Messages {
    #[cfg(test)]
    pub(super) receivers: Mutex<Vec<&'static str>>,
    hooks: RwLock<MessageHooks>,
    log: Mutex<ConversationLog>,
    language_revision: AtomicU64,
    manual_chat: AtomicU64,
    admitted: AtomicU64,
    chatbox: Mutex<ChatboxOrder>,
    previous_sent: Mutex<Option<String>>,
    previous_received: Mutex<Option<String>>,
    readings: OnceLock<Arc<dyn Tokenizer>>,
    no_readings_noted: AtomicBool,
    /// Original caption plugin branches for realtime finals awaiting `publish_caption`, keyed by
    /// `"{namespace}:{item_id}"`, so `publish_caption` serializes both VR draw and UI notification
    /// against rewire/disable of the exact branch that produced the transformed caption.
    realtime_caption_branches: Mutex<std::collections::HashMap<String, Arc<Branch>>>,
    utilities: utility::UtilityRuntime,
    trimasel_receiver: Mutex<Option<super::live::transport::trimasel::TrimaselInputServer>>,
    trimasel_seq: AtomicU64,
    self_ref: OnceLock<Weak<Core>>,
    level_inputs: Mutex<Option<LevelInputs>>,
    screen_region_hook: RwLock<Option<Arc<dyn Fn((u64, u64, u64, u64)) -> Option<String> + Send + Sync>>>,
    screen_region_image_hook: RwLock<Option<ScreenRegionImageHook>>,
}

/// The settings a message keeps from its admission to its last output (`MessageSnapshot`):
/// its translation, its outputs and, for a realtime final, its caption rows all use them.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub(crate) language_revision: u64,
    pub(crate) delivery_epoch: u64,
    /// Only partials require the same enabled log and an open route at admission.
    pub(crate) partial_log_epoch: Option<u64>,
    pub tab: String,
    pub source_language: Option<String>,
    /// The tab's own language.
    pub your: TabSlots,
    /// The tab's target languages.
    pub target: TabSlots,
    pub translation_enabled: bool,
    pub engine: String,
    pub weight: String,
    pub hiragana: bool,
    pub romaji: bool,
    pub send_only_translated: bool,
    pub overlay_only_translated: bool,
    pub format_parts: MessageFormat,
    pub multi_target: bool,
    pub history_generation: u64,
    /// Per-node custom translation instructions override (`None` inherits common settings).
    pub custom_instructions: Option<String>,
}

impl Snapshot {
    pub(crate) fn capture(core: &Core, spec: &Spec, language: Option<&str>) -> Snapshot {
        Self::capture_for(core, spec, language, None)
    }

    fn capture_for(core: &Core, spec: &Spec, language: Option<&str>, input: Option<&str>) -> Snapshot {
        // Read the epoch before any switches. A disable during admission must
        // invalidate this partial even if the log reopens before publication.
        let partial_log_epoch = spec.realtime.then(|| core.partial_log_epoch());
        let _guard = core.language_lock.lock().unwrap();
        let config = core.config();
        let generation = config.history_generation();
        let plan::DeliveryInputs { epoch: delivery_epoch, routes, tab, your, target, engine, available, custom_instructions } = core.delivery_inputs_for(spec.source(), input);
        let source = if spec.multi_target { &your } else { &target };
        let pushed_recognition = matches!(spec.kind, "mic" | "speaker") && spec.push.is_some();
        let source_language = if pushed_recognition {
            // Batch recognition may give text without a detected language.
            language.map(str::to_string)
        } else {
            language.map(str::to_string).or_else(|| source.first().map(|first| first.language.clone()))
        };
        let format_key =
            if spec.format == "SEND" { keys::SEND_MESSAGE_FORMAT_PARTS } else { keys::RECEIVED_MESSAGE_FORMAT_PARTS };
        Snapshot {
            source_language,
            language_revision: core.messages.language_revision.load(Ordering::Acquire),
            delivery_epoch,
            partial_log_epoch: partial_log_epoch.filter(|_| {
                spec.caption_route().is_none_or(|route| routes.get(route).on) && config.read(keys::OVERLAY_LARGE_LOG)
            }),
            engine,
            tab,
            your,
            target,
            translation_enabled: available && config.read(keys::ENABLE_TRANSLATION),
            weight: config.read(keys::CTRANSLATE2_WEIGHT_TYPE),
            hiragana: config.read(keys::CONVERT_MESSAGE_TO_HIRAGANA),
            romaji: config.read(keys::CONVERT_MESSAGE_TO_ROMAJI),
            send_only_translated: config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES),
            overlay_only_translated: config.read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES),
            format_parts: config.read(format_key),
            multi_target: spec.multi_target,
            history_generation: generation,
            custom_instructions,
        }
    }

    fn destinations(&self) -> &TabSlots {
        if self.multi_target {
            &self.target
        } else {
            &self.your
        }
    }

    /// The enabled destination slots, in order.
    fn target_slots(&self) -> Vec<String> {
        self.destinations().enabled().map(|(slot, _)| slot.to_owned()).collect()
    }

    /// The languages of the enabled destination slots, in order: the names the VR logs give the
    /// translations.
    pub(crate) fn target_languages(&self) -> Vec<String> {
        self.destinations().enabled().map(|(_, choice)| choice.language.clone()).collect()
    }
}

/// What a message is admitted with: its settings and its place in the chatbox order
/// (`MessageSnapshot.capture` and `chatbox_order.admit()`). A realtime final takes it when it
/// arrives, before it waits for translation (decision 80 in
/// `docs/records/core-integration.md`); other messages when the pipeline takes them.
#[derive(Clone, Debug)]
pub(crate) struct Admitted {
    plugin_input: Option<String>,
    pub interval: Option<(Instant, Instant)>,
    admitted_at: Instant,
    pub snapshot: Arc<Snapshot>,
    plan: Option<plan::Plan>,
    /// `None` for a direction that never sends to the chatbox.
    pub sequence: Option<u64>,
}

/// `messageFormatter`: the original and the translations joined as the format parts say.
pub fn format_message(parts: &MessageFormat, translations: &[String], message: &str) -> String {
    let message_part = format!("{}{message}{}", parts.message.prefix, parts.message.suffix);
    let translation = &parts.translation;
    let translation_part = format!("{}{}{}", translation.prefix, translations.join(&translation.separator), translation.suffix);
    if !translations.is_empty() && !message.is_empty() {
        if parts.translation_first {
            format!("{translation_part}{}{message_part}", parts.separator)
        } else {
            format!("{message_part}{}{translation_part}", parts.separator)
        }
    } else if !translations.is_empty() {
        translation_part
    } else {
        message_part
    }
}

/// A word of the filter appears in the text (`KeywordProcessor.extract_keywords`): case is
/// ignored, and a word made of letters, digits or `_` must not be part of a longer such word.
pub fn word_filtered(words: &Value, text: &str) -> bool {
    let word_char = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let haystack: Vec<char> = text.to_lowercase().chars().collect();
    for word in words.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let needle: Vec<char> = word.to_lowercase().chars().collect();
        if needle.is_empty() || needle.len() > haystack.len() {
            continue;
        }
        for start in 0..=haystack.len() - needle.len() {
            if haystack[start..start + needle.len()] != needle[..] {
                continue;
            }
            let before = start.checked_sub(1).map(|i| haystack[i]);
            let after = haystack.get(start + needle.len()).copied();
            let starts_word = needle.first().is_some_and(|c| word_char(*c));
            let ends_word = needle.last().is_some_and(|c| word_char(*c));
            let left = !(starts_word && before.is_some_and(word_char));
            let right = !(ends_word && after.is_some_and(word_char));
            if left && right {
                return true;
            }
        }
    }
    false
}

/// What happens to a recognized microphone line while the user checks each line before it is
/// sent (#1622).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MicLineCheck {
    /// It waits in the message box, to be sent from there as typed text.
    Held,
    /// The word filter takes it, as it takes a line while lines are not checked.
    Filtered,
}

/// The row of a microphone line that waits in the message box for the user to send it (#1622):
/// its text, no translations, and why it was not sent.
pub(super) fn held_line(message: &str, id: Option<&str>) -> Value {
    let mut held = json!({
        "original": { "message": message, "transliteration": [] },
        "translations": [],
        "delivery_reason": "held",
    });
    if let Some(id) = id {
        held["id"] = json!(id);
    }
    held
}

/// The slots as the setting stores them: what the overlay and the WebSocket clients get.
fn language_payload(languages: &TabSlots) -> Value {
    languages.to_value()
}

// ------------------------------------------------------------------------- the pipeline

impl Core {
    #[cfg(test)]
    pub(super) fn received_by(&self, receiver: &'static str) {
        self.messages.receivers.lock().unwrap().push(receiver);
    }

    /// Cut off recognition and translation before the per-switch stop requests
    /// wait behind starts. Keep independent chat and OCR inputs available.
    pub fn begin_recognition_translation_stop(&self) {
        use super::audio_devices::Source;
        for source in [Source::Mic, Source::Speaker] {
            self.transcription().revoke(source);
        }
        let _ = self.config().write(keys::ENABLE_TRANSLATION, false);
        self.invalidate_language_results();
    }

    /// Discard earlier admissions without stopping workflow files or plugins.
    pub(super) fn invalidate_language_results(&self) {
        self.messages.language_revision.fetch_add(1, Ordering::AcqRel);
    }

    fn messages(&self) -> &Messages {
        &self.messages
    }

    pub(super) fn store_realtime_caption_branch(&self, id: &str, branch: Arc<Branch>) {
        let mut map = self.messages().realtime_caption_branches.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(id.to_owned(), branch);
    }

    pub(super) fn take_realtime_caption_branch(&self, id: &str) -> Option<Arc<Branch>> {
        self.messages()
            .realtime_caption_branches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
    }

    /// Sets the hooks of the VR overlay and of speech (each area sets its own; `None` keeps
    /// what is set).
    pub fn set_message_hooks(&self, overlay: Option<Hook<OverlayMessage>>, speech: Option<Hook<SpokenMessage>>) {
        let mut hooks = self.messages().hooks.write().unwrap();
        if overlay.is_some() {
            hooks.overlay = overlay;
        }
        if speech.is_some() {
            hooks.speech = speech;
        }
    }

    /// Recognised text from the microphone, the speaker or OCR (`micMessage`,
    /// `speakerMessage`, `ocrMessage` once the text is known): the outputs are pushed to the
    /// UI. `guard` may stop the publication after admission (a stop, a newer generation).
    /// Returns whether the message was still current at the end (OCR's answer).
    pub fn deliver_transcription(
        self: &Arc<Self>,
        source: Source,
        recognized: Recognized,
        guard: Option<Guard>,
    ) -> bool {
        self.deliver_timed_transcription(source, recognized, guard, None)
    }

    pub(super) fn deliver_timed_transcription(
        self: &Arc<Self>,
        source: Source,
        recognized: Recognized,
        guard: Option<Guard>,
        interval: Option<(Instant, Instant)>,
    ) -> bool {
        let spec = if self.services().transcription.caption_plan {
            plan::Input::recognized(source).spec()
        } else {
            match source {
                Source::Mic => MIC,
                Source::Speaker => SPEAKER,
                Source::Ocr => OCR,
            }
        };
        if recognized.text.is_empty() {
            return false;
        }
        if source == Source::Ocr && !self.config().read(keys::ENABLE_OCR_CAPTURE) {
            return false;
        }
        let language = recognized.language.as_deref().filter(|l| !l.is_empty());
        // Speech gets the term dictionary's written forms (#446); OCR reads what others typed.
        let text = if source == Source::Ocr { recognized.text.clone() } else { self.corrected_recognition(&recognized.text) };
        let upstream = match (recognized.reading, recognized.asr_ms) {
            (Some(reading), _) => Upstream::Read(reading),
            (None, Some(ms)) => Upstream::Recognized { ms },
            (None, None) => Upstream::Unknown,
        };
        self.process_message_stamped(
            &spec,
            &text,
            language,
            recognized.id.clone(),
            upstream,
            guard.clone(),
            None,
            None,
            None,
            None,
            None,
            interval,
        );
        guard.is_none_or(|g| g()) && !self.shutdown_requested()
    }

    /// While the user checks each recognized microphone line before it is sent
    /// (`MIC_CONFIRM_BEFORE_SEND`, #1622), whether a line waits in the message box, to be sent from
    /// there as typed text, or the word filter takes it, as before. `None` while lines are not
    /// checked.
    pub(crate) fn mic_line_check(&self, text: &str, review: bool) -> Option<MicLineCheck> {
        #[cfg(test)]
        self.received_by("confirm_check");
        let config = self.config();
        if !review && !config.read(keys::MIC_CONFIRM_BEFORE_SEND) {
            return None;
        }
        Some(if self.matches_word_filter(text) {
            MicLineCheck::Filtered
        } else {
            MicLineCheck::Held
        })
    }

    fn matches_word_filter(&self, text: &str) -> bool {
        #[cfg(test)]
        self.received_by("filter");
        word_filtered(&self.config().read_json(keys::MIC_WORD_FILTER), text)
    }

    /// The word filter took a recognized line of `source` ("mic", "speaker" or "ocr"): the log says
    /// so (`/run/word_filter`). `id` is the one a realtime final's trace would have.
    pub(crate) fn word_filter_took(&self, source: &str, id: Option<&str>, message: &str) {
        #[cfg(test)]
        self.received_by("filtered");
        self.notify(
            "word_filter",
            json!({ "message": format!("Detected by word filter: {message}"), "source": source, "id": id, "text": message }),
        );
    }

    /// Delivers sanitized receiver-side text emitted by an active `text.input` resident plugin
    /// node (ADR-034, Decision 9). Never routes to VRChat Chatbox or speech synthesis, and stops
    /// immediately if the workflow switches, stops, or the node faults.
    pub fn deliver_plugin_input(self: &Arc<Self>, plan: u64, node_id: &str, text: &str) -> bool {
        let epoch = self.delivery_epoch();
        let Some(live) = self.plugin_input_token(plan, node_id) else { return false };
        self.deliver_queued_input(plan, node_id, text, epoch, live, Instant::now())
    }

    pub(crate) fn deliver_queued_input(
        self: &Arc<Self>,
        plan: u64,
        node_id: &str,
        text: &str,
        epoch: u64,
        live: Arc<AtomicBool>,
        received_at: Instant,
    ) -> bool {
        if self.shutdown_requested() || text.trim().is_empty() {
            return false;
        }
        let Some(project) = self.active_project() else {
            return false;
        };
        if project.id != plan {
            return false;
        }
        let Some(Ok(route)) = project.graph.plugin_route(node_id) else {
            return false;
        };
        if !route.is_input() || !self.plugin_input_token(plan, node_id).is_some_and(|token| Arc::ptr_eq(&token, &live)) {
            return false;
        }
        let owner = Arc::clone(self);
        // The per-process token is revoked on every termination, even on same-plan reapply.
        // Caption delivery can already hold the host lock when it checks this guard.
        let guard: Guard = Arc::new(move || {
            !owner.shutdown_requested()
                && owner.delivery.current(epoch)
                && live.load(Ordering::Acquire)
        });
        if !guard() {
            return false;
        }
        let admitted = Admitted {
            plugin_input: Some(node_id.to_owned()),
            snapshot: Arc::new(Snapshot::capture_for(self, &PLUGIN_INPUT, None, Some(node_id))),
            sequence: None,
            plan: None,
            // A recording started while this input waited in the queue must not receive it.
            admitted_at: received_at,
            interval: None,
        };
        self.process_message_stamped(
            &PLUGIN_INPUT, text, None, Some(format!("plugin-input-{node_id}")), Upstream::Unknown,
            Some(Arc::clone(&guard)), None, Some(admitted), None, None, None, None,
        );
        guard()
    }

    pub(crate) fn stop_utilities(&self) {
        *self.messages().level_inputs.lock().unwrap() = None;
        self.messages().utilities.reset();
        self.stop_trimasel_receiver();
        if let Some(voice) = self.voice() {
            voice.reset_live_mixer();
        }
    }

    /// Takes the active TRIMASEL receiver under its lifecycle lock and signals stop without
    /// blocking so in-flight translations can be cancelled before joining the delivery thread.
    pub(crate) fn take_trimasel_receiver_for_stop(
        &self,
    ) -> Option<super::live::transport::trimasel::TrimaselInputServer> {
        let server = self.messages().trimasel_receiver.lock().unwrap().take();
        if let Some(ref server) = server {
            server.request_stop();
        }
        server
    }

    pub(crate) fn stop_trimasel_receiver(&self) {
        if let Some(server) = self.take_trimasel_receiver_for_stop() {
            server.stop();
        }
    }

    /// Synchronizes the TRIMASEL local IPC input receiver (ADR-044) with `project` for
    /// `expected_epoch`. Binds only while `expected_epoch` is still current and `project`
    /// contains an enabled `core.trimasel_input` node, tearing down any previous receiver
    /// so queued items never cross workflow switches and a concurrent Stop all cannot be undone.
    pub(crate) fn sync_trimasel_receiver_for(&self, project: &plan::Project, expected_epoch: u64) {
        let old = self.take_trimasel_receiver_for_stop();
        if let Some(server) = old {
            server.stop();
        }
        if self.shutdown_requested() || !project.graph.has_enabled_trimasel_input() {
            return;
        }
        let mut slot = self.messages().trimasel_receiver.lock().unwrap();
        if self.shutdown_requested() || !self.delivery.current(expected_epoch) {
            return;
        }
        if slot.is_some() {
            return;
        }
        let Some(owner) = self.messages().self_ref.get().and_then(Weak::upgrade) else {
            return;
        };
        let weak = Arc::downgrade(&owner);
        let scope = super::live::transport::trimasel::DeliveryScope {
            epoch: expected_epoch,
            project_id: project.id,
        };
        let handler: super::live::transport::trimasel::InputHandler =
            Arc::new(move |text, item_scope| {
                if let Some(core) = weak.upgrade() {
                    let _ = core.deliver_trimasel_input_for(
                        &text,
                        item_scope.epoch,
                        item_scope.project_id,
                    );
                }
            });
        match super::live::transport::trimasel::TrimaselInputServer::start_default(scope, handler) {
            Ok(server) => {
                *slot = Some(server);
            }
            Err(err) => {
                self.step(&format!(
                    "[trimasel] local IPC input receiver unavailable ({})",
                    err.kind()
                ));
            }
        }
    }

    /// Returns whether the TRIMASEL local IPC input receiver is currently listening.
    pub fn trimasel_receiver_active(&self) -> bool {
        self.messages().trimasel_receiver.lock().unwrap().is_some()
    }

    /// A draft belongs to one applied graph. No listener, file or chat request is involved.
    pub fn focused_text_target(&self, epoch: u64, project_id: u64, id: &str) -> Option<plan::Project> {
        let project = self.active_project()?;
        let graph = &project.graph;
        (project.id == project_id
            && graph.nodes.iter().any(|n| n.id == id && n.kind == plan::free_graph::FOCUSED_TEXT_INPUT_KIND)
            && graph.node_is_enabled_in_graph(id)
            && graph.nodes.iter().any(|n| n.id != id && graph.has_enabled_path_in_graph(id, &n.id))
            && !self.shutdown_requested() && self.delivery.current(epoch)).then_some(project)
    }

    /// Called once per explicit submit on a worker. Never retry a partial delivery.
    pub fn send_focused_text(self: &Arc<Self>, epoch: u64, project_id: u64, id: &str, text: &str) -> bool {
        if text.trim().is_empty() || text.contains('\0') || text.len() > 16 * 1024
            || self.focused_text_target(epoch, project_id, id).is_none()
        {
            return false;
        }
        let owner = Arc::clone(self);
        let guard: Guard = Arc::new(move || !owner.shutdown_requested() && owner.delivery.current(epoch));
        let seq = self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1;
        let admitted = Admitted {
            plugin_input: Some(format!("focused_text_input:{id}")),
            snapshot: Arc::new(Snapshot::capture_for(self, &FOCUSED_TEXT_INPUT, None, Some(id))),
            sequence: Some(seq),
            plan: None,
            admitted_at: Instant::now(),
            interval: None,
        };
        guard() && self.process_message_stamped(
            &FOCUSED_TEXT_INPUT, text, None, Some(format!("focused-text-{id}-{seq}")),
            Upstream::Unknown, Some(Arc::clone(&guard)), None, Some(admitted), None, None, None, None,
        ).is_some()
    }

    fn deliver_trimasel_input_for(
        self: &Arc<Self>,
        text: &str,
        expected_epoch: u64,
        expected_project_id: u64,
    ) -> bool {
        if self.shutdown_requested()
            || text.trim().is_empty()
            || text.contains('\0')
            || !self.delivery.current(expected_epoch)
        {
            return false;
        }
        let Some(project) = self.active_project() else {
            return false;
        };
        if project.id != expected_project_id {
            return false;
        }
        let node_ids = project.graph.enabled_trimasel_input_ids();
        if node_ids.is_empty() {
            return false;
        }
        self.proxy_user_typed();
        let epoch = expected_epoch;
        let mut delivered = false;
        for node_id in node_ids {
            if self.shutdown_requested() || !self.delivery.current(epoch) {
                break;
            }
            let seq = self.messages().trimasel_seq.fetch_add(1, Ordering::Relaxed) + 1;
            let owner = Arc::clone(self);
            let guard: Guard =
                Arc::new(move || !owner.shutdown_requested() && owner.delivery.current(epoch));
            let admitted = Admitted {
                plugin_input: Some(format!("trimasel_input:{node_id}")),
                snapshot: Arc::new(Snapshot::capture_for(
                    self,
                    &TRIMASEL_INPUT,
                    None,
                    Some(&node_id),
                )),
                sequence: Some(self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1),
                plan: None,
                admitted_at: Instant::now(),
                interval: None,
            };
            if let Some(payload) = self.process_message_stamped(
                &TRIMASEL_INPUT,
                text,
                None,
                Some(format!("trimasel-input-{node_id}-{seq}")),
                Upstream::Unknown,
                Some(Arc::clone(&guard)),
                None,
                Some(admitted),
                None,
                None,
                None,
                None,
            ) {
                delivered = true;
                if payload.get("desktop_caption") != Some(&json!(false)) && guard() {
                    self.run(200, "/run/send_message_box", payload);
                }
            }
        }
        delivered
    }

    fn chatbox_route_for(
        &self,
        spec: &Spec,
        graph_source_id: Option<&str>,
    ) -> crate::config::RouteSwitch {
        if let Some(node_id) = graph_source_id {
            self.active_project()
                .map_or(crate::config::RouteSwitch { on: false, translate: false }, |p| {
                    p.graph.chatbox_route_for_node(node_id)
                })
        } else {
            self.output_route(spec.chatbox_route())
        }
    }

    /// Returns the live audio mixer bus topology compiled from the active workflow for
    /// `sink_kind` (`"core.output"` or `"core.speaker_output"`), or `None` if no audio utility
    /// nodes (`core.audio_mixer`, `core.audio_gain`, `core.audio_delay`) are active on that path.
    pub fn live_audio_bus_plan(&self, sink_kind: &str) -> Option<super::voice::mixer_bus::AudioBusPlan> {
        let project = self.active_project()?;
        project.graph.live_audio_bus_plan(sink_kind)
    }

    /// Pushes live little-endian 16-bit PCM into `channel` (`"mic"`, `"speech"`, `"talk_ai"`) on
    /// the active live audio mixer bus, resampling to the bus format and applying branch DSP.
    pub fn push_live_mixer_audio(
        &self,
        channel: &str,
        sample_rate: u32,
        channels: u16,
        pcm_i16_le: &[u8],
    ) -> bool {
        if self.shutdown_requested() {
            return false;
        }
        let Some(voice) = self.voice() else {
            return false;
        };
        voice.mixer_bus().push_i16_le(channel, sample_rate, channels, pcm_i16_le)
    }

    /// Drains up to `frames` mixed samples packed as little-endian 16-bit PCM from the live audio
    /// mixer bus.
    pub fn drain_live_mixer_pcm(&self, frames: usize) -> Vec<u8> {
        let Some(voice) = self.voice() else {
            return Vec::new();
        };
        voice.mixer_bus().drain_mixed_i16_le(frames)
    }

    /// Clears all buffered audio and delay lines on the live audio mixer bus immediately.
    pub fn reset_live_mixer(&self) {
        if let Some(voice) = self.voice() {
            voice.reset_live_mixer();
        }
    }

    /// Managed directory root for `core.file_append` (`<log_directory_or_data_dir>/append`).
    pub fn local_file_append_root(&self) -> PathBuf {
        let base = self
            .config()
            .messages()
            .log_directory
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.config().environment().data_dir.clone());
        base.join("append")
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver_local_sinks(
        self: &Arc<Self>,
        project: &plan::Project,
        spec: &Spec,
        source: &str,
        message: &str,
        translations: &[String],
        translation_available: bool,
        ctx: &utility::UtilityContext,
        cache: &mut utility::UtilityEvalCache,
        utility_gen: u64,
        epoch: u64,
        current: &dyn Fn() -> bool,
    ) {
        let private_source = matches!(spec.kind, "speaker" | "ocr")
            || source.starts_with("screen_region:")
            || source.starts_with("plugin_input:");
        for node in &project.graph.nodes {
            let is_append = node.kind == plan::free_graph::FILE_APPEND_KIND;
            let is_osc = node.kind == plan::free_graph::OSC_SEND_KIND;
            if (!is_append && !is_osc)
                || !node.consent_confirmed()
                || !project.graph.node_is_enabled_in_graph(&node.id)
            {
                continue;
            }
            // Defense-in-depth: never route private/received text into local OSC send.
            if is_osc && private_source {
                continue;
            }
            let (chain, raw_text) = if translation_available
                && !translations.is_empty()
                && let Some(chain) = project.graph.sink_node_route(source, &node.id, true)
            {
                (chain, translations.join(" / "))
            } else if let Some(chain) = project.graph.sink_node_route(source, &node.id, false) {
                (chain, message.to_owned())
            } else {
                continue;
            };
            if raw_text.trim().is_empty() {
                continue;
            }
            let outcome = if chain.is_empty() {
                utility::UtilityOutcome::Immediate(vec![raw_text])
            } else {
                self.messages()
                    .utilities
                    .evaluate_chain(&chain, &raw_text, ctx, cache)
            };
            match outcome {
                utility::UtilityOutcome::Dropped => {}
                utility::UtilityOutcome::Immediate(texts) => {
                    for text in texts {
                        if !current() || self.shutdown_requested() {
                            return;
                        }
                        self.execute_local_sink_node(node, spec.kind, &text, ctx);
                    }
                }
                utility::UtilityOutcome::Delayed(items) => {
                    for (delay_ms, text) in items {
                        if delay_ms == 0 {
                            if current() && !self.shutdown_requested() {
                                self.execute_local_sink_node(node, spec.kind, &text, ctx);
                            }
                        } else {
                            let weak = Arc::downgrade(self);
                            let node_clone = node.clone();
                            let source_kind = spec.kind;
                            let ctx_clone = ctx.clone();
                            self.messages().utilities.schedule(
                                std::time::Duration::from_millis(delay_ms),
                                utility_gen,
                                move || {
                                    let Some(core) = weak.upgrade() else { return };
                                    if core.shutdown_requested() || !core.delivery.current(epoch) {
                                        return;
                                    }
                                    core.execute_local_sink_node(
                                        &node_clone,
                                        source_kind,
                                        &text,
                                        &ctx_clone,
                                    );
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    fn execute_local_sink_node(
        &self,
        node: &plan::free_graph::GraphNode,
        source_kind: &str,
        text: &str,
        ctx: &utility::UtilityContext,
    ) {
        if node.kind == plan::free_graph::FILE_APPEND_KIND {
            let root = self.local_file_append_root();
            let _ = local_sinks::append_local_file_entry(
                &root,
                node.append_file(),
                node.append_format(),
                source_kind,
                text,
                ctx,
            );
        } else if node.kind == plan::free_graph::OSC_SEND_KIND {
            let _ = local_sinks::send_local_osc_message(
                node.osc_host(),
                node.osc_port(),
                node.osc_address(),
                node.osc_value_type(),
                text,
            );
        }
    }

    /// Toggles a `core.toggle_gate` node in the active workflow between open and blocked.
    /// Returns the new open state, or `None` if no matching enabled gate exists.
    pub fn toggle_gate_node(&self, node_id: &str) -> Option<bool> {
        let project = self.active_project()?;
        let node = project
            .graph
            .nodes
            .iter()
            .find(|n| n.id == node_id && n.kind == plan::free_graph::TOGGLE_GATE_KIND)?;
        if !project.graph.node_is_enabled_in_graph(node_id) {
            return None;
        }
        Some(self.messages().utilities.toggle_gate(node_id, node.gate_open()))
    }


    /// Dispatches an internal event emitted by `from_node_id` along enabled `PortKind::Event`
    /// edges to built-in receivers (`core.toggle_gate`, `core.phrase_source`, and explicit
    /// single-shot `core.screen_region`).
    pub fn dispatch_utility_event(self: &Arc<Self>, from_node_id: &str) -> usize {
        if self.shutdown_requested() {
            return 0;
        }
        let Some(project) = self.active_project() else {
            return 0;
        };
        let from_is_automatic = project
            .graph
            .nodes
            .iter()
            .any(|n| n.id == from_node_id && matches!(n.kind.as_str(), plan::free_graph::TRIGGER_INTERVAL_KIND | plan::free_graph::TRIGGER_AUDIO_LEVEL_KIND));
        let targets: Vec<(String, String)> = project
            .graph
            .edges
            .iter()
            .filter(|e| e.is_enabled() && e.from[0] == from_node_id)
            .filter_map(|e| {
                let dst = project.graph.nodes.iter().find(|n| n.id == e.to[0])?;
                project
                    .graph
                    .node_is_enabled_in_graph(&dst.id)
                    .then(|| (dst.id.clone(), dst.kind.clone()))
            })
            .collect();
        let mut handled = 0;
        for (target_id, kind) in targets {
            match kind.as_str() {
                plan::free_graph::TOGGLE_GATE_KIND => {
                    if self.toggle_gate_node(&target_id).is_some() {
                        handled += 1;
                    }
                }
                plan::free_graph::PHRASE_SOURCE_KIND => {
                    if self.trigger_phrase_node(&target_id) {
                        handled += 1;
                    }
                }
                plan::free_graph::SCREEN_REGION_KIND if !from_is_automatic => {
                    if self.trigger_screen_region_node(&target_id) {
                        handled += 1;
                    }
                }
                _ => {}
            }
        }
        handled
    }

    /// Fires all enabled `core.trigger.hotkey` nodes in the active workflow matching `combo`.
    pub fn fire_hotkey_trigger(self: &Arc<Self>, combo: &str) -> usize {
        let wanted = combo.trim();
        if wanted.is_empty() || self.shutdown_requested() {
            return 0;
        }
        let Some(project) = self.active_project() else {
            return 0;
        };
        let matching: Vec<String> = project
            .graph
            .nodes
            .iter()
            .filter(|n| {
                n.kind == plan::free_graph::TRIGGER_HOTKEY_KIND
                    && project.graph.node_is_enabled_in_graph(&n.id)
                    && n.trigger_hotkey().trim().eq_ignore_ascii_case(wanted)
            })
            .map(|n| n.id.clone())
            .collect();
        let mut fired = 0;
        for id in matching {
            fired += self.dispatch_utility_event(&id);
        }
        fired
    }

    /// Hand off to the utility worker so a phrase never runs on the recorder or ASR worker.
    pub(super) fn workflow_audio_level(self: &Arc<Self>, source: super::audio_devices::Source, rms: u32) {
        if rms == 0 { return }
        let index = super::transcription::index(source);
        let mut levels = self.messages().level_inputs.lock().unwrap();
        let Some(inputs) = levels.as_mut() else { return };
        if inputs.peaks[index] != 0 {
            inputs.peaks[index] = inputs.peaks[index].max(rms);
            return;
        }
        let epoch = inputs.epoch;
        let generation = self.messages().utilities.generation();
        let guard = self.transcription.publication_guard(source);
        let weak = Arc::downgrade(self);
        if self.messages().utilities.schedule(std::time::Duration::ZERO, generation, move || {
            let Some(core) = weak.upgrade() else { return };
            let rms = {
                let mut levels = core.messages().level_inputs.lock().unwrap();
                let Some(inputs) = levels.as_mut().filter(|inputs| inputs.epoch == epoch) else { return };
                std::mem::take(&mut inputs.peaks[index])
            };
            if core.delivery.current(epoch) && guard() {
                let kind = if source == super::audio_devices::Source::Mic { "core.mic" } else { "core.speaker" };
                core.observe_audio_level(kind, 20.0 * (rms as f32 / 32768.0).log10());
            }
        }) {
            inputs.peaks[index] = rms;
        }
    }

    /// Evaluates enabled `core.trigger.audio_level` nodes connected to `source_kind`
    /// (`"core.mic"` or `"core.speaker"`) against `level_db` (dBFS), firing wired event targets
    /// when threshold and cooldown are satisfied.
    pub fn observe_audio_level(self: &Arc<Self>, source_kind: &str, level_db: f32) -> usize {
        if self.shutdown_requested() {
            return 0;
        }
        let Some(project) = self.active_project() else {
            return 0;
        };
        let triggers: Vec<plan::free_graph::GraphNode> = project
            .graph
            .nodes
            .iter()
            .filter(|n| {
                n.kind == plan::free_graph::TRIGGER_AUDIO_LEVEL_KIND
                    && project.graph.node_is_enabled_in_graph(&n.id)
                    && project.graph.nodes.iter().any(|src| {
                        src.kind == source_kind
                            && project.graph.has_enabled_path_in_graph(&src.id, &n.id)
                    })
            })
            .cloned()
            .collect();
        let mut fired = 0;
        for trigger in triggers {
            if self.messages().utilities.check_audio_level_trigger(&trigger, level_db) {
                fired += self.dispatch_utility_event(&trigger.id);
            }
        }
        fired
    }

    pub(super) fn install_messages_self_ref(self: &Arc<Self>) {
        let _ = self.messages.self_ref.set(Arc::downgrade(self));
    }

    /// Enables audio observations and starts periodic triggers for the applied workflow. All scheduled
    /// ticks are cancelled automatically on `Stop all`, workflow switch, or [`Core`] drop.
    pub(crate) fn start_workflow_triggers(&self, project: &plan::Project) {
        if let Some(voice) = self.voice() {
            voice.sync_live_mixer(&project.graph);
        }
        let Some(owner) = self.messages.self_ref.get().and_then(Weak::upgrade) else {
            return;
        };
        let utility_gen = self.messages().utilities.generation();
        let epoch = self.delivery_epoch();
        if project.graph.nodes.iter().any(|n| n.kind == plan::free_graph::TRIGGER_AUDIO_LEVEL_KIND
            && project.graph.node_is_enabled_in_graph(&n.id))
        {
            *self.messages().level_inputs.lock().unwrap() = Some(LevelInputs { epoch, peaks: [0; 2] });
        }
        for node in &project.graph.nodes {
            if node.kind != plan::free_graph::TRIGGER_INTERVAL_KIND
                || !project.graph.node_is_enabled_in_graph(&node.id)
            {
                continue;
            }
            let interval = std::time::Duration::from_millis(node.trigger_interval_ms());
            owner.schedule_interval_tick(node.id.clone(), interval, utility_gen, epoch);
        }
    }

    fn schedule_interval_tick(
        self: &Arc<Self>,
        node_id: String,
        interval: std::time::Duration,
        utility_gen: u64,
        epoch: u64,
    ) {
        let weak = Arc::downgrade(self);
        self.messages().utilities.schedule(interval, utility_gen, move || {
            let Some(core) = weak.upgrade() else { return };
            if core.shutdown_requested() || !core.delivery.current(epoch) {
                return;
            }
            let _ = core.dispatch_utility_event(&node_id);
            core.schedule_interval_tick(node_id, interval, utility_gen, epoch);
        });
    }

    /// Registers a single-shot screen-region capture hook invoked only on explicit user trigger
    /// (`Core::trigger_screen_region_node`), never on a background polling timer.
    pub fn set_screen_region_hook(
        &self,
        hook: Option<Arc<dyn Fn((u64, u64, u64, u64)) -> Option<String> + Send + Sync>>,
    ) {
        *self.messages().screen_region_hook.write().unwrap() = hook;
    }

    /// Registers a consumer hook invoked when an explicit `core.screen_region` trigger emits a
    /// bounded cropped frame along an enabled `PortKind::Image` edge (`(target_node_id, frame)`).
    pub fn set_screen_region_image_hook(&self, hook: Option<ScreenRegionImageHook>) {
        *self.messages().screen_region_image_hook.write().unwrap() = hook;
    }

    /// Captures at most one frame from `source` (`"window"`, `"monitor"`, or `"vr"`), drops the
    /// capture handle immediately, and crops/scales it strictly within ADR-039 bounds.
    pub fn capture_screen_region_frame(
        &self,
        source: &str,
        region_permille: (u64, u64, u64, u64),
    ) -> Result<ScreenRegionFrame, &'static str> {
        use crate::errors::UiErrorCode;
        let source = match source {
            "window" | "monitor" | "vr" => source,
            _ => return Err(UiErrorCode::TalkScreenSourceInvalid.as_str()),
        };
        let stopped = AtomicBool::new(false);
        let factory = Arc::clone(&self.services().talk_ai.screen);
        let mut reader = factory(source, &stopped)?;
        let raw = reader.frame()?;
        drop(reader);
        let Some(frame) = raw.filter(|img| !img.is_empty()) else {
            return Err(UiErrorCode::TalkWindowUnavailable.as_str());
        };
        ScreenRegionFrame::crop_from_bgr(
            &frame.data,
            frame.width as u32,
            frame.height as u32,
            region_permille,
        )
        .ok_or(UiErrorCode::TalkWindowUnavailable.as_str())
    }

    /// Delivers a bounded `ScreenRegionFrame` along enabled `PortKind::Image` edges from an
    /// enabled, consented `core.screen_region` node. Returns whether at least one target received it.
    pub fn deliver_screen_region_image(
        self: &Arc<Self>,
        node_id: &str,
        frame: ScreenRegionFrame,
    ) -> bool {
        if self.shutdown_requested() || !frame.within_bounds() {
            return false;
        }
        let Some(project) = self.active_project() else {
            return false;
        };
        let Some(node) = project.graph.nodes.iter().find(|n| {
            n.id == node_id
                && n.kind == plan::free_graph::SCREEN_REGION_KIND
                && n.consent_confirmed()
                && project.graph.node_is_enabled_in_graph(node_id)
        }) else {
            return false;
        };
        let _ = node;
        let targets: Vec<String> = project
            .graph
            .edges
            .iter()
            .filter(|e| e.is_enabled() && e.from[0] == node_id && e.from[1] == "image")
            .filter(|e| project.graph.node_is_enabled_in_graph(&e.to[0]))
            .map(|e| e.to[0].clone())
            .collect();
        if targets.is_empty() {
            return false;
        }
        let hook = self.messages().screen_region_image_hook.read().unwrap().clone();
        let Some(cb) = hook else {
            return false;
        };
        for target_id in targets {
            cb(&target_id, frame.clone());
        }
        true
    }

    /// Triggers one explicit single-shot screen-region capture for `node_id` (`core.screen_region`).
    /// Requires explicit consent and enabled state; output is strictly receiver-side (ADR-039)
    /// and can never reach VRChat Chatbox or TTS.
    pub fn trigger_screen_region_node(self: &Arc<Self>, node_id: &str) -> bool {
        if self.shutdown_requested() {
            return false;
        }
        let Some(project) = self.active_project() else {
            return false;
        };
        let Some(node) = project
            .graph
            .nodes
            .iter()
            .find(|n| n.id == node_id && n.kind == plan::free_graph::SCREEN_REGION_KIND)
        else {
            return false;
        };
        if !node.consent_confirmed() || !project.graph.node_is_enabled_in_graph(node_id) {
            return false;
        }
        let region = node.screen_region_permille();
        let source = node.screen_region_source().to_owned();
        let mut delivered = false;
        let has_image_wire = project
            .graph
            .edges
            .iter()
            .any(|e| e.is_enabled() && e.from[0] == node_id && e.from[1] == "image");
        if has_image_wire
            && let Ok(frame) = self.capture_screen_region_frame(&source, region)
        {
            delivered |= self.deliver_screen_region_image(node_id, frame);
        }
        let hook = self.messages().screen_region_hook.read().unwrap().clone();
        if let Some(text) = hook.and_then(|cb| cb(region)) {
            delivered |= self.deliver_screen_region_text(node_id, &text);
        }
        delivered
    }

    /// Delivers OCR-extracted text from an explicit `core.screen_region` capture strictly as
    /// receiver-side text (never routed to VRChat Chatbox or speech synthesis).
    pub fn deliver_screen_region_text(self: &Arc<Self>, node_id: &str, text: &str) -> bool {
        let trimmed = text.trim();
        if self.shutdown_requested() || trimmed.is_empty() {
            return false;
        }
        let Some(project) = self.active_project() else {
            return false;
        };
        if !project.graph.nodes.iter().any(|n| {
            n.id == node_id
                && n.kind == plan::free_graph::SCREEN_REGION_KIND
                && n.consent_confirmed()
                && project.graph.node_is_enabled_in_graph(node_id)
        }) {
            return false;
        }
        let epoch = self.delivery_epoch();
        let owner = Arc::clone(self);
        let guard: Guard = Arc::new(move || !owner.shutdown_requested() && owner.delivery.current(epoch));
        let admitted = Admitted {
            plugin_input: Some(format!("screen_region:{node_id}")),
            snapshot: Arc::new(Snapshot::capture(self, &OCR, None)),
            sequence: None,
            plan: None,
            admitted_at: Instant::now(),
            interval: None,
        };
        let mut region_spec = OCR;
        region_spec.feature = None;
        self.process_message_stamped(
            &region_spec,
            trimmed,
            None,
            Some(format!("screen-region-{node_id}")),
            Upstream::Unknown,
            Some(guard),
            None,
            Some(admitted),
            None,
            None,
            None,
            None,
        );
        true
    }

    /// Triggers a built-in `core.phrase_source` node in the active workflow, emitting its
    /// configured phrase into downstream nodes while respecting chatbox consent, word filtering,
    /// and Stop all.
    pub fn trigger_phrase_node(self: &Arc<Self>, node_id: &str) -> bool {
        if self.shutdown_requested() {
            return false;
        }
        let Some(project) = self.active_project() else {
            return false;
        };
        let Some(node) = project
            .graph
            .nodes
            .iter()
            .find(|n| n.id == node_id && n.kind == plan::free_graph::PHRASE_SOURCE_KIND)
        else {
            return false;
        };
        if !project.graph.node_is_enabled_in_graph(node_id) {
            return false;
        }
        let text = node.phrase_text().trim();
        if text.is_empty() {
            return false;
        }
        let epoch = self.delivery_epoch();
        let owner = Arc::clone(self);
        let guard: Guard = Arc::new(move || !owner.shutdown_requested() && owner.delivery.current(epoch));
        let admitted = Admitted {
            plugin_input: Some(format!("phrase_source:{node_id}")),
            snapshot: Arc::new(Snapshot::capture(self, &CHAT, None)),
            sequence: Some(self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1),
            plan: None,
            admitted_at: Instant::now(),
            interval: None,
        };
        self.process_message_stamped(
            &CHAT,
            text,
            None,
            Some(format!("phrase-source-{node_id}")),
            Upstream::Unknown,
            Some(guard),
            None,
            Some(admitted),
            None,
            None,
            None,
            None,
        )
        .is_some()
    }

    /// The pipeline for any [`Spec`] (`_processMessage`). Returns the result of a returning
    /// direction (chat, realtime); a pushing one answers `None`.
    pub fn process_message(
        self: &Arc<Self>,
        spec: &Spec,
        message: &str,
        language: Option<&str>,
        id: Option<String>,
        asr_ms: Option<u64>,
        guard: Option<Guard>,
    ) -> Option<Value> {
        let upstream = asr_ms.map_or(Upstream::Unknown, |ms| Upstream::Recognized { ms });
        self.process_message_stamped(spec, message, language, id, upstream, guard, None, None, None, None, None, None)
    }

    /// In-flight work only. An enabled route on its own never indicates activity.
    pub fn manual_chat_active(&self) -> bool {
        self.messages().manual_chat.load(Ordering::Relaxed) != 0
    }

    /// A reviewed line has no translation, history, speech or other outputs.
    pub(super) fn reviewed_chatbox(&self, text: &str, sound: bool, current: impl Fn() -> bool) -> std::io::Result<bool> {
        let _chat = ManualChat::enter(&self.messages().manual_chat);
        let sequence = self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(adapters) = self.adapters() {
            adapters.reopen_osc(&current);
        }
        let result = self.messages().chatbox.lock().unwrap().send(sequence, || {
            let Some(adapters) = self.adapters() else { return Ok(false) };
            let _destination = adapters.osc_control.lock().unwrap();
            adapters.send_chatbox(Some(sound), &|| {
                (current() && self.config().read(keys::SEND_MESSAGE_TO_VRC)
                    && self.output_route(Some("chat_chatbox")).on).then(|| text.to_owned())
            })
        })?;
        Ok(result == Chatbox::Sent)
    }

    /// Realtime recognition reserves a place only for a classified final.
    pub(crate) fn admit_realtime(
        &self,
        transcript: &astarot_transcription::realtime::delivery::FinalTranscript,
        spec: &Spec,
        language: Option<&str>,
        captions_only: bool,
    ) -> Admitted {
        #[cfg(test)]
        self.received_by("admit");
        let mut arrival = self.admit_message(spec, language, !captions_only);
        arrival.interval = transcript.interval();
        arrival
    }

    fn admit_message(&self, spec: &Spec, language: Option<&str>, chatbox: bool) -> Admitted {
        let snapshot = Snapshot::capture(self, spec, language);
        let plan = if chatbox && self.services().transcription.caption_plan {
            plan::Plan::resolve(spec, &snapshot)
        } else {
            None
        };
        let gate = plan.map_or(spec.chatbox, |p| p.chatbox);
        let sequence = gate.filter(|_| chatbox).map(|_| {
            // Admission never waits for an OSC write. Only sends serialize with each other.
            #[cfg(test)]
            self.received_by("reserve");
            self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1
        });
        Admitted { plugin_input: None, snapshot: Arc::new(snapshot), sequence, plan, admitted_at: Instant::now(), interval: None }
    }

    /// A realtime final with what it was admitted with when it arrived (`settings_snapshot` and
    /// `chatbox_sequence` of `_processMessage`), then, from the microphone, its
    /// speech when the voice settings let microphone finals speak (`mic_snapshot` and
    /// `speech_update`). `received_ns` is when the final arrived, on speech's clock: the flow
    /// panel times the message from it (`speech_update.received_ns`). `voices` spoke it; the
    /// small log writes them above it (#447).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn process_realtime(
        self: &Arc<Self>,
        spec: &Spec,
        transcript: &astarot_transcription::realtime::delivery::FinalTranscript,
        id: String,
        guard: Guard,
        admitted: Admitted,
        mic_voice: Option<MicVoice>,
        received_ns: i64,
        voices: Voices,
        output: RealtimeOutput<'_>,
    ) -> Option<Value> {
        self.process_message_stamped(
            spec,
            transcript.text(),
            None,
            Some(id),
            Upstream::Final { received_ns },
            Some(guard),
            None,
            Some(admitted),
            mic_voice.as_ref(),
            Some(&voices),
            Some(output),
            None,
        )
    }

    /// [`Core::process_message`] with the speech generation the receiver stamped, or with what
    /// a realtime final was admitted with when it arrived (`language` is then in the snapshot).
    #[allow(clippy::too_many_arguments)]
    fn process_message_stamped(
        self: &Arc<Self>,
        spec: &Spec,
        message: &str,
        language: Option<&str>,
        id: Option<String>,
        upstream: Upstream,
        guard: Option<Guard>,
        voice_generation: Option<u64>,
        admitted: Option<Admitted>,
        mic_voice: Option<&MicVoice>,
        voices: Option<&Voices>,
        output: Option<RealtimeOutput<'_>>,
        recorded: Option<(Instant, Instant)>,
    ) -> Option<Value> {
        let mic = spec.kind == "mic";
        if output.as_ref().is_some_and(|delivery| !(delivery.valid)()) {
            return None;
        }
        // Proxy conversation hears the people around on the listening device, and yields when the
        // user speaks (#1563). Nothing of either goes anywhere from there but to the proxy.
        if spec.kind == "speaker" && guard.as_ref().is_none_or(|g| g()) {
            self.proxy_heard(message, voices);
        } else if mic {
            self.proxy_user_spoke();
        }
        // A message refused at admission stays refused after unmute.
        if mic && self.mic_held_back() {
            return None;
        }
        // When a turn-based Talk AI session (ChatGPT Plan, or Codex with open-mic opt-in) is
        // active with voice input enabled, route the user's own microphone utterances to Talk AI
        // instead of sending them as VRChat chat.
        if mic
            && guard.as_ref().is_none_or(|g| g())
            && self.talk_ai_direct_mic_utterance(message)
        {
            return None;
        }
        let current = {
            let core = Arc::clone(self);
            move || !core.shutdown_requested() && guard.as_ref().is_none_or(|g| g()) && !(mic && core.mic_held_back())
        };
        if !current() {
            return None;
        }
        let config = self.config();
        let feature_enabled = spec.feature.is_none_or(|key| config.read(key));
        let Admitted { plugin_input, snapshot, sequence, plan, admitted_at, interval } =
            admitted.unwrap_or_else(|| self.admit_message(spec, language, true));
        let route_key = plugin_input.as_ref().map(|id| {
            if id.starts_with("phrase_source:")
                || id.starts_with("screen_region:")
                || keyboard_node(id).is_some()
            {
                id.clone()
            } else {
                format!("plugin_input:{id}")
            }
        });
        let source = route_key.as_deref().unwrap_or(spec.kind);
        let interval = interval.or(recorded);
        let voice_generation = voice_generation.or_else(|| self.voice_generation());
        let owner = Arc::clone(self);
        let epoch = snapshot.delivery_epoch;
        let follows_language = snapshot.translation_enabled || matches!(spec.kind, "mic" | "speaker");
        let revision = snapshot.language_revision;
        let session_current = move || current() && owner.delivery.current(epoch)
            && (!follows_language || owner.messages.language_revision.load(Ordering::Acquire) == revision);
        let (output, valid) = match output {
            Some(output) => (Some(output.send), Some(output.valid)),
            None => (None, None),
        };
        let current = {
            let session_current = session_current.clone();
            move || session_current() && valid.as_ref().is_none_or(|check| check())
        };
        if !current() {
            return None;
        }
        let mut failures: Vec<Value> = Vec::new();

        if spec.word_filter && self.matches_word_filter(message) {
            if current() && spec.kind != FOCUSED_TEXT_INPUT.kind {
                self.word_filter_took(spec.kind, id.as_deref(), message);
            }
            return None;
        }
        // The recorder's microphone line waits in the message box while the user checks each line
        // before it is sent (#1622): its row says so, and nothing else is done with it here. A
        // realtime final was held or filtered when it arrived (`Core::mic_line_check`).
        let check_line = plan.map_or(mic && spec.push.is_some(), |p| p.confirm);
        if check_line && (config.read(keys::MIC_CONFIRM_BEFORE_SEND) || self.own_voice_on()) {
            if let Some(name) = spec.push.filter(|_| current()) {
                self.notify(name, held_line(message, id.as_deref()));
            }
            return None;
        }
        if let Some(sent) = spec.repeat_of_sent {
            let previous = if sent { &self.messages().previous_sent } else { &self.messages().previous_received };
            let mut previous = previous.lock().unwrap();
            let repeated = previous.as_deref() == Some(message);
            *previous = Some(message.to_string());
            if repeated {
                return None;
            }
        }

        let _chat = (spec.chatbox_route() == Some("chat_chatbox") && sequence.is_some()
            && feature_enabled && config.read(keys::SEND_MESSAGE_TO_VRC)
            && self.output_route(spec.chatbox_route()).on)
            .then(|| ManualChat::enter(&self.messages().manual_chat));
        let stage_cache = Arc::new(StageCache::default());
        let sink_alive: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(session_current.clone());
        let file_run = if feature_enabled && current() {
            self.file_text_with_cache(
                source,
                admitted_at,
                interval,
                Some(message),
                false,
                Some(&stage_cache),
                MAX_CHAIN_TIMEOUT,
            )
        } else {
            None
        };
        let active_project = feature_enabled.then(|| self.active_project()).flatten();
        let has_utilities = active_project
            .as_ref()
            .is_some_and(|p| p.graph.has_text_utility_nodes());
        let mut utility_cache = has_utilities.then(|| self.messages().utilities.begin_message_eval());
        let utility_ctx = has_utilities.then(|| {
            let speaker = if let Some(v) = voices {
                v.speakers.join(", ")
            } else if matches!(spec.kind, "mic" | "chat") {
                "You".to_owned()
            } else {
                String::new()
            };
            let lang = snapshot
                .source_language
                .clone()
                .or_else(|| snapshot.your.first().map(|s| s.language.clone()))
                .unwrap_or_default();
            utility::UtilityContext::with_local_time(speaker, lang)
        });
        let utility_gen = self.messages().utilities.generation();
        let mut pre_sink_tasks: Vec<SinkTask> = Vec::new();
        let mut post_sinks: Vec<Branch> = Vec::new();
        if let Some(project) = active_project.as_ref().filter(|_| current()) {
            for sink in self.plugin_sinks(project, source) {
                let branch = sink.branch.with_cache(Arc::clone(&stage_cache));
                if sink.after_translate {
                    post_sinks.push(branch);
                } else {
                    pre_sink_tasks.push(SinkTask::start(
                        branch,
                        message.to_owned(),
                        MAX_CHAIN_TIMEOUT,
                        Arc::clone(&sink_alive),
                    ));
                }
            }
        }
        let started = Instant::now();
        let started_ns = astarot_tts::clock::monotonic_ns();
        let trace = if spec.kind == FOCUSED_TEXT_INPUT.kind { None } else {
            self.io_trace_begin(spec.kind, message, id.as_deref(), started_ns, upstream)
        };
        let voice = (voice_generation, started_ns, file_run);
        let slots = snapshot.target_slots();
        let keyboard_node_id = keyboard_node(source);
        let keyboard_speech_stage = keyboard_node_id.map(|node_id| {
            active_project
                .as_ref()
                .and_then(|p| {
                    p.graph
                        .node_in_use(plan::runtimes::SPEECH)
                        .map(|tts| p.graph.speech_input_for_node(node_id, &tts.id))
                })
                .unwrap_or("off")
        });
        let speaks = match keyboard_speech_stage {
            Some(stage) => stage != "off",
            None => plan.map_or_else(|| matches!(spec.kind, "chat" | "mic"), |p| p.speech),
        };
        let speaks_original = match keyboard_speech_stage {
            Some(stage) => stage == "original",
            None => speaks,
        };
        let speaks_translated = match keyboard_speech_stage {
            Some(stage) => stage == "translated",
            None => speaks,
        };
        let translate = match keyboard_node_id {
            Some(node_id) => {
                snapshot.translation_enabled
                    && active_project.as_ref().is_some_and(|p| {
                        p.graph.nodes.iter().any(|n| {
                            n.kind == "core.translate"
                                && p.graph.node_is_enabled_in_graph(&n.id)
                                && p.graph.has_enabled_path_in_graph(node_id, &n.id)
                        })
                    })
            }
            None => plan.map_or(snapshot.translation_enabled, |p| p.translate),
        };
        let mic_original = mic_voice.filter(|mic| mic.snapshot.speaks_original());
        let tts_plugin = active_project
            .as_ref()
            .filter(|_| current())
            .and_then(|p| self.plugin_tts_branch(p, spec.kind));
        let mut tts_task: Option<TtsTask> = None;
        let mut tts_post_plugin: Option<Branch> = None;
        let mut skip_sync_original_tts = false;
        if let Some(tts) = tts_plugin {
            let branch = tts.branch.with_cache(Arc::clone(&stage_cache));
            if tts.after_translate && translate {
                tts_post_plugin = Some(branch);
                // Do not bypass a post-translation pre-TTS plugin with untransformed original speech.
                skip_sync_original_tts = true;
            } else {
                skip_sync_original_tts = true;
                if speaks || mic_original.is_some() {
                    tts_task = Some(TtsTask::start(
                        branch,
                        SpeechStage::Original,
                        message.to_owned(),
                        MAX_CHAIN_TIMEOUT,
                    ));
                }
            }
        }
        // The speech server gets ready while the text is translated, so that the translation's
        // speech starts sooner (#556).
        if mic_original.is_none() && translate && (speaks || mic_voice.is_some()) {
            self.warm_speech(mic_voice.is_some(), snapshot.destinations());
        }
        if !skip_sync_original_tts {
            let orig_tts_chain = has_utilities
                .then(|| {
                    active_project
                        .as_ref()
                        .map(|p| p.graph.sink_utility_chain(source, plan::runtimes::SPEECH, false))
                })
                .flatten()
                .unwrap_or_default();
            let orig_tts_outcome = if orig_tts_chain.is_empty() {
                utility::UtilityOutcome::Immediate(vec![message.to_owned()])
            } else {
                self.messages().utilities.evaluate_chain(
                    &orig_tts_chain,
                    message,
                    utility_ctx.as_ref().expect("ctx initialized when has_utilities"),
                    utility_cache.as_mut().expect("cache initialized when has_utilities"),
                )
            };
            match orig_tts_outcome {
                utility::UtilityOutcome::Immediate(texts) => {
                    for text in texts {
                        if let Some(mic) = mic_original {
                            let mut updated = mic.update.clone();
                            updated.text.clone_from(&text);
                            self.publish_mic_voice(
                                &mic.snapshot,
                                &updated,
                                &snapshot.tab,
                                snapshot.source_language.as_deref(),
                                &snapshot.target,
                                &[],
                                &[],
                                &[],
                                &current,
                            );
                        }
                        if speaks_original {
                            self.speak(SpeechStage::Original, spec, &snapshot, id.as_ref(), &text, &[], voice, &current, &mut failures);
                        }
                    }
                }
                utility::UtilityOutcome::Delayed(items) => {
                    if speaks_original {
                        for (delay_ms, text) in items {
                            self.schedule_delayed_tts(
                                std::time::Duration::from_millis(delay_ms),
                                utility_gen,
                                epoch,
                                *spec,
                                Arc::clone(&snapshot),
                                id.clone(),
                                SpeechStage::Original,
                                text,
                                Vec::new(),
                                voice,
                            );
                        }
                    }
                }
                utility::UtilityOutcome::Dropped => {}
            }
        }

        // Pre-translation built-in utility chain (rate limit, debounce, etc.) runs before
        // `core.translate` and before any pre-translate plugin. Dropping is intentional flow
        // control (not an error); queued items resume translation on a non-blocking timer.
        let mut post_translate_budget = MAX_CHAIN_TIMEOUT;
        let mut pre_translate_failed = false;
        let mut pre_translate_suppressed = false;
        let mut translate_input: Option<String> = None;
        let mut pre_translate_guard: Option<Arc<Branch>> = None;
        if translate && feature_enabled && current() && has_utilities
            && let Some(project) = active_project.as_ref()
        {
            let pre_chain = project.graph.pre_translate_utility_chain(source);
            if !pre_chain.is_empty() {
                match self.messages().utilities.evaluate_chain(
                    &pre_chain,
                    message,
                    utility_ctx.as_ref().expect("ctx initialized when has_utilities"),
                    utility_cache.as_mut().expect("cache initialized when has_utilities"),
                ) {
                    utility::UtilityOutcome::Immediate(texts) => {
                        if let Some(first) = texts.into_iter().next() {
                            translate_input = Some(first);
                        } else {
                            pre_translate_suppressed = true;
                        }
                    }
                    utility::UtilityOutcome::Delayed(items) => {
                        pre_translate_suppressed = true;
                        for (delay_ms, delayed_text) in items {
                            self.schedule_delayed_pre_translate(
                                std::time::Duration::from_millis(delay_ms),
                                utility_gen,
                                epoch,
                                *spec,
                                upstream,
                                Arc::clone(&snapshot),
                                id.clone(),
                                source.to_owned(),
                                delayed_text,
                                voice_generation,
                                voices.cloned(),
                            );
                        }
                    }
                    utility::UtilityOutcome::Dropped => {
                        pre_translate_suppressed = true;
                    }
                }
            }
        }

        // Pre-translation plugin chain (Tier 3, ADR-032): transforms text before `core.translate`
        // and passes the remaining cumulative chain budget to downstream post-translation plugins.
        // Failure, blank output or word-filter rejection stops the translated branch without
        // falling back to translating the original text.
        if translate && !pre_translate_suppressed && feature_enabled && current()
            && let Some(pre_branch) = active_project
                .as_ref()
                .and_then(|p| self.plugin_pre_translate_branch(p, source))
        {
            let pre_branch = pre_branch
                .with_cache(Arc::clone(&stage_cache))
                .with_cancel(Arc::clone(&sink_alive));
            let plugin_in = translate_input.as_deref().unwrap_or(message);
            match pre_branch.run_with_budget(plugin_in, MAX_CHAIN_TIMEOUT) {
                Ok((transformed, remaining))
                    if current()
                        && pre_branch.accepts_output(&transformed)
                        && pre_branch.delivery_guard().is_some() =>
                {
                    post_translate_budget = remaining;
                    translate_input = Some(transformed);
                    pre_translate_guard = Some(Arc::new(pre_branch));
                }
                _ => {
                    pre_translate_failed = true;
                    if current() {
                        self.output_failed("translation", spec, id.as_ref(), &current, &mut failures);
                    }
                }
            }
        }

        // Translation
        let mut translations: Vec<String> = Vec::new();
        let mut outcomes: Vec<super::translation::Translated> = Vec::new();
        let mut translate_ms = 0;
        if translate && !pre_translate_failed && !pre_translate_suppressed {
            if !current() { return None }
            let translate_started = Instant::now();
            let input_for_translate = translate_input.as_deref().unwrap_or(message);
            let result = self.translate_message(spec, &snapshot, input_for_translate, voices);
            translate_ms = translate_started.elapsed().as_millis();
            if !current() || result.is_err() {
                // Slow translation is kept even when the message goes no further.
                self.record_latency(spec, upstream.asr_ms(), translate_ms, started.elapsed().as_millis(), true);
            }
            if !current() {
                return None;
            }
            match result {
                Ok(done) => {
                    outcomes = done;
                    translations = outcomes.iter().map(|o| o.text.clone()).collect();
                    if outcomes.iter().any(|o| !o.success) {
                        self.fall_back_to_local(&snapshot);
                        self.notify_error(
                            super::run_endpoint("error_translation_engine"),
                            ErrorReply::new(UiErrorCode::TranslationEngineLimit, Value::Null),
                        );
                    }
                }
                Err(vram) => {
                    if feature_enabled {
                        self.file_text(source, admitted_at, interval, None, true);
                    }
                    self.step("Translation: the GPU ran out of memory; translation was turned off");
                    self.notify_error(
                        super::run_endpoint(spec.vram_notification),
                        ErrorReply::new(spec.vram_code, json!(vram)),
                    );
                    let _ = config.write(keys::ENABLE_TRANSLATION, false);
                    self.notify_error(
                        super::run_endpoint("enable_translation"),
                        ErrorReply::new(UiErrorCode::TranslationDisabledVram, json!(false)),
                    );
                    if spec.push.is_some() {
                        return None;
                    }
                    let mut result = Map::new();
                    if spec.realtime {
                        result.insert("delivery_outcome".into(), json!("failed"));
                        result.insert("delivery_reason".into(), json!("processing_failed"));
                    }
                    result.insert("id".into(), id.map_or(Value::Null, Value::String));
                    result.insert("original".into(), json!({ "message": message, "transliteration": [] }));
                    let empty: Vec<Value> =
                        slots.iter().map(|_| json!({ "message": "", "transliteration": [] })).collect();
                    result.insert("translations".into(), Value::Array(empty));
                    return Some(Value::Object(result));
                }
            }
        }
        if !current() {
            return None;
        }

        if feature_enabled {
            let first = outcomes.first().filter(|o| o.success && o.provenance == "translated").map(|o| o.text.as_str());
            self.file_text_with_cache(
                source,
                admitted_at,
                interval,
                first,
                true,
                Some(&stage_cache),
                post_translate_budget,
            );
        }
        let mut post_sink_tasks: Vec<SinkTask> = Vec::new();
        if feature_enabled && current() && !post_sinks.is_empty() && !pre_translate_failed {
            let sink_text = if translate && !translations.is_empty() {
                let successful: Vec<&str> = outcomes
                    .iter()
                    .filter(|o| o.success && !o.text.trim().is_empty())
                    .map(|o| o.text.as_str())
                    .collect();
                if successful.is_empty() {
                    None
                } else {
                    Some(successful.join(" / "))
                }
            } else if !translate {
                Some(message.to_owned())
            } else {
                None
            };
            if let Some(text) = sink_text {
                for branch in post_sinks {
                    post_sink_tasks.push(SinkTask::start(
                        branch,
                        text.clone(),
                        post_translate_budget,
                        Arc::clone(&sink_alive),
                    ));
                }
            }
        }

        // Readings
        let mut readings_message = Value::Array(Vec::new());
        let mut readings_translations: Vec<Value> = Vec::new();
        let readings = snapshot.hiragana || snapshot.romaji;
        if readings {
            let own = if spec.readings_by_own_language {
                snapshot.your.first().map(|own| own.language.clone())
            } else {
                snapshot.source_language.clone()
            };
            if own.as_deref() == Some("Japanese") {
                readings_message = self.readings(message, &snapshot);
            }
        }
        for (slot, text) in slots.iter().zip(&translations) {
            if readings && snapshot.destinations().get(slot).is_some_and(|target| target.language == "Japanese") {
                readings_translations.push(self.readings(text, &snapshot));
            } else {
                readings_translations.push(Value::Array(Vec::new()));
            }
        }
        if !current() {
            return None;
        }

        let mut payload = Map::new();
        if let Some(id) = &id {
            payload.insert("id".into(), json!(id));
        }
        payload.insert("original".into(), json!({ "message": message, "transliteration": readings_message }));
        let translated: Vec<Value> = translations
            .iter()
            .zip(&readings_translations)
            .map(|(text, readings)| json!({ "message": text, "transliteration": readings }))
            .collect();
        payload.insert("translations".into(), Value::Array(translated));
        if let Some(source) = spec.payload_source {
            payload.insert("source".into(), json!(source));
        }

        let graph_source_id = source
            .strip_prefix("phrase_source:")
            .or_else(|| keyboard_node(source));
        // Sends the line to the chatbox: `transformed` is what the plugin on this route made of it.
        let send_chatbox = |gate: Setting<bool>,
                            sequence: u64,
                            route: crate::config::RouteSwitch,
                            transformed: Option<(Arc<Branch>, Result<String, Fault>)>,
                            payload: &mut Map<String, Value>,
                            failures: &mut Vec<Value>| {
            let rejected = std::cell::Cell::new(false);
            let switched_off = std::cell::Cell::new(false);
            let live_route = || {
                if !current() {
                    return None;
                }
                let live = self.chatbox_route_for(spec, graph_source_id);
                let enabled = self.config().read(gate) && live.on;
                if !enabled {
                    switched_off.set(true);
                }
                enabled.then_some(live)
            };
            let send = || self.messages().chatbox.lock().unwrap().send(sequence, || {
                if live_route().is_none() {
                    return Ok(false);
                }
                // Translation may have been switched off while waiting for the OSC lock.
                let delivery = std::cell::Cell::new(None);
                self.chatbox_send(&|| {
                    let live = live_route()?;
                    if let Some((branch, result)) = &transformed {
                        let text = result.as_ref().ok()?;
                        if route.translate != live.translate {
                            return None;
                        }
                        if !branch.accepts_output(text) {
                            rejected.set(true);
                            return None;
                        }
                        let translated = snapshot.translation_enabled && live.translate;
                        let formatted = if translated {
                            let original = if snapshot.send_only_translated { "" } else { message };
                            format_message(&snapshot.format_parts, std::slice::from_ref(text), original)
                        } else {
                            format_message(&snapshot.format_parts, &[], text)
                        };
                        if !branch.accepts_output(&formatted) {
                            rejected.set(true);
                            return None;
                        }
                        let Some(guard) = branch.delivery_guard() else {
                            rejected.set(true);
                            return None;
                        };
                        delivery.set(Some(guard));
                        return Some(formatted);
                    }
                    let translated = snapshot.translation_enabled && live.translate;
                    if translated
                        && let Some(pre) = &pre_translate_guard
                    {
                        let Some(guard) = pre.delivery_guard() else {
                            rejected.set(true);
                            return None;
                        };
                        delivery.set(Some(guard));
                    }
                    let original = if snapshot.send_only_translated && translated { "" } else { message };
                    let sent: &[String] = if translated { &translations } else { &[] };
                    Some(format_message(&snapshot.format_parts, sent, original))
                })
            });
            // A realtime final that reached the chatbox is delivered even if it expires
            // after (`output_progress`, decision 15).
            if live_route().is_some() && let Some(adapters) = self.adapters() {
                adapters.reopen_osc(&current);
            }
            let sent = match output {
                Some(output) => {
                    let mut sent = Ok(Chatbox::Withheld);
                    output(&mut || {
                        sent = send();
                        matches!(sent, Ok(Chatbox::Sent))
                    });
                    sent
                }
                None => send(),
            };
            if let Ok(sent) = &sent {
                // Switched off while it waited is off, as before the first check.
                Self::io_trace_chatbox(trace.as_ref(), match sent {
                    Chatbox::Sent => "sent",
                    Chatbox::Superseded { .. } => "superseded",
                    Chatbox::Withheld if switched_off.get() => "off",
                    Chatbox::Withheld => "withheld",
                });
            }
            match sent {
                Ok(Chatbox::Sent) => {}
                Ok(Chatbox::Withheld) if switched_off.get() => {
                    // Same outcome as a route disabled before the first check.
                    if spec.format == "SEND" {
                        payload.insert("delivery_reason".into(), json!("vrchat_off"));
                    }
                }
                Ok(Chatbox::Withheld) if (rejected.get() || matches!(transformed, Some((_, Err(_))))) && current() => {
                    self.output_failed("osc", spec, id.as_ref(), &current, failures);
                    if spec.realtime && spec.kind == "mic" {
                        payload.insert("delivery_outcome".into(), json!("not_delivered"));
                    }
                }
                Ok(skipped) => {
                    // A message the order skips is one the user would not otherwise know
                    // was not sent (RR-10, #1999): the log says so, without the text, and a
                    // row of the user's own says why.
                    if let Chatbox::Superseded { newer } = skipped {
                        self.step_with(
                            "Chatbox: not sent because a later message went out first",
                            &json!({ "source": spec.kind, "sequence": sequence, "sent": newer }),
                        );
                        if spec.format == "SEND" {
                            payload.insert("delivery_reason".into(), json!("superseded"));
                        }
                    }

                    if spec.realtime && spec.kind == "mic" {
                        payload.insert("delivery_outcome".into(), json!("not_delivered"));
                    }
                }
                Err(_) => self.output_failed("osc", spec, id.as_ref(), &current, failures),
            }
        };
        // The chatbox. A line that goes through a plugin is sent once the plugin has answered,
        // which can take two seconds: the outputs that do not depend on the answer go first.
        let mut transforming = None;
        if feature_enabled {
            let destination = plan.map_or(spec.chatbox, |p| p.chatbox);
            if let (Some(gate), Some(sequence)) = (destination, sequence) {
                let route = self.chatbox_route_for(spec, graph_source_id);
                // The route's own switch (#1077) turns its chatbox off as the setting does, and
                // its translation switch sends the original alone.
                if !config.read(gate) || !route.on {
                    Self::io_trace_chatbox(trace.as_ref(), "off");
                    if spec.format == "SEND" {
                        payload.insert("delivery_reason".into(), json!("vrchat_off"));
                    }
                } else if (pre_translate_failed || pre_translate_suppressed) && route.translate {
                    // A pre-translation plugin or utility node feeding this translated chatbox
                    // branch stopped. Never fall back to sending the untransformed original text.
                    Self::io_trace_chatbox(trace.as_ref(), "withheld");
                    if spec.realtime && spec.kind == "mic" {
                        payload.insert("delivery_outcome".into(), json!("not_delivered"));
                    }
                } else if current() {
                    let translated = snapshot.translation_enabled && route.translate;
                    let chatbox_chain = has_utilities
                        .then(|| {
                            active_project
                                .as_ref()
                                .map(|p| p.graph.sink_utility_chain(source, "core.chatbox", translated))
                        })
                        .flatten()
                        .unwrap_or_default();
                    let chatbox_raw = if translated {
                        outcomes
                            .iter()
                            .filter(|o| o.success && !o.text.trim().is_empty())
                            .map(|o| o.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" / ")
                    } else {
                        message.to_owned()
                    };
                    let chatbox_outcome = if chatbox_chain.is_empty() {
                        utility::UtilityOutcome::Immediate(vec![chatbox_raw.clone()])
                    } else {
                        self.messages().utilities.evaluate_chain(
                            &chatbox_chain,
                            &chatbox_raw,
                            utility_ctx.as_ref().expect("ctx initialized when has_utilities"),
                            utility_cache.as_mut().expect("cache initialized when has_utilities"),
                        )
                    };
                    match chatbox_outcome {
                        utility::UtilityOutcome::Dropped => {
                            Self::io_trace_chatbox(trace.as_ref(), "withheld");
                        }
                        utility::UtilityOutcome::Delayed(items) => {
                            Self::io_trace_chatbox(trace.as_ref(), "withheld");
                            for (delay_ms, text) in items {
                                let seq = self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1;
                                if delay_ms == 0 {
                                    self.send_utility_chatbox(
                                        spec,
                                        gate,
                                        seq,
                                        route,
                                        &snapshot,
                                        message,
                                        &text,
                                        translated,
                                        graph_source_id,
                                        &current,
                                    );
                                } else {
                                    self.schedule_delayed_chatbox(
                                        std::time::Duration::from_millis(delay_ms),
                                        utility_gen,
                                        epoch,
                                        *spec,
                                        gate,
                                        seq,
                                        route,
                                        Arc::clone(&snapshot),
                                        message.to_owned(),
                                        text,
                                        translated,
                                        graph_source_id.map(str::to_owned),
                                    );
                                }
                            }
                        }
                        utility::UtilityOutcome::Immediate(texts) => {
                            let plugin = self.active_project().and_then(|p| self.plugin_branch(&p, spec.kind, "core.chatbox"));
                            if let Some(branch) = plugin {
                                let branch = branch.with_cache(Arc::clone(&stage_cache));
                                let input = texts.into_iter().next().unwrap_or(chatbox_raw);
                                #[cfg(test)]
                                self.received_by("plugin");
                                let budget = if translated { post_translate_budget } else { MAX_CHAIN_TIMEOUT };
                                let running = Transform::start(branch, input, budget);
                                transforming = Some((gate, sequence, route, running));
                            } else if chatbox_chain.is_empty() {
                                send_chatbox(gate, sequence, route, None, &mut payload, &mut failures);
                            } else {
                                for text in texts {
                                    let seq = self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1;
                                    self.send_utility_chatbox(
                                        spec,
                                        gate,
                                        seq,
                                        route,
                                        &snapshot,
                                        message,
                                        &text,
                                        translated,
                                        graph_source_id,
                                        &current,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // Caption plugin (Tier 2, ADR-032): starts concurrently with chatbox and other outputs
        // so slow caption plugins never block chatbox, TTS, WebSocket or files.
        let caption_wired = plugin_input.as_ref().is_none_or(|id| {
            if let Some(node_id) = id
                .strip_prefix("phrase_source:")
                .or_else(|| id.strip_prefix("screen_region:"))
                .or_else(|| keyboard_node(id))
            {
                active_project.as_ref().is_some_and(|p| {
                    p.graph.nodes.iter().any(|n| {
                        n.kind == "core.caption" && p.graph.has_enabled_path_in_graph(node_id, &n.id)
                    })
                })
            } else {
                active_project.as_ref().is_some_and(|p| {
                    p.graph.plugin_route(id).is_some_and(|route| route.is_ok_and(|route|
                        route.enabled_destinations(&p.graph).any(|dest| dest.sink == "core.caption")))
                })
            }
        });
        let mut caption_suppressed = !caption_wired;
        let caption_task = if feature_enabled && current() {
            active_project
                .as_ref()
                .and_then(|p| self.plugin_caption_branch(p, source))
                .and_then(|cap| {
                    if cap.after_translate && pre_translate_failed {
                        caption_suppressed = true;
                        return None;
                    }
                    let transforms_translation =
                        cap.after_translate && snapshot.translation_enabled && !translations.is_empty();
                    let inputs = if transforms_translation {
                        translations.clone()
                    } else {
                        vec![message.to_owned()]
                    };
                    let budget = if cap.after_translate {
                        post_translate_budget
                    } else {
                        MAX_CHAIN_TIMEOUT
                    };
                    Some(CaptionTask::start(
                        cap.branch.with_cache(Arc::clone(&stage_cache)),
                        inputs,
                        transforms_translation,
                        budget,
                        Arc::clone(&sink_alive),
                    ))
                })
        } else {
            None
        };
        let caption_only_via_translate = active_project
            .as_ref()
            .is_some_and(|p| p.graph.caption_only_via_translate(source));
        if (pre_translate_failed || pre_translate_suppressed)
            && !caption_suppressed
            && caption_only_via_translate
        {
            caption_suppressed = true;
        }
        let mut caption_utility_text: Option<String> = None;
        let mut caption_utility_translations: Option<Vec<String>> = None;
        if has_utilities && feature_enabled && current() && !caption_suppressed && caption_task.is_none()
            && let Some(project) = active_project.as_ref()
        {
            let post_cap_chain = if snapshot.translation_enabled && !translations.is_empty() && !pre_translate_suppressed {
                project.graph.sink_utility_chain(source, "core.caption", true)
            } else {
                Vec::new()
            };
            let direct_cap_chain = project.graph.sink_utility_chain(source, "core.caption", false);
            if !post_cap_chain.is_empty() {
                let joined = translations.join(" / ");
                match self.messages().utilities.evaluate_chain(
                    &post_cap_chain,
                    &joined,
                    utility_ctx.as_ref().expect("ctx initialized when has_utilities"),
                    utility_cache.as_mut().expect("cache initialized when has_utilities"),
                ) {
                    utility::UtilityOutcome::Immediate(texts) => {
                        if let Some(first) = texts.into_iter().next() {
                            caption_utility_translations = Some(vec![first]);
                        } else {
                            caption_suppressed = true;
                        }
                    }
                    utility::UtilityOutcome::Delayed(items) => {
                        caption_suppressed = true;
                        for (delay_ms, text) in items {
                            self.schedule_delayed_caption(
                                std::time::Duration::from_millis(delay_ms),
                                utility_gen,
                                epoch,
                                *spec,
                                Arc::clone(&snapshot),
                                message.to_owned(),
                                vec![text],
                                voices.cloned(),
                            );
                        }
                    }
                    utility::UtilityOutcome::Dropped => {
                        caption_suppressed = true;
                    }
                }
            } else if !direct_cap_chain.is_empty() {
                match self.messages().utilities.evaluate_chain(
                    &direct_cap_chain,
                    message,
                    utility_ctx.as_ref().expect("ctx initialized when has_utilities"),
                    utility_cache.as_mut().expect("cache initialized when has_utilities"),
                ) {
                    utility::UtilityOutcome::Immediate(texts) => {
                        if let Some(first) = texts.into_iter().next() {
                            caption_utility_text = Some(first);
                        } else {
                            caption_suppressed = true;
                        }
                    }
                    utility::UtilityOutcome::Delayed(items) => {
                        caption_suppressed = true;
                        for (delay_ms, text) in items {
                            self.schedule_delayed_caption(
                                std::time::Duration::from_millis(delay_ms),
                                utility_gen,
                                epoch,
                                *spec,
                                Arc::clone(&snapshot),
                                text,
                                translations.clone(),
                                voices.cloned(),
                            );
                        }
                    }
                    utility::UtilityOutcome::Dropped => {
                        caption_suppressed = true;
                    }
                }
            }
        }
        if caption_suppressed {
            payload.insert("desktop_caption".into(), json!(false));
        }

        // The translated speech, before the outputs that take time: drawing a VR overlay's
        // picture takes tens of milliseconds, and the voice would wait for it (#556). Each request
        // checks that the message is still current, and a stop drops speech already queued by its
        // generation, as before.
        // Transform only the chosen translation. Pairing the first successful text with
        // another slot's language would send the wrong words to its model.
        let mut speech_slot = None;
        if let Some(branch) = tts_post_plugin {
            let selected = mic_voice.map(|mic| mic.snapshot.target_slot().to_owned())
                .or_else(|| self.voice().map(|v| v.settings_in_use().target_slot));
            speech_slot = selected.map_or(Some(0), |slot| slots.iter().position(|s| s == &slot));
            if !pre_translate_failed
                && !pre_translate_suppressed
                && current()
                && (speaks || mic_voice.is_some_and(|mic| !mic.snapshot.speaks_original()))
                && let Some(chosen) = speech_slot.and_then(|index| outcomes.get(index))
                && chosen.success && chosen.provenance == "translated" && !chosen.text.trim().is_empty()
            {
                tts_task = Some(TtsTask::start(
                    branch,
                    SpeechStage::Translated,
                    chosen.text.clone(),
                    post_translate_budget,
                ));
            }
        } else if !skip_sync_original_tts && !pre_translate_suppressed {
            let post_tts_chain = has_utilities
                .then(|| {
                    active_project
                        .as_ref()
                        .map(|p| p.graph.sink_utility_chain(source, plan::runtimes::SPEECH, true))
                })
                .flatten()
                .unwrap_or_default();
            if post_tts_chain.is_empty() {
                if speaks_translated {
                    let outcome: Vec<_> = outcomes.clone();
                    self.speak_translated(spec, &snapshot, id.as_ref(), message, &outcome, voice, &current, &mut failures);
                }
                if let Some(mic_voice) = mic_voice.filter(|mic| !mic.snapshot.speaks_original()) {
                    let translations: Vec<String> = outcomes.iter().map(|o| o.text.clone()).collect();
                    let success: Vec<bool> = outcomes.iter().map(|o| o.success).collect();
                    let provenance: Vec<&str> = outcomes.iter().map(|o| o.provenance).collect();
                    self.publish_mic_voice(
                        &mic_voice.snapshot,
                        &mic_voice.update,
                        &snapshot.tab,
                        snapshot.source_language.as_deref(),
                        &snapshot.target,
                        &translations,
                        &success,
                        &provenance,
                        &current,
                    );
                }
            } else if speaks_translated && !outcomes.is_empty() {
                let joined = outcomes
                    .iter()
                    .filter(|o| o.success && !o.text.trim().is_empty())
                    .map(|o| o.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" / ");
                match self.messages().utilities.evaluate_chain(
                    &post_tts_chain,
                    &joined,
                    utility_ctx.as_ref().expect("ctx initialized when has_utilities"),
                    utility_cache.as_mut().expect("cache initialized when has_utilities"),
                ) {
                    utility::UtilityOutcome::Immediate(texts) => {
                        for text in texts {
                            let mut replaced = outcomes.clone();
                            if let Some(first) = replaced.first_mut() {
                                first.text = text;
                            }
                            self.speak_translated(spec, &snapshot, id.as_ref(), message, &replaced, voice, &current, &mut failures);
                        }
                    }
                    utility::UtilityOutcome::Delayed(items) => {
                        for (delay_ms, text) in items {
                            let mut replaced = outcomes.clone();
                            if let Some(first) = replaced.first_mut() {
                                first.text = text;
                            }
                            self.schedule_delayed_tts(
                                std::time::Duration::from_millis(delay_ms),
                                utility_gen,
                                epoch,
                                *spec,
                                Arc::clone(&snapshot),
                                id.clone(),
                                SpeechStage::Translated,
                                message.to_owned(),
                                replaced,
                                voice,
                            );
                        }
                    }
                    utility::UtilityOutcome::Dropped => {}
                }
            }
        }

        let push_row = |payload: &Map<String, Value>| {
            if let Some(name) = spec.push.filter(|_| current()) {
                let mut row = payload.clone();
                if row.get("desktop_caption") != Some(&json!(false)) {
                    row.insert("desktop_caption".into(), json!(if plugin_input.is_some() { caption_wired } else { self.captions_take(spec.source()) }));
                }
                self.notify(name, Value::Object(row));
            }
        };
        let draw_overlays = |cap_message: &str,
                             cap_translations: &[String],
                             cap_readings_message: &Value,
                             cap_readings_translations: &[Value],
                             guard_branch: Option<Arc<Branch>>,
                             failures: &mut Vec<Value>| {
            // The VR overlay area shows it unless a hook replaces it.
            let custom = self.messages().hooks.read().unwrap().overlay.clone();
            let route = spec.caption_route();
            for (log, applies, switch) in [
                (OverlayLog::Small, spec.small_log, keys::OVERLAY_SMALL_LOG),
                (OverlayLog::Large, spec.large_log, keys::OVERLAY_LARGE_LOG),
            ] {
                if !applies || !config.read(switch) || !current() {
                    continue;
                }
                // A queued final needs both texts until the worker knows the route.
                let translation_enabled = snapshot.translation_enabled;
                let event = OverlayMessage {
                    log,
                    kind: spec.kind,
                    direction: spec.overlay_direction,
                    message: Some(cap_message.to_owned()),
                    source_language: snapshot.source_language.clone(),
                    translations: cap_translations.to_vec(),
                    languages: language_payload(snapshot.destinations()),
                    transliteration_message: cap_readings_message.clone(),
                    transliteration_translations: Value::Array(cap_readings_translations.to_vec()),
                    only_translated: snapshot.overlay_only_translated,
                    speakers: voices.map(|v| v.speakers.clone()).unwrap_or_default(),
                    session: voices.map(|v| v.session.clone()),
                    redraw_until: None,
                    target_languages: Vec::new(),
                };
                let current = session_current.clone();
                let guard_branch = guard_branch.clone();
                let (custom, spec, id) = (custom.clone(), *spec, id.clone());
                let draw = move |core: &Core, failures: &mut Vec<Value>| {
                    let Some(event) = event.for_route(core.output_route(route), translation_enabled) else { return };
                    // Hold the plugin delivery guard across overlay drawing so a rewire or disable
                    // serializes against drawing even for queued realtime captions.
                    let _plugin_guard = match &guard_branch {
                        Some(branch) => {
                            let Some(guard) = branch.delivery_guard() else {
                                return;
                            };
                            Some(guard)
                        }
                        None => None,
                    };
                    // RO-17 selects text once per picture. Only cancellation or
                    // disabling the log or route can revoke it during drawing.
                    let still = || current() && core.config().read(switch) && core.output_route(route).on;
                    if !still() {
                        return;
                    }
                    let result = match custom {
                        Some(hook) => hook(&event),
                        None => core.show_overlay_log(log == OverlayLog::Small, &event, &still),
                    };
                    if result.is_err() {
                        let output = if log == OverlayLog::Small { "overlay_small" } else { "overlay_large" };
                        core.output_failed(output, &spec, id.as_ref(), &still, failures);
                    }
                };
                if spec.realtime {
                    let core = Arc::downgrade(self);
                    self.draw_after_captions(Box::new(move || {
                        if let Some(core) = core.upgrade() {
                            draw(&core, &mut Vec::new());
                        }
                    }));
                } else {
                    draw(self, failures);
                }
            }
        };
        if feature_enabled {
            // The VR overlay (runs synchronously when no caption plugin is attached)
            if caption_task.is_none() && !caption_suppressed {
                let overlay_guard = pre_translate_guard
                    .as_ref()
                    .filter(|_| caption_only_via_translate)
                    .cloned();
                let cap_msg = caption_utility_text.as_deref().unwrap_or(message);
                let cap_tx = caption_utility_translations.as_deref().unwrap_or(&translations);
                draw_overlays(
                    cap_msg,
                    cap_tx,
                    &readings_message,
                    &readings_translations,
                    overlay_guard,
                    &mut failures,
                );
            }

            // The clipboard (the microphone only)
            if spec.clipboard && config.read(keys::ENABLE_CLIPBOARD) && current() {
                let text = format_message(&snapshot.format_parts, &translations, message);
                if current() && self.config().read(keys::ENABLE_CLIPBOARD) {
                    (self.services().messages.clipboard)(&text);
                }
            }

            // The UI. Its row says how the chatbox and caption plugins went.
            if transforming.is_none() && caption_task.is_none() {
                push_row(&payload);
            }

            // The general conversation feed. Keyboard input flows strictly to
            // explicitly wired graph nodes and never leaks to the unwired legacy WebSocket feed.
            if !matches!(spec.kind, "trimasel_input" | "focused_text_input") && current() {
                let sources = if spec.multi_target { &snapshot.your } else { &snapshot.target };
                let mut event = json!({
                    "type": spec.websocket_type,
                    "src_languages": language_payload(sources),
                    "dst_languages": language_payload(snapshot.destinations()),
                    "message": message,
                    "translation": translations,
                    "transliteration": readings_translations,
                });
                // Who spoke (#1035), added to the fields above so that a receiver keeps working.
                let speakers = voices.map(|v| v.speakers.as_slice()).unwrap_or(&[]);
                event["speakers"] = json!(speakers);
                if self.config().read(keys::WEBSOCKET_SPEAKER_NAMES) {
                    let session = voices.map(|v| v.session.as_str()).unwrap_or("");
                    event["speaker_names"] = Value::Object(self.speaker_names.of(session, speakers));
                }
                if self.send_obs_translation(spec, upstream, &outcomes, voices, &current).is_err() {
                    self.output_failed("websocket", spec, id.as_ref(), &current, &mut failures);
                }
                if let Some(Err(_)) = self.websocket_send(&event.to_string()) {
                    self.output_failed("websocket", spec, id.as_ref(), &current, &mut failures);
                }
            }

            // The conversation log. Keyboard input flows strictly to wired graph sinks
            // (such as `core.file_append`) and never writes to the unwired legacy conversation log.
            if !matches!(spec.kind, "trimasel_input" | "focused_text_input") && config.read(keys::LOGGER_FEATURE) && current() {
                let joined =
                    if translations.is_empty() { String::new() } else { format!(" ({})", translations.join("/")) };
                let line = format!("{} {message}{joined}", spec.log_prefix);
                if self.write_conversation_log(&line).is_err() {
                    self.output_failed("logger", spec, id.as_ref(), &current, &mut failures);
                }
            }

            // Built-in local sinks (`core.file_append` and `core.osc_send`): strictly opt-in via
            // explicit consent, respecting Stop all and receiver-side isolation.
            if current()
                && let Some(project) = active_project.as_ref()
            {
                let sink_ctx = utility_ctx.clone().unwrap_or_else(|| {
                    utility::UtilityContext::with_local_time(
                        spec.kind.to_owned(),
                        snapshot.source_language.clone().unwrap_or_default(),
                    )
                });
                let mut local_cache = utility_cache
                    .take()
                    .unwrap_or_else(|| self.messages().utilities.begin_message_eval());
                self.deliver_local_sinks(
                    project,
                    spec,
                    source,
                    message,
                    &translations,
                    snapshot.translation_enabled && !pre_translate_suppressed,
                    &sink_ctx,
                    &mut local_cache,
                    utility_gen,
                    epoch,
                    &current,
                );
            }
        }
        let deferred_push = transforming.is_some() || caption_task.is_some();
        if let Some((gate, sequence, route, running)) = transforming {
            send_chatbox(gate, sequence, route, Some(running.finish()), &mut payload, &mut failures);
        }
        let mut caption_guard_branch: Option<Arc<Branch>> = None;
        if let Some(task) = caption_task {
            let (branch, transforms_translation, result) = task.finish();
            let accepted = result.ok().filter(|outputs| {
                if !current() || outputs.is_empty() {
                    return false;
                }
                if transforms_translation {
                    outputs.iter().zip(&translations).all(|(out, orig)| {
                        orig.trim().is_empty() || branch.accepts_output(out)
                    }) && outputs.iter().any(|out| !out.trim().is_empty())
                } else {
                    branch.accepts_output(&outputs[0])
                }
            });
            let committed = accepted.filter(|_| branch.delivery_guard().is_some());
            if let Some(outputs) = committed {
                caption_guard_branch = Some(Arc::clone(&branch));
                if transforms_translation {
                    let mut cap_readings_translations = Vec::with_capacity(outputs.len());
                    for (slot, text) in slots.iter().zip(&outputs) {
                        if readings
                            && !text.trim().is_empty()
                            && snapshot
                                .destinations()
                                .get(slot)
                                .is_some_and(|target| target.language == "Japanese")
                        {
                            cap_readings_translations.push(self.readings(text, &snapshot));
                        } else {
                            cap_readings_translations.push(Value::Array(Vec::new()));
                        }
                    }
                    let joined: Vec<&str> = outputs
                        .iter()
                        .filter(|t| !t.trim().is_empty())
                        .map(String::as_str)
                        .collect();
                    payload.insert("caption_translated_text".into(), json!(joined.join(" / ")));
                    let rows: Vec<Value> = outputs
                        .iter()
                        .zip(&cap_readings_translations)
                        .map(|(text, r)| json!({ "message": text, "transliteration": r }))
                        .collect();
                    payload.insert("caption_translations".into(), Value::Array(rows));
                    draw_overlays(
                        message,
                        &outputs,
                        &readings_message,
                        &cap_readings_translations,
                        Some(Arc::clone(&branch)),
                        &mut failures,
                    );
                } else {
                    let text = &outputs[0];
                    let own = if spec.readings_by_own_language {
                        snapshot.your.first().map(|own| own.language.clone())
                    } else {
                        snapshot.source_language.clone()
                    };
                    let cap_readings_message = if readings && own.as_deref() == Some("Japanese") {
                        self.readings(text, &snapshot)
                    } else {
                        Value::Array(Vec::new())
                    };
                    payload.insert("caption_text".into(), json!(text));
                    payload.insert(
                        "caption_original".into(),
                        json!({ "message": text, "transliteration": cap_readings_message }),
                    );
                    draw_overlays(
                        text,
                        &translations,
                        &cap_readings_message,
                        &readings_translations,
                        Some(Arc::clone(&branch)),
                        &mut failures,
                    );
                }
            } else {
                payload.insert("desktop_caption".into(), json!(false));
                if current() {
                    self.output_failed("caption", spec, id.as_ref(), &current, &mut failures);
                }
            }
        }
        if spec.realtime
            && let (Some(id), Some(branch)) = (&id, &caption_guard_branch)
        {
            self.store_realtime_caption_branch(id, Arc::clone(branch));
        }
        if let Some(task) = tts_task {
            let (branch, stage, result) = task.finish();
            let accepted = result
                .ok()
                .filter(|text| current() && branch.accepts_output(text));
            if let Some(text) = accepted {
                if branch.delivery_guard().is_some() {
                    match stage {
                        SpeechStage::Original => {
                            if let Some(mic) = mic_original {
                                let mut updated = mic.update.clone();
                                updated.text = text.clone();
                                self.publish_mic_voice(
                                    &mic.snapshot,
                                    &updated,
                                    &snapshot.tab,
                                    snapshot.source_language.as_deref(),
                                    &snapshot.target,
                                    &[],
                                    &[],
                                    &[],
                                    &current,
                                );
                            }
                            if speaks {
                                self.speak(
                                    SpeechStage::Original,
                                    spec,
                                    &snapshot,
                                    id.as_ref(),
                                    &text,
                                    &[],
                                    voice,
                                    &current,
                                    &mut failures,
                                );
                            }
                        }
                        SpeechStage::Translated => {
                            let mut replaced_outcomes = outcomes.clone();
                            if let Some(chosen) = speech_slot.and_then(|index| replaced_outcomes.get_mut(index)) {
                                chosen.text.clone_from(&text);
                            }
                            if speaks {
                                self.speak_translated(
                                    spec,
                                    &snapshot,
                                    id.as_ref(),
                                    message,
                                    &replaced_outcomes,
                                    voice,
                                    &current,
                                    &mut failures,
                                );
                            }
                            if let Some(mic_voice) = mic_voice.filter(|mic| !mic.snapshot.speaks_original()) {
                                let translations: Vec<String> =
                                    replaced_outcomes.iter().map(|o| o.text.clone()).collect();
                                let success: Vec<bool> =
                                    replaced_outcomes.iter().map(|o| o.success).collect();
                                let provenance: Vec<&str> =
                                    replaced_outcomes.iter().map(|o| o.provenance).collect();
                                self.publish_mic_voice(
                                    &mic_voice.snapshot,
                                    &mic_voice.update,
                                    &snapshot.tab,
                                    snapshot.source_language.as_deref(),
                                    &snapshot.target,
                                    &translations,
                                    &success,
                                    &provenance,
                                    &current,
                                );
                            }
                        }
                    }
                } else if current() {
                    self.output_failed("tts", spec, id.as_ref(), &current, &mut failures);
                }
            } else if current() {
                self.output_failed("tts", spec, id.as_ref(), &current, &mut failures);
            }
        }
        if deferred_push {
            let _notify_guard = match &caption_guard_branch {
                Some(branch) => match branch.delivery_guard() {
                    Some(guard) => Some(guard),
                    None => {
                        for key in [
                            "caption_text",
                            "caption_original",
                            "caption_translated_text",
                            "caption_translations",
                        ] {
                            payload.remove(key);
                        }
                        payload.insert("desktop_caption".into(), json!(false));
                        if current() {
                            self.output_failed("caption", spec, id.as_ref(), &current, &mut failures);
                        }
                        None
                    }
                },
                None => None,
            };
            push_row(&payload);
        }
        for task in pre_sink_tasks.into_iter().chain(post_sink_tasks) {
            if task.finish().is_err() && current() {
                self.output_failed("plugin_sink", spec, id.as_ref(), &current, &mut failures);
            }
        }

        if !current() {
            return None;
        }
        let history_source = plan.map_or(spec.kind, |p| p.history_source);
        if spec.kind != FOCUSED_TEXT_INPUT.kind {
            self.add_history(history_source, message, voices, &snapshot);
        }

        if !failures.is_empty() {
            payload.insert("output_failures".into(), Value::Array(failures));
        }
        let total = started.elapsed().as_millis();
        let translated = snapshot.translation_enabled.then_some(translations.as_slice());
        let failed: Vec<Value> = payload.get("output_failures").and_then(Value::as_array).cloned().unwrap_or_default();
        self.io_trace_publish(trace, translated, translate_ms, total.saturating_sub(translate_ms), &failed);
        self.record_latency(spec, upstream.asr_ms(), translate_ms, total, false);
        if spec.push.is_none() {
            return Some(Value::Object(payload));
        }
        None
    }

    /// `_recordMessageLatency`: the times of a message, without its text. Typed chat and the
    /// chat's reading write their line every time; recognised speech is counted in the speech
    /// diagnostics, and its line written only when a stage is slow (or recognition took 5 s or
    /// more). `pipeline_ms` runs from after the word filter to the last output; the total adds
    /// recognition. `aborted`: the message went no further than its translation.
    fn record_latency(&self, spec: &Spec, asr_ms: Option<u64>, translate_ms: u128, pipeline_ms: u128, aborted: bool) {
        #[cfg(test)]
        self.received_by("latency");
        let output_ms = pipeline_ms.saturating_sub(translate_ms);
        let total_ms = pipeline_ms + u128::from(asr_ms.unwrap_or(0));
        let asr = asr_ms.map(|ms| format!("asr={ms}ms ")).unwrap_or_default();
        let mut detail = format!("[latency][{}] {asr}translate={translate_ms}ms output={output_ms}ms total={total_ms}ms", spec.kind);
        if !matches!(spec.kind, "mic" | "speaker") {
            self.step(&detail);
            return;
        }
        let translate = if spec.realtime { Stage::RealtimeTranslate } else { Stage::Translate };
        let mut stages = vec![(translate, translate_ms as f64), (Stage::Output, output_ms as f64)];
        // Realtime recognition's time is not known: the server does not give it.
        if !spec.realtime {
            stages.push((Stage::Total, total_ms as f64));
        }
        if aborted {
            detail.push_str(" publication=aborted");
        }
        let event = if aborted { Diagnosed::MessageAborted } else { Diagnosed::Message };
        let slow_asr = asr_ms.is_some_and(|ms| ms as f64 >= astarot_transcription::diagnostics::SLOW_ASR_MS);
        self.transcription.diagnostics.record(spec.kind, event, &stages, Some(detail), slow_asr);
    }

    /// The translations of a message to every destination (`getInputTranslate`,
    /// `getOutputTranslate`), in slot order; several targets at the same time.
    /// `voices`: who spoke the message (#1034), for the AI providers.
    fn translate_message(
        &self,
        spec: &Spec,
        snapshot: &Snapshot,
        message: &str,
        voices: Option<&Voices>,
    ) -> Result<Vec<super::translation::Translated>, String> {
        let targets: Vec<(String, String)> = if spec.multi_target {
            snapshot.target.enabled().map(|(_, target)| (target.language.clone(), target.country.clone())).collect()
        } else {
            let own = snapshot.your.first();
            vec![own.map(|own| (own.language.clone(), own.country.clone())).unwrap_or_default()]
        };
        let one = |(language, country): &(String, String)| {
            self.translate(
                &snapshot.engine,
                &snapshot.weight,
                spec.source(),
                snapshot.source_language.as_deref(),
                language,
                country,
                message,
                voices,
                snapshot.history_generation,
                snapshot.custom_instructions.as_deref(),
            )
        };
        if targets.len() <= 1 {
            return targets.iter().map(one).collect();
        }
        std::thread::scope(|scope| {
            let handles: Vec<_> = targets.iter().map(|target| scope.spawn(move || one(target))).collect();
            handles
                .into_iter()
                .map(|h| {
                    // A thread that ended abnormally is not the GPU running out of memory (#394):
                    // only `Err` from the engine takes that path and turns translation off. This
                    // destination failed like an engine that could not translate it.
                    h.join().unwrap_or_else(|_| {
                        self.step("Translation: a translation thread ended abnormally");
                        Ok(super::translation::Translated { text: message.to_string(), success: false, provenance: "failed" })
                    })
                })
                .collect()
        })
    }

    /// The readings of a text (`convertMessageToTransliteration`). Without the dictionary there
    /// are none: the message goes out without them (Python failed the whole message).
    fn readings(&self, text: &str, snapshot: &Snapshot) -> Value {
        #[cfg(test)]
        self.received_by("readings");
        if !snapshot.hiragana && !snapshot.romaji {
            return Value::Array(Vec::new());
        }
        let tokenizer = self
            .messages()
            .readings
            .get_or_init(|| (self.services().messages.transliteration)(self.config().environment()))
            .clone();
        match astarot_translation::transliteration::convert(tokenizer.as_ref(), text, snapshot.hiragana, snapshot.romaji) {
            Ok(readings) => Value::Array(readings),
            Err(_) => {
                if !self.messages().no_readings_noted.swap(true, Ordering::SeqCst) {
                    let reason = tokenizer.unavailable_reason().map(|r| format!(" ({r})")).unwrap_or_default();
                    self.step(&format!("Transliteration: no dictionary{reason}; messages go out without readings"));
                }
                Value::Array(Vec::new())
            }
        }
    }

    /// One output of a message failed: kept in `failures` and told to the UI while the message
    /// is still wanted (`_runMessageSink`).
    pub(super) fn output_failed(
        &self,
        output: &str,
        spec: &Spec,
        id: Option<&String>,
        current: &dyn Fn() -> bool,
        failures: &mut Vec<Value>,
    ) {
        #[cfg(test)]
        self.received_by(if output == "overlay_large" { "display_error" } else { "output_error" });
        let failure = json!({ "output": output, "error_code": UiErrorCode::MessageOutputFailed.as_str() });
        failures.push(failure);
        self.step(&format!("Message output failed: {output}"));
        if current() {
            let data =
                json!({ "id": id, "source": spec.kind, "output": output, "error_code": UiErrorCode::MessageOutputFailed.as_str() });
            self.notify_error(
                super::run_endpoint("message_output_error"),
                ErrorReply::new(UiErrorCode::MessageOutputFailed, data),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_utility_chatbox(
        &self,
        spec: &Spec,
        gate: Setting<bool>,
        sequence: u64,
        route: crate::config::RouteSwitch,
        snapshot: &Snapshot,
        original_message: &str,
        text: &str,
        translated: bool,
        phrase_source_id: Option<&str>,
        current: &dyn Fn() -> bool,
    ) {
        if !current() || text.trim().is_empty() {
            return;
        }
        if spec.word_filter && self.matches_word_filter(text) {
            return;
        }
        let live_route = || {
            if !current() || !self.config().read(gate) {
                return None;
            }
            if let Some(phrase_id) = phrase_source_id {
                let project = self.active_project()?;
                let wired = project.graph.nodes.iter().any(|n| {
                    n.kind == "core.chatbox"
                        && n.consent_confirmed()
                        && project.graph.node_is_enabled_in_graph(&n.id)
                        && project.graph.has_enabled_path_in_graph(phrase_id, &n.id)
                });
                return wired.then_some(route);
            }
            let live = self.output_route(spec.chatbox_route());
            live.on.then_some(live)
        };
        if live_route().is_some() && let Some(adapters) = self.adapters() {
            adapters.reopen_osc(current);
        }
        let _ = self.messages().chatbox.lock().unwrap().send(sequence, || {
            if live_route().is_none() {
                return Ok(false);
            }
            self.chatbox_send(&|| {
                let live = live_route()?;
                if route.translate != live.translate {
                    return None;
                }
                let formatted = if translated {
                    let original = if snapshot.send_only_translated { "" } else { original_message };
                    format_message(&snapshot.format_parts, std::slice::from_ref(&text.to_owned()), original)
                } else {
                    format_message(&snapshot.format_parts, &[], text)
                };
                if spec.word_filter && self.matches_word_filter(&formatted) {
                    return None;
                }
                Some(formatted)
            })
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule_delayed_chatbox(
        self: &Arc<Self>,
        delay: std::time::Duration,
        utility_gen: u64,
        epoch: u64,
        spec: Spec,
        gate: Setting<bool>,
        sequence: u64,
        route: crate::config::RouteSwitch,
        snapshot: Arc<Snapshot>,
        original_message: String,
        text: String,
        translated: bool,
        phrase_source_id: Option<String>,
    ) {
        let weak = Arc::downgrade(self);
        self.messages().utilities.schedule(delay, utility_gen, move || {
            let Some(core) = weak.upgrade() else { return };
            let still = || !core.shutdown_requested() && core.delivery.current(epoch);
            core.send_utility_chatbox(
                &spec,
                gate,
                sequence,
                route,
                &snapshot,
                &original_message,
                &text,
                translated,
                phrase_source_id.as_deref(),
                &still,
            );
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule_delayed_caption(
        self: &Arc<Self>,
        delay: std::time::Duration,
        utility_gen: u64,
        epoch: u64,
        spec: Spec,
        snapshot: Arc<Snapshot>,
        text: String,
        translations: Vec<String>,
        voices: Option<Voices>,
    ) {
        let weak = Arc::downgrade(self);
        self.messages().utilities.schedule(delay, utility_gen, move || {
            let Some(core) = weak.upgrade() else { return };
            let still = || !core.shutdown_requested() && core.delivery.current(epoch);
            if !still() {
                return;
            }
            core.emit_utility_overlay(&spec, &snapshot, &text, &translations, voices.as_ref(), &still);
        });
    }

    fn emit_utility_overlay(
        &self,
        spec: &Spec,
        snapshot: &Snapshot,
        text: &str,
        translations: &[String],
        voices: Option<&Voices>,
        still: &dyn Fn() -> bool,
    ) {
        let custom = self.messages().hooks.read().unwrap().overlay.clone();
        let route = spec.caption_route();
        for (log, applies, switch) in [
            (OverlayLog::Small, spec.small_log, keys::OVERLAY_SMALL_LOG),
            (OverlayLog::Large, spec.large_log, keys::OVERLAY_LARGE_LOG),
        ] {
            if !applies || !self.config().read(switch) || !still() {
                continue;
            }
            let event = OverlayMessage {
                log,
                kind: spec.kind,
                direction: spec.overlay_direction,
                message: Some(text.to_owned()),
                source_language: snapshot.source_language.clone(),
                translations: translations.to_vec(),
                languages: language_payload(snapshot.destinations()),
                transliteration_message: Value::Array(Vec::new()),
                transliteration_translations: Value::Array(Vec::new()),
                only_translated: snapshot.overlay_only_translated,
                speakers: voices.map(|v| v.speakers.clone()).unwrap_or_default(),
                session: voices.map(|v| v.session.clone()),
                redraw_until: None,
                target_languages: Vec::new(),
            };
            let Some(event) = event.for_route(self.output_route(route), snapshot.translation_enabled) else {
                continue;
            };
            let check = || still() && self.config().read(switch) && self.output_route(route).on;
            if !check() {
                continue;
            }
            let _ = match &custom {
                Some(hook) => hook(&event),
                None => self.show_overlay_log(log == OverlayLog::Small, &event, &check),
            };
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule_delayed_tts(
        self: &Arc<Self>,
        delay: std::time::Duration,
        utility_gen: u64,
        epoch: u64,
        spec: Spec,
        snapshot: Arc<Snapshot>,
        id: Option<String>,
        stage: SpeechStage,
        text: String,
        outcomes: Vec<super::translation::Translated>,
        voice: (Option<u64>, i64, Option<u64>),
    ) {
        let weak = Arc::downgrade(self);
        self.messages().utilities.schedule(delay, utility_gen, move || {
            let Some(core) = weak.upgrade() else { return };
            let still = || !core.shutdown_requested() && core.delivery.current(epoch);
            if !still() {
                return;
            }
            if spec.word_filter && core.matches_word_filter(&text) {
                return;
            }
            let mut failures = Vec::new();
            core.speak(stage, &spec, &snapshot, id.as_ref(), &text, &outcomes, voice, &still, &mut failures);
        });
    }

    fn send_obs_translation(
        &self,
        spec: &Spec,
        upstream: Upstream,
        outcomes: &[super::translation::Translated],
        voices: Option<&Voices>,
        current: &dyn Fn() -> bool,
    ) -> Result<(), astarot_adapters::websocket::SendError> {
        let config = self.config();
        if !(config.read(keys::OBS_BROWSER_SOURCE) || config.read(keys::OBS_TEXT_FILE)) || !current() {
            return Ok(());
        }
        let speakers = voices.map(|v| v.speakers.as_slice()).unwrap_or(&[]);
        let Some(mut caption) = obs_caption(spec, upstream, outcomes, speakers, |key| config.read(key)) else {
            return Ok(());
        };
        if config.read(keys::OBS_NAMES) {
            let session = voices.map(|v| v.session.as_str()).unwrap_or("");
            caption["speaker_names"] = Value::Object(self.speaker_names.of(session, speakers));
        }
        if config.read(keys::OBS_TEXT_FILE) {
            self.write_obs_text(super::obs_text::format_caption(&caption), current);
        }
        if config.read(keys::OBS_BROWSER_SOURCE) && let Some(adapters) = self.adapters() && current() {
            adapters.obs_send(&caption.to_string())?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule_delayed_pre_translate(
        self: &Arc<Self>,
        delay: std::time::Duration,
        utility_gen: u64,
        epoch: u64,
        spec: Spec,
        upstream: Upstream,
        snapshot: Arc<Snapshot>,
        id: Option<String>,
        source: String,
        text: String,
        voice_generation: Option<u64>,
        voices: Option<Voices>,
    ) {
        let weak = Arc::downgrade(self);
        self.messages().utilities.schedule(delay, utility_gen, move || {
            let Some(core) = weak.upgrade() else { return };
            let still = || !core.shutdown_requested() && core.delivery.current(epoch);
            if !still() {
                return;
            }
            let Ok(outcomes) = core.translate_message(&spec, &snapshot, &text, voices.as_ref()) else {
                return;
            };
            if !still() {
                return;
            }
            if core.send_obs_translation(&spec, upstream, &outcomes, voices.as_ref(), &still).is_err() {
                core.output_failed("websocket", &spec, id.as_ref(), &still, &mut Vec::new());
            }
            let translations: Vec<String> = outcomes.iter().map(|o| o.text.clone()).collect();
            let joined = outcomes
                .iter()
                .filter(|o| o.success && !o.text.trim().is_empty())
                .map(|o| o.text.as_str())
                .collect::<Vec<_>>()
                .join(" / ");
            let graph_source_id = source
                .strip_prefix("phrase_source:")
                .or_else(|| keyboard_node(&source));
            if let Some(gate) = spec.chatbox {
                let route = core.chatbox_route_for(&spec, graph_source_id);
                if core.config().read(gate) && route.on && route.translate && !joined.is_empty() {
                    let seq = core.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1;
                    core.send_utility_chatbox(
                        &spec,
                        gate,
                        seq,
                        route,
                        &snapshot,
                        &text,
                        &joined,
                        true,
                        graph_source_id,
                        &still,
                    );
                }
            }
            let speak_delayed = match spec.kind {
                "chat" | "mic" => true,
                "trimasel_input" | "focused_text_input" => keyboard_node(&source)
                    .is_some_and(|node_id| {
                        core.active_project().is_some_and(|p| {
                            p.graph
                                .node_in_use(plan::runtimes::SPEECH)
                                .is_some_and(|s| p.graph.speech_input_for_node(node_id, &s.id) == "translated")
                        })
                    }),
                _ => false,
            };
            if speak_delayed {
                let voice = (voice_generation, astarot_tts::clock::monotonic_ns(), None);
                let mut failures = Vec::new();
                core.speak_translated(&spec, &snapshot, id.as_ref(), &text, &outcomes, voice, &still, &mut failures);
            }
            if core.active_project().is_some_and(|p| p.graph.caption_only_via_translate(&source)) {
                core.emit_utility_overlay(&spec, &snapshot, &text, &translations, voices.as_ref(), &still);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn speak(
        &self,
        stage: SpeechStage,
        spec: &Spec,
        snapshot: &Snapshot,
        id: Option<&String>,
        message: &str,
        outcomes: &[super::translation::Translated],
        (voice_generation, started_ns, file_run): (Option<u64>, i64, Option<u64>),
        current: &dyn Fn() -> bool,
        failures: &mut Vec<Value>,
    ) {
        let Some(hook) = self.messages().hooks.read().unwrap().speech.clone() else { return };
        if !current() {
            return;
        }
        let event = SpokenMessage {
            stage,
            kind: spec.kind,
            id: id.cloned(),
            message: message.to_string(),
            translations: outcomes.iter().map(|o| o.text.clone()).collect(),
            success: outcomes.iter().map(|o| o.success).collect(),
            provenance: outcomes.iter().map(|o| o.provenance).collect(),
            target_slots: snapshot.target_slots(),
            destinations: snapshot.destinations().clone(),
            translation_enabled: snapshot.translation_enabled,
            voice_generation,
            started_ns,
            file_run,
            source_language: snapshot.source_language.clone(),
        };
        if hook(&event).is_err() {
            self.output_failed("tts", spec, id, current, failures);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn speak_translated(
        &self,
        spec: &Spec,
        snapshot: &Snapshot,
        id: Option<&String>,
        message: &str,
        outcomes: &[super::translation::Translated],
        voice: (Option<u64>, i64, Option<u64>),
        current: &dyn Fn() -> bool,
        failures: &mut Vec<Value>,
    ) {
        self.speak(SpeechStage::Translated, spec, snapshot, id, message, outcomes, voice, current, failures);
    }

    /// `chatMessage`.
    pub(crate) fn send_message_box(self: &Arc<Self>, request: crate::protocol::input::actions::SendMessageBoxRequest) -> Reply {
        use crate::protocol::input::actions::SendMessageBoxRequest;
        // Resolve the menu number only against the workflow that received it.
        // A request waiting behind Stop all or Apply must not enter the next workflow.
        let mut guard: Option<Guard> = None;
        let (id, text, stamped, saved_phrase_slot) = match request {
            SendMessageBoxRequest::AvatarPhrase { slot, epoch, id, voice_generation } => {
                let Some(epoch) = epoch else { return ok(Value::Null) };
                let Some(text) = slot.and_then(|slot| self.avatar_phrase(slot, epoch)) else { return ok(Value::Null) };
                let core = Arc::clone(self);
                guard = Some(Arc::new(move || core.delivery_epoch() == epoch));
                (id, text, voice_generation, None)
            }
            SendMessageBoxRequest::Text { id, message, voice_generation, saved_phrase } => {
                (id, message, voice_generation, saved_phrase)
            }
            SendMessageBoxRequest::Invalid => return Reply::status(500, "Internal error"),
        };
        if self.shutdown_requested() {
            return ok(Value::Null);
        }
        let id_text = id.as_str().map(str::to_string).unwrap_or_else(|| id.to_string());
        // The user sends text themselves: proxy conversation yields at once (#1563).
        if !text.trim().is_empty() {
            self.proxy_user_typed();
        }
        if text.is_empty() {
            return ok(json!({ "id": id, "original": { "message": "", "transliteration": [] }, "translations": [] }));
        }
        // A saved phrase with audio (#1746): the audio plays in place of reading its words aloud.
        // The words go everywhere else as typed text does.
        let saved_phrase = saved_phrase_slot
            .filter(|slot| self.saved_phrase_has_audio(slot))
            .and_then(|slot| self.voice().map(|voice| (voice, slot)));
        if let Some((voice, slot)) = saved_phrase {
            voice.expect_saved_phrase(&id_text, slot);
        }
        let processed = self.process_message_stamped(
            &CHAT,
            &text,
            None,
            Some(id_text.clone()),
            Upstream::Unknown,
            guard,
            stamped,
            None,
            None,
            None,
            None,
            None,
        );
        if let Some((voice, _)) = saved_phrase {
            voice.forget_saved_phrase(&id_text);
        }
        match processed {
            Some(mut result) => {
                // The id goes back as the UI sent it.
                result["id"] = id.clone();
                if result.get("desktop_caption") != Some(&json!(false)) {
                    result["desktop_caption"] = json!(self.captions_take(CHAT.source()));
                }
                ok(result)
            }
            None => ok(Value::Null),
        }
    }

    // ------------------------------------------------------------ the conversation log

    /// Resolves the destination while holding the writer lock, including when starting up.
    fn resolve_log_directory(&self, log: &mut ConversationLog) -> PathBuf {
        let config = self.config();
        if let Some(path) = config.read_json(keys::CONVERSATION_LOG_DIRECTORY).as_str() {
            let path = PathBuf::from(path);
            match check_log_directory(&path) {
                Ok(()) => return path,
                Err(code) => self.reset_log_directory(log, code),
            }
        }
        PathBuf::from(config.read(keys::PATH_LOGS))
    }

    fn reset_log_directory(&self, log: &mut ConversationLog, code: UiErrorCode) {
        let _ = self.config().write_json(keys::CONVERSATION_LOG_DIRECTORY, Value::Null);
        log.destination_error = Some(code);
        let default = self.config().read(keys::PATH_LOGS);
        if log.file.as_ref().is_some_and(|(file, _)| file.parent() != Some(Path::new(&default))) {
            log.start(Path::new(&default));
        }
        self.step(code.as_str());
    }

    pub(super) fn conversation_log_directory(&self) -> PathBuf {
        self.resolve_log_directory(&mut self.messages().log.lock().unwrap())
    }

    fn get_log_directory(&self) -> Reply {
        let mut log = self.messages().log.lock().unwrap();
        let path = self.resolve_log_directory(&mut log);
        ok(json!({ "path": path, "error_code": log.destination_error.map(UiErrorCode::as_str) }))
    }

    pub(crate) fn set_log_directory(&self, input: Option<crate::protocol::input::settings_scalars::LogDirectoryInput>) -> Reply {
        use crate::protocol::input::settings_scalars::LogDirectoryInput;
        let mut log = self.messages().log.lock().unwrap();
        let selected = match input {
            Some(LogDirectoryInput::Default) => Ok(None),
            Some(LogDirectoryInput::Custom(path)) => check_log_directory(Path::new(&path)).map(|()| Some(path)),
            None => Err(UiErrorCode::LogDirectoryInvalid),
        };
        let path = match selected {
            Ok(path) => {
                let _ = self.config().write_json(keys::CONVERSATION_LOG_DIRECTORY, json!(path));
                log.destination_error = None;
                path.map_or_else(|| PathBuf::from(self.config().read(keys::PATH_LOGS)), PathBuf::from)
            }
            Err(code) => {
                self.reset_log_directory(&mut log, code);
                return Reply::status(400, json!({ "path": self.config().read_json(keys::PATH_LOGS), "error_code": code.as_str() }));
            }
        };
        if log.file.as_ref().is_some_and(|(file, _)| file.parent() != Some(&path)) {
            log.start(&path);
        }
        ok(json!({ "path": path, "error_code": log.destination_error.map(UiErrorCode::as_str) }))
    }

    fn write_conversation_log(&self, line: &str) -> std::io::Result<bool> {
        #[cfg(test)]
        self.received_by("conversation_log");
        let mut log = self.messages().log.lock().unwrap();
        let custom = !self.config().read_json(keys::CONVERSATION_LOG_DIRECTORY).is_null();
        if custom && log.file.as_ref().and_then(|(file, _)| file.parent()).is_some_and(|parent| !parent.is_dir()) {
            self.reset_log_directory(&mut log, UiErrorCode::LogDirectoryMissing);
        }
        if self.config().read_json(keys::CONVERSATION_LOG_DIRECTORY).is_null() && log.file.as_ref().is_some_and(|(_, file)| file.is_none()) {
            std::fs::create_dir_all(self.config().read(keys::PATH_LOGS))?;
        }
        let result = log.write(line);
        if result.is_err() && !self.config().read_json(keys::CONVERSATION_LOG_DIRECTORY).is_null() {
            // A failed write might have appended part of the line. Resume at the default on
            // the next message so the line cannot be duplicated.
            self.reset_log_directory(&mut log, UiErrorCode::LogDirectoryUnwritable);
        }
        result
    }

    /// Opens a new conversation log when the feature is on.
    pub(crate) fn start_conversation_log(&self) {
        let mut log = self.messages().log.lock().unwrap();
        if self.config().read(keys::LOGGER_FEATURE) {
            let directory = self.resolve_log_directory(&mut log);
            log.start(&directory);
        }
    }

    pub(crate) fn stop_conversation_log(&self) {
        self.messages().log.lock().unwrap().stop();
    }

    pub(crate) fn set_logger(&self, on: bool) -> Reply {
        let config = self.config();
        let mut log = self.messages().log.lock().unwrap();
        if config.read(keys::LOGGER_FEATURE) != on {
            if on {
                let path = self.resolve_log_directory(&mut log);
                log.start(&path);
            } else {
                log.stop();
            }
            let _ = config.write(keys::LOGGER_FEATURE, on);
        }
        ok(config.read_json(keys::LOGGER_FEATURE))
    }

    pub(crate) fn trigger_screen_region_capture_once(self: &Arc<Self>, node_id: Option<&str>) -> Reply {
        let Some(node_id) = node_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return Reply::status(400, json!({ "error": "screen_region_node_required" }));
        };
        let Some(project) = self.active_project() else {
            return Reply::conflict("screen_region_no_project");
        };
        let Some(node) = project
            .graph
            .nodes
            .iter()
            .find(|n| n.id == node_id && n.kind == plan::free_graph::SCREEN_REGION_KIND)
        else {
            return Reply::status(400, json!({ "error": "screen_region_node_missing" }));
        };
        if !node.consent_confirmed() {
            return Reply::conflict("screen_region_consent_required");
        }
        if !project.graph.node_is_enabled_in_graph(node_id) {
            return Reply::conflict("screen_region_disabled");
        }
        let region = node.screen_region_permille();
        let source = node.screen_region_source().to_owned();
        let captured = self.capture_screen_region_frame(&source, region);
        let (delivered_image, width, height) = match captured {
            Ok(frame) => {
                let (w, h) = (frame.width, frame.height);
                let sent = self.deliver_screen_region_image(node_id, frame);
                (sent, Some(w), Some(h))
            }
            Err(code) => {
                let text_hook = self.messages().screen_region_hook.read().unwrap().clone();
                if let Some(text) = text_hook.and_then(|cb| cb(region))
                    && self.deliver_screen_region_text(node_id, &text)
                {
                    return Reply::ok(json!({
                        "captured": true,
                        "source": source,
                        "deliveredImage": false,
                        "deliveredText": true,
                    }));
                }
                return Reply::conflict(code);
            }
        };
        let text_hook = self.messages().screen_region_hook.read().unwrap().clone();
        let delivered_text = text_hook
            .and_then(|cb| cb(region))
            .is_some_and(|text| self.deliver_screen_region_text(node_id, &text));
        Reply::ok(json!({
            "captured": true,
            "source": source,
            "width": width,
            "height": height,
            "deliveredImage": delivered_image,
            "deliveredText": delivered_text,
        }))
    }
}

fn check_log_directory(path: &Path) -> Result<(), UiErrorCode> {
    const UNWRITABLE: UiErrorCode = UiErrorCode::LogDirectoryUnwritable;
    if !path.is_absolute() {
        return Err(UiErrorCode::LogDirectoryNotAbsolute);
    }
    match path.metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(UiErrorCode::LogDirectoryNotDirectory),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(UiErrorCode::LogDirectoryMissing),
        Err(_) => return Err(UNWRITABLE),
    }

    static PROBE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..16 {
        let id = PROBE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let probe = path.join(format!(".astarot-log-check-{}-{id}", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(file) => {
                drop(file);
                return std::fs::remove_file(probe).map_err(|_| UNWRITABLE);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(UNWRITABLE),
        }
    }
    Err(UNWRITABLE)
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.command("/run/send_message_box", WAIT, |core, request| core.send_message_box(request));
    b.with("/get/data/path_logs", super::routes::OPEN, |core, _| core.get_log_directory());
    b.command("/set/data/path_logs", super::routes::OPEN, |core, dir| core.set_log_directory(dir));
    b.get("/get/data/logger_feature", super::routes::OPEN, keys::LOGGER_FEATURE);
    b.with("/set/enable/logger_feature", super::routes::OPEN, |core, _| core.set_logger(true));
    b.with("/set/disable/logger_feature", super::routes::OPEN, |core, _| core.set_logger(false));
    b.with("/get/data/screen_region_permission", super::routes::OPEN, |core, _| {
        let platform = match core.config().environment().platform {
            crate::config::Platform::Windows => "windows",
            crate::config::Platform::Linux => "linux",
        };
        #[cfg(target_os = "linux")]
        let wayland_portal = astarot_platform::hotkey_x11::this_hotkey_session()
            == astarot_platform::hotkey_x11::HotkeySession::WaylandPortal;
        #[cfg(not(target_os = "linux"))]
        let wayland_portal = false;
        Reply::ok(json!({
            "platform": platform,
            "waylandPortal": wayland_portal,
            "sources": ["window", "monitor", "vr"],
        }))
    });
    b.with("/run/screen_region_capture_once", super::routes::OPEN, |core, data| {
        core.trigger_screen_region_capture_once(data.get("nodeId").and_then(Value::as_str))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(first: bool) -> MessageFormat {
        <MessageFormat as crate::config::SettingValue>::from_stored(&json!({
            "message": { "prefix": "", "suffix": "" },
            "separator": "\n",
            "translation": { "prefix": "(", "separator": " / ", "suffix": ")" },
            "translation_first": first,
        }))
    }

    #[test]
    fn manual_chat_tracks_overlapping_lines_until_the_last_one_returns() {
        let count = AtomicU64::new(0);
        let first = ManualChat::enter(&count);
        let second = ManualChat::enter(&count);
        drop(first);
        assert_eq!(count.load(Ordering::Relaxed), 1);
        drop(second);
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn messages_are_formatted_as_python_formats_them() {
        let translations = vec!["Hello".to_string(), "Hallo".to_string()];
        assert_eq!(format_message(&parts(false), &translations, "こんにちは"), "こんにちは\n(Hello / Hallo)");
        assert_eq!(format_message(&parts(true), &translations, "こんにちは"), "(Hello / Hallo)\nこんにちは");
        assert_eq!(format_message(&parts(false), &translations, ""), "(Hello / Hallo)");
        assert_eq!(format_message(&parts(false), &[], "こんにちは"), "こんにちは");
    }

    #[test]
    fn the_word_filter_matches_whole_words_and_any_japanese() {
        let words = json!(["bad", "ばか"]);
        assert!(word_filtered(&words, "That is BAD."));
        assert!(!word_filtered(&words, "a badge"));
        assert!(word_filtered(&words, "おまえはばかだ"));
        assert!(!word_filtered(&json!([]), "anything"));
        assert!(word_filtered(&json!(["a b"]), "x a b y"));
    }

    #[test]
    fn the_specs_differ_where_python_said() {
        assert_eq!((CHAT.word_filter, CHAT.clipboard, CHAT.websocket_type), (false, false, "CHAT"));
        assert_eq!((OCR.chatbox, OCR.small_log, OCR.payload_source), (None, false, Some("ocr")));
        // Realtime captions have their own rows on the large log; the game audio's finals go to
        // the small log as its messages do (#447).
        let logs = [SPEAKER, REALTIME_SPEAKER, MIC, REALTIME_MIC, CHAT, OCR].map(|spec| (spec.small_log, spec.large_log));
        assert_eq!(logs, [(true, true), (true, false), (false, true), (false, false), (false, true), (false, true)]);
        assert_eq!((REALTIME_SPEAKER.chatbox, REALTIME_MIC.chatbox), (None, Some(keys::SEND_MESSAGE_TO_VRC)));
        let readings = [SPEAKER, MIC, REALTIME_MIC].map(|spec| spec.readings_by_own_language);
        assert_eq!(readings, [false, true, false]);
    }

    #[test]
    fn a_queued_small_log_rechecks_listening_and_the_caption_route() {
        use std::sync::{atomic::{AtomicBool, Ordering}, mpsc};
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::OVERLAY_SMALL_LOG, true).unwrap();
        let (shown, pictures) = mpsc::channel();
        core.set_message_hooks(Some(Arc::new(move |_| {
            shown.send(()).unwrap();
            Ok(())
        })), None);
        for (listening, route, flip) in [(false, true, false), (true, false, false), (true, true, false), (true, true, true)] {
            core.config().set("ROUTE_SWITCHES", json!({"speaker_caption":{"on":true}})).unwrap();
            let (release, wait) = mpsc::channel();
            core.draw_after_captions(Box::new(move || wait.recv_timeout(Duration::from_secs(10)).unwrap()));
            let active = Arc::new(AtomicBool::new(true));
            let allowed = active.clone();
            // Change translation after the worker has selected the text, during
            // its check immediately before showing the picture.
            let toggle = Arc::new(AtomicBool::new(false));
            let pending = toggle.clone();
            let config = core.config().clone();
            let guard: Guard = Arc::new(move || {
                if pending.swap(false, Ordering::SeqCst) {
                    config.set("ROUTE_SWITCHES", json!({"speaker_caption":{"translate":false}})).unwrap();
                }
                allowed.load(Ordering::SeqCst)
            });
            let before = core.overlay_captions_queued();
            core.process_message(&REALTIME_SPEAKER, "hello", None, None, None, Some(guard)).unwrap();
            assert!(core.overlay_captions_queued() > before);
            active.store(listening, Ordering::SeqCst);
            core.config().set("ROUTE_SWITCHES", json!({"speaker_caption":{"on":route,"translate":true}})).unwrap();
            let (done, finished) = mpsc::channel();
            core.draw_after_captions(Box::new(move || done.send(()).unwrap()));
            toggle.store(flip, Ordering::SeqCst);
            release.send(()).unwrap();
            finished.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(pictures.try_recv().is_ok(), listening && route);
        }
    }

    #[test]
    fn turning_off_vrchat_after_admission_keeps_the_same_reason_as_turning_it_off_before() {
        #[derive(Default)]
        struct Traces(Mutex<Vec<Value>>);
        impl crate::dispatch::Output for Traces {
            fn answer(&self, _: u16, endpoint: Option<&str>, result: &Value) {
                if endpoint == Some("/run/io_trace") {
                    self.0.lock().unwrap().push(result.clone());
                }
            }
            fn received(&self, _: &str, _: &Value) {}
            fn note(&self, _: &str) {}
        }
        let dir = tempfile::tempdir().unwrap();
        let traces = Arc::new(Traces::default());
        let core = super::super::test_support::core_telling(
            dir.path(), super::super::Services::default(), crate::config::secrets::MemoryStore::new(), traces.clone(),
        );
        let _ = super::super::routes(&core);
        core.config().write(keys::SEND_MESSAGE_TO_VRC, true).unwrap();
        let admitted = core.admit_message(&REALTIME_MIC, None, true);
        let switched = std::cell::Cell::new(false);
        let result = core.process_message_stamped(
            &REALTIME_MIC, "hello", None, Some("id".into()), Upstream::Final { received_ns: 0 }, Some(Arc::new(|| true)), None,
            Some(admitted), None,
            Some(&Voices { session: "session".into(), speakers: vec![], voiced_ms: None, hint: String::new() }),
            Some(RealtimeOutput {
                valid: Arc::new(|| true),
                send: &|send| {
                    switched.set(true);
                    core.config().write(keys::SEND_MESSAGE_TO_VRC, false).unwrap();
                    send()
                },
            }),
            None,
        ).unwrap();
        assert!(switched.get());
        assert_eq!(result["delivery_reason"], "vrchat_off");
        assert!(result["delivery_outcome"].is_null());
        let traces = traces.0.lock().unwrap();
        assert_eq!(traces.last().expect("its trace")["outputs"]["chatbox"]["state"], "off", "no newer message went out instead");
    }

    #[test]
    fn only_a_message_that_went_out_moves_the_chatbox_order_on() {
        // [`test_message_delivery_revocation.py`] (`osc_lifecycle_wait_rechecks_publication`).
        //
        // [`test_message_delivery_revocation.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_message_delivery_revocation.py
        let mut order = ChatboxOrder::default();
        let sent: std::cell::RefCell<Vec<u64>> = Default::default();
        let mut send = |sequence: u64, goes_out: bool| {
            order.send(sequence, || {
                if goes_out {
                    sent.borrow_mut().push(sequence);
                }
                Ok(goes_out)
            })
        };
        // Message 3 is skipped at the last moment: message 2, admitted earlier, still goes out.
        assert_eq!(send(3, false).unwrap(), Chatbox::Withheld);
        assert_eq!(send(2, true).unwrap(), Chatbox::Sent);
        // Message 4 went out: message 3 is late and is not sent after it, and the order says
        // which message went out first (RR-10, #1999).
        assert_eq!(send(4, true).unwrap(), Chatbox::Sent);
        assert_eq!(send(3, true).unwrap(), Chatbox::Superseded { newer: 4 });
        // A failed send does not move the order on either.
        assert!(order.send(6, || Err(std::io::Error::other("closed"))).is_err());
        let mut send = |sequence: u64| order.send(sequence, || Ok(true));
        assert_eq!(send(5).unwrap(), Chatbox::Sent);
        assert_eq!(*sent.borrow(), [2, 4]);
    }

    #[test]
    fn each_start_of_the_conversation_log_writes_its_own_file_and_a_stop_writes_nowhere() {
        // [`test_conversation_logger.py`].
        //
        // [`test_conversation_logger.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_conversation_logger.py
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let mut log = ConversationLog::default();
        assert!(!log.write("[CHAT] before").unwrap(), "off: nothing is written");
        log.start(first.path());
        assert!(log.write("[CHAT] one").unwrap());
        // A new start replaces the open file without a stop.
        log.start(second.path());
        assert!(log.write("[CHAT] two").unwrap());
        log.stop();
        assert!(!log.write("[CHAT] after").unwrap());

        let read = |dir: &tempfile::TempDir| -> String {
            std::fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
                .collect()
        };
        let (first, second) = (read(&first), read(&second));
        assert!(first.ends_with(" - log - INFO - [CHAT] one\n") && first.lines().count() == 1, "{first}");
        assert!(second.ends_with(" - log - INFO - [CHAT] two\n") && second.lines().count() == 1, "{second}");
    }

    #[test]
    fn multi_input_caption_and_shared_receive_translate_keep_speaker_sessions_and_names_distinct() {
        let dir = tempfile::tempdir().unwrap();
        let overlay_events: Arc<Mutex<Vec<OverlayMessage>>> = Arc::new(Mutex::new(Vec::new()));
        let overlay_capture = overlay_events.clone();

        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        core.messages().hooks.write().unwrap().overlay = Some(Arc::new(move |msg: &OverlayMessage| {
            overlay_capture.lock().unwrap().push(msg.clone());
            Ok(())
        }));
        let routes = super::super::routes(&core);
        let set_speaker_names = routes.get("/set/data/speaker_names").unwrap();
        core.config().write(keys::OVERLAY_SMALL_LOG, true).unwrap();
        core.config().write(keys::OVERLAY_LARGE_LOG, true).unwrap();
        core.config().write(keys::ENABLE_TRANSLATION, false).unwrap();

        // Activate the refreshed 2-translate workflow (`tx.receive` shared by speaker + OCR,
        // `out.caption` receiving both `asr.speaker` and `in.ocr`).
        let plan = core.save_project(core.default_project().duplicate("SharedReceive".into())).unwrap();
        assert!(plan.graph.nodes.iter().any(|n| n.id == "tx.receive"));
        assert!(core.select_project(plan, core.delivery_epoch()));
        core.config().write(keys::ENABLE_TRANSCRIPTION_RECEIVE, true).unwrap();
        core.config().write(keys::ENABLE_OCR_CAPTURE, true).unwrap();

        // Name label "A" independently in two distinct speaker diarization sessions.
        let r1 = (set_speaker_names.handler)(&json!({ "namespace": "sess-1", "names": { "A": "Alice" } }));
        let r2 = (set_speaker_names.handler)(&json!({ "namespace": "sess-2", "names": { "A": "Bob" } }));
        assert_eq!((r1.status, r2.status), (200, 200));

        let run_msg = |spec: &Spec, text: &str, voices: Option<&Voices>| {
            let admitted = core.admit_message(spec, None, true);
            let _ = core.process_message_stamped(
                spec,
                text,
                None,
                None,
                Upstream::Final { received_ns: 0 },
                Some(Arc::new(|| true)),
                None,
                Some(admitted),
                None,
                voices,
                None,
                None,
            );
        };

        let s1 = Voices { session: "sess-1".into(), speakers: vec!["A".into()], voiced_ms: None, hint: String::new() };
        let s2 = Voices { session: "sess-2".into(), speakers: vec!["A".into()], voiced_ms: None, hint: String::new() };

        run_msg(&SPEAKER, "hello from first session", Some(&s1));
        run_msg(&OCR, "chatbox line without speaker labels", None);
        run_msg(&SPEAKER, "hello from second session", Some(&s2));

        // Wait for async overlay worker to drain all large-log caption deliveries (3 total).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while overlay_events.lock().unwrap().iter().filter(|m| m.log == OverlayLog::Large).count() < 3
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let overlays = overlay_events.lock().unwrap();
        let large: Vec<&OverlayMessage> = overlays.iter().filter(|m| m.log == OverlayLog::Large).collect();
        assert_eq!(large.len(), 3, "expected 3 large-log caption deliveries across merged sources");
        assert_eq!((large[0].kind, large[0].session.as_deref(), large[0].speakers.as_slice()), ("speaker", Some("sess-1"), &["A".to_string()][..]));
        assert_eq!((large[1].kind, large[1].session.as_deref(), large[1].speakers.as_slice()), ("ocr", None, &[][..]));
        assert_eq!((large[2].kind, large[2].session.as_deref(), large[2].speakers.as_slice()), ("speaker", Some("sess-2"), &["A".to_string()][..]));

        // Per-session speaker names remain isolated: label "A" resolves independently per namespace,
        // and OCR (no namespace/labels) resolves to empty.
        assert_eq!(Value::Object(core.speaker_names.of("sess-1", &["A".into()])), json!({ "A": "Alice" }));
        assert_eq!(Value::Object(core.speaker_names.of("sess-2", &["A".into()])), json!({ "A": "Bob" }));
        assert_eq!(Value::Object(core.speaker_names.of("", &[])), json!({}));
    }
}

#[cfg(test)]
mod obs_tests {
    use super::super::translation::Translated;
    use super::*;

    #[test]
    fn obs_only_projects_final_translated_slots_from_allowed_inputs() {
        let line = |text: &str, success, provenance| Translated {
            text: text.into(),
            success,
            provenance,
        };
        let slots = [
            line("private", false, "failed"),
            line("original", true, "unsupported"),
            line(" ", true, "translated"),
            line("OK", true, "translated"),
        ];
        let final_line = Upstream::Final { received_ns: 0 };
        let project = |spec, key| obs_caption(spec, final_line, &slots, &[], |k| k.name() == key);
        assert_eq!(
            project(&MIC, "").unwrap(),
            json!({"type":"SENT","translation":["OK"],"speakers":[]})
        );
        assert!(project(&REALTIME_MIC, "").is_some());
        assert!(obs_caption(&REALTIME_MIC, Upstream::Unknown, &slots, &[], |_| true).is_none());
        for (spec, key) in [
            (&SPEAKER, "OBS_SPEAKER"),
            (&REALTIME_SPEAKER, "OBS_SPEAKER"),
            (&CHAT, "OBS_CHAT"),
            (&OCR, "OBS_OCR"),
        ] {
            assert!(project(spec, "").is_none());
            assert!(project(spec, key).is_some());
        }
        assert!(project(&OCR, "OBS_SPEAKER").is_none());
        assert!(project(&SPEAKER, "OBS_OCR").is_none());
        for spec in [&PLUGIN_INPUT, &TRIMASEL_INPUT] {
            assert!(obs_caption(spec, final_line, &slots, &[], |_| true).is_none());
        }
        for len in 0..=3 {
            assert!(obs_caption(&MIC, final_line, &slots[..len], &[], |_| true).is_none());
        }
    }
}
