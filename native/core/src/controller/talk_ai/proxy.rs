//! Proxy conversation in the core (#980, #1093, #1563): the talk AI listens to the people around
//! the user on the listening device and answers them on the user's behalf, through the user's
//! own speech into the virtual microphone. The design and the ten decisions are in
//! `docs/design/talk-ai-proxy-conversation-2026-11-30.md` (PR #1560, all option (a)).
//!
//! It is the experimental feature `talk_ai_proxy` (★8 (a)), off by default; while it is off the
//! proxy's endpoints are refused and an open session ends. Every start needs the user's consent to
//! the destination and to the answers going into the virtual microphone, and the first one the
//! acknowledgment of the first-run notice (`TALK_AI_PROXY_NOTICE_ACK`). One talk AI session is
//! open at a time: a proxy session and a conversation with the talk AI exclude each other, and the
//! proxy shares no screen.
//!
//! What it decides is [`astarot_talk_ai::proxy::Machine`], pure. This module feeds it and carries
//! out what it returns, on a thread of the session's own:
//!
//! - **Heard.** Every final the listening recognition delivers (`speaker` messages, with the
//!   realtime session's speaker labels) goes to it ([`Core::proxy_heard`]). A realtime final
//!   comes with how long its sound lasted as loud as the listening threshold (`SPEAKER_THRESHOLD`,
//!   #1516), so that the proxy does not take noise the recognition wrote words for (#1561); the
//!   listening captions themselves are not judged by it. The classic recorder already drops a
//!   phrase shorter than 0.3 s, and its messages come without a length. A realtime final is
//!   screened against the vocabulary hint its session gave the model (#1508); the recorder's
//!   engines, and a model that takes no vocabulary, are given none, so their finals are screened
//!   without one.
//! - **The user stepping in (★5 (a)).** A final or a partial of the microphone's recognition, any
//!   typed text the user sends (`/run/send_message_box`: the input box, Quick Chat and the saved
//!   phrases) and "Stop the answer" yield at once. So does a rise in the microphone's level, which
//!   the session hears through the capture of the voice conversion while one runs (#1563, the
//!   design's 4.5), and otherwise, while nothing recognises the microphone, through a capture of
//!   its own. It never claims the microphone from anything, and sends nothing of it anywhere.
//! - **Answers.** An answer is spoken through the speech the user set up (`SpeechBus`), as typed
//!   chat is, so that it goes into the virtual microphone in the user's voice, and through voice
//!   conversion when that runs (ADR-007). "Stop speech" (CT-21) cuts it and keeps the session.
//!   With the chatbox option on, it also goes to VRChat's chatbox after `[AI Proxy]` (★1 (a)).
//! - **Mute (CT-23).** The session follows the voice's mute: nothing is decided or spoken, and
//!   nothing waits to burst out on unmute.
//! - **Checks each second.** The listening device against the voices' output (#1561): the session
//!   fails on a loop. The devices are the realtime session's and, while the recorder is on, the
//!   recorder's, an output's loopback on Windows. Listening that stopped for good fails it too.
//! - **The avatar (★1 (a), #1566).** While a session is open and past connecting
//!   ([`Core::talk_proxy_active`]), the avatar link (`controller::avatar`) sets the synced
//!   avatar parameter `ASTAROT/Proxy` to true, so that an avatar made to show it tells the people
//!   around that an AI answers. Its switch and name are the link's (`AVATAR_PARAMETERS`); the link
//!   sends it again after an avatar change and resets it when the session ends. A proxy session
//!   works the same without it.
//! - **Records (★7 (a)).** The transcript stays in memory, readable after the session ended until
//!   the user clears it or the app closes. It is never written to disk or to `process.log`, and
//!   never goes to the tray companion.

use super::super::messages::Voices;
use super::proxy_engine::ChatEngine;
use super::{Core, invalid, ok};
use crate::errors::UiErrorCode;
use crate::config::keys;
use crate::protocol::Reply;
use astarot_talk_ai::proxy::{
    Cancel, Effect, Entry, Heard, Input, Machine, Outcome, Role, Settings, State, Transcript,
};
use astarot_transcription::capture::Source;
use astarot_transcription::pcm;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The version of the first-run notice a start needs acknowledged (`TALK_AI_PROXY_NOTICE_ACK`).
pub(crate) const NOTICE_VERSION: i64 = 1;
/// The OpenAI base the cloud engine posts to.
pub(crate) const OPENAI_BASE: &str = "https://api.openai.com/v1";
/// The talk AI's OpenAI key, which the cloud engine uses too (ADR-013).
const OPENAI_SECRET: &str = "TALK_AI/openai";

/// How often the session looks at time, the mute, the speech and the devices.
const TICK: Duration = Duration::from_millis(100);
/// How often it checks the devices and the listening.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// How long listening may be off before the session fails: a restart of the recognition passes.
const LISTENING_GRACE: Duration = Duration::from_secs(5);
/// How long an answer may wait for speech to take it before it counts as not spoken.
const SPEECH_WAIT: Duration = Duration::from_secs(30);
/// The microphone's level must stay over the threshold this long for the user to be speaking.
const MIC_SPEECH_MS: u64 = 200;
/// The least time between two step-ins the session's own microphone watch reports.
const MIC_REPEAT_MS: u64 = 500;

static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// Where the proxy's engine is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    /// OpenAI's Chat Completions, with the talk AI's key.
    OpenAi,
    /// An OpenAI-compatible server on the user's PC or LAN (`TALK_AI_PROXY_LOCAL_URL`).
    Local,
}

impl Backend {
    fn of(core: &Core) -> Backend {
        if core.config().read(keys::TALK_AI_PROXY_BACKEND) == "local" { Backend::Local } else { Backend::OpenAi }
    }

    fn id(self) -> &'static str {
        match self {
            Backend::OpenAi => "openai",
            Backend::Local => "local",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Backend::OpenAi => "OpenAI",
            Backend::Local => "Local server",
        }
    }

    fn destination(self, core: &Core) -> String {
        match self {
            Backend::OpenAi => core.services().talk_ai.proxy_url.to_owned(),
            Backend::Local => core.config().read(keys::TALK_AI_PROXY_LOCAL_URL),
        }
    }
}

// ------------------------------------------------------------------------------ settings

/// The machine's settings from the saved ones, as the session starts.
fn settings(core: &Core) -> Settings {
    let config = core.config();
    let options = config.read(keys::TALK_AI_PROXY_OPTIONS);
    Settings {
        names: config.read(keys::TALK_AI_PROXY_NAMES),
        quiet_greeting: options.quiet_greeting,
        resume_after_ms: options.resume_after_ms(),
        per_minute: options.per_minute as u32,
        per_ten_minutes: options.per_ten_minutes as u32,
        unattended_ms: options.unattended_ms(),
        blocked_words: config.read(keys::MIC_WORD_FILTER),
    }
}

// ------------------------------------------------------------------------------ the session

/// The proxy session of the core: the open one, or the last one, whose transcript the user can
/// still read.
#[derive(Default)]
pub(crate) struct ProxySlot(Mutex<Option<Arc<Runtime>>>);

impl ProxySlot {
    fn get(&self) -> Option<Arc<Runtime>> {
        self.0.lock().unwrap().clone()
    }

    fn open(&self) -> Option<Arc<Runtime>> {
        self.get().filter(|runtime| runtime.open())
    }
}

/// One proxy session as the core sees it.
pub(crate) struct Runtime {
    id: u64,
    backend: Backend,
    sender: mpsc::Sender<Input>,
    shared: Mutex<Shared>,
}

struct Shared {
    state: State,
    error: Option<&'static str>,
    transcript: Transcript,
    clearing: bool,
}

impl Runtime {
    fn open(&self) -> bool {
        self.shared.lock().unwrap().state.open()
    }

    /// Open and past connecting: it listens, thinks, answers or waits for the user (the states
    /// `proxy_state` names).
    fn active(&self) -> bool {
        let state = self.shared.lock().unwrap().state;
        state.open() && state != State::Connecting
    }

    fn send(&self, input: Input) {
        let _ = self.sender.send(input);
    }

    pub(super) fn status(&self) -> Value {
        let shared = self.shared.lock().unwrap();
        let open = shared.state.open();
        let phase = match shared.state {
            State::Connecting => "connecting",
            State::Idle => "idle",
            State::Failed => "failed",
            _ => "ready",
        };
        let proxy_state = (open && shared.state != State::Connecting).then(|| shared.state.code());
        json!({
            "session_id": self.id,
            "mode": "proxy",
            "provider_id": self.backend.id(),
            "provider_name": self.backend.name(),
            "phase": phase,
            "proxy_state": proxy_state,
            "error": shared.error,
            "sending_audio": false,
            "sending_screen": false,
            "screen_source": null,
            // The answers go into the virtual microphone, where others hear them.
            "share_output": open,
            "manual_turns": false,
        })
    }

    fn transcript(&self) -> Value {
        let shared = self.shared.lock().unwrap();
        let entries: Vec<Value> = shared.transcript.entries().map(|entry| self.entry(entry)).collect();
        json!({ "session_id": self.id, "silent": shared.transcript.silent(), "entries": entries })
    }

    fn entry(&self, entry: &Entry) -> Value {
        json!({
            "id": entry.id,
            "at_ms": entry.at,
            "role": match entry.role { Role::Heard => "heard", Role::Proxy => "proxy" },
            "speaker": entry.speaker,
            "text": entry.text,
            "outcome": entry.outcome.map(Outcome::code),
        })
    }
}

impl Core {
    fn proxy_enabled(&self) -> bool {
        self.config().read(keys::EXPERIMENTAL_FEATURES).talk_ai_proxy_enabled()
    }

    /// Whether a proxy session is open, connecting or answering: a conversation with the talk AI
    /// cannot start meanwhile, and its answers are spoken in Japanese or English whatever
    /// languages text to speech reads in (`speak_proxy_answer`).
    pub(crate) fn talk_proxy_open(&self) -> bool {
        self.talk_proxy.open().is_some()
    }

    /// Whether a proxy session answers for the user now (open and past connecting): the avatar
    /// link shows it on the avatar then (#1566).
    pub(crate) fn talk_proxy_active(&self) -> bool {
        self.talk_proxy.open().is_some_and(|runtime| runtime.active())
    }

    /// Opens a proxy session with nothing behind it, as it connects, or lets it go: for tests of
    /// what reads whether one is open.
    #[cfg(test)]
    pub(crate) fn set_talk_proxy_open_for_test(&self, open: bool) {
        let runtime = open.then(|| {
            let (sender, _) = mpsc::channel();
            Arc::new(Runtime {
                id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
                backend: Backend::Local,
                sender,
                shared: Mutex::new(Shared { state: State::Connecting, error: None, transcript: Transcript::default(), clearing: false }),
            })
        });
        *self.talk_proxy.0.lock().unwrap() = runtime;
    }

    /// The status of the last proxy session, if any.
    pub(super) fn talk_proxy_status(&self) -> Option<Value> {
        self.talk_proxy.get().map(|runtime| runtime.status())
    }

    /// Ends the open proxy session, if any.
    pub(crate) fn stop_talk_proxy(&self) {
        if let Some(runtime) = self.talk_proxy.open() {
            runtime.send(Input::End);
        }
    }

    /// The experimental feature was turned off: the open session ends.
    pub(crate) fn stop_talk_proxy_unless_enabled(&self) {
        if !self.proxy_enabled() {
            self.stop_talk_proxy();
        }
    }

    /// A final heard on the listening device. A realtime final comes with its `voices`: who spoke,
    /// how long its sound lasted, when the recognition tells them, and the vocabulary hint its
    /// session gave the model, which the final is screened against. The recorder's engines are
    /// given no vocabulary, so its finals come with none.
    pub(crate) fn proxy_heard(&self, text: &str, voices: Option<&Voices>) {
        #[cfg(test)]
        self.received_by("proxy_heard");
        if let Some(runtime) = self.talk_proxy.open() {
            let voices = voices.cloned().unwrap_or_default();
            runtime.send(Input::Heard(Heard { text: text.to_owned(), speakers: voices.speakers, voiced_ms: voices.voiced_ms, hint: voices.hint }));
        }
    }

    /// The user spoke into their microphone: a final or a partial of its recognition.
    pub(crate) fn proxy_user_spoke(&self) {
        #[cfg(test)]
        self.received_by("user_spoke");
        if let Some(runtime) = self.talk_proxy.open() {
            runtime.send(Input::UserSpoke);
        }
    }

    /// The user sent typed text.
    pub(crate) fn proxy_user_typed(&self) {
        if let Some(runtime) = self.talk_proxy.open() {
            runtime.send(Input::UserTyped);
        }
    }

    /// Whether the listening device is heard now: its recorder, or its realtime session (also
    /// while it waits for Settings to close).
    fn proxy_listening(&self) -> bool {
        self.config().read(keys::ENABLE_TRANSCRIPTION_RECEIVE) || self.realtime_listening(Source::Speaker)
    }

    /// Whether the microphone is recognised now, so that its finals and partials tell the
    /// session the user speaks.
    fn mic_recognised(&self) -> bool {
        self.config().read(keys::ENABLE_TRANSCRIPTION_SEND) || self.realtime_requested(Source::Mic)
    }

    /// The devices the listening recognition records, by name: the realtime session's while it is
    /// requested, and the one the recorder has open while its recognition is on. The recorder's
    /// is the device it opened, not the one chosen: Auto Select can choose a device before the
    /// recorder moves, and the recorder falls back to another one it can open.
    fn listening_devices(&self) -> Vec<String> {
        let mut names: Vec<String> = self.realtime_endpoint(Source::Speaker).into_iter().collect();
        if self.config().read(keys::ENABLE_TRANSCRIPTION_RECEIVE)
            && let Some(device) = self.recorder_device(Source::Speaker).filter(|device| !device.is_no_device())
        {
            names.push(device.name);
        }
        names
    }

    /// Whether the listening device is the cable the voices play into (#1561).
    fn proxy_feedback(&self) -> bool {
        let Some(voice) = self.voice() else { return false };
        let output = voice.speech_output();
        self.listening_devices().iter().any(|name| astarot_audio_routing::naming::listening_hears_voice(name, &[&output]))
    }

    /// What a start still needs, as fixed codes, in the order the settings page shows them.
    fn proxy_missing(&self) -> Vec<&'static str> {
        let config = self.config();
        let mut missing = Vec::new();
        if config.read(keys::TALK_AI_PROXY_NAMES).is_empty() {
            missing.push(UiErrorCode::TalkProxyNamesRequired.as_str());
        }
        if config.read(keys::TALK_AI_PROXY_MODEL).is_empty() {
            missing.push(UiErrorCode::TalkProxyModelRequired.as_str());
        }
        if Backend::of(self) == Backend::OpenAi {
            match config.secret(OPENAI_SECRET) {
                Ok(Some(_)) => {}
                Ok(None) => missing.push(UiErrorCode::TalkKeyRequired.as_str()),
                Err(_) => missing.push(UiErrorCode::TalkCredentialUnavailable.as_str()),
            }
        }
        match self.voice() {
            Some(voice) if voice.speech_on() => {
                if !voice.speaks_into_virtual_mic() {
                    missing.push(UiErrorCode::TalkProxyVirtualMicRequired.as_str());
                }
            }
            _ => missing.push(UiErrorCode::TalkProxySpeechRequired.as_str()),
        }
        if !self.proxy_listening() {
            missing.push(UiErrorCode::TalkProxyListeningRequired.as_str());
        }
        if self.proxy_feedback() {
            missing.push(UiErrorCode::TalkProxyFeedback.as_str());
        }
        missing
    }

    fn proxy_readiness(&self) -> Value {
        let backend = Backend::of(self);
        let acknowledged = self.config().read(keys::TALK_AI_PROXY_NOTICE_ACK) >= NOTICE_VERSION;
        json!({
            "backend": backend.id(),
            "provider_name": backend.name(),
            "destination": backend.destination(self),
            "cloud": backend == Backend::OpenAi,
            "missing": self.proxy_missing(),
            "notice_version": NOTICE_VERSION,
            "notice_acknowledged": acknowledged,
        })
    }
}

fn refused(code: &str) -> Reply {
    Reply::conflict(code)
}

fn disabled() -> Reply {
    refused(UiErrorCode::TalkProxyDisabled.as_str())
}

/// `/set/enable/talk_ai_proxy`: a new session, with the user's consent given now.
pub(super) fn start(core: &Arc<Core>, request: crate::protocol::input::talk_ai::TalkAiProxyStartRequest) -> Reply {
    let _admission = core.delivery.begin_start();
    let mut session = core.talk_ai.lock().unwrap();
    if core.shutdown_requested() {
        return refused(UiErrorCode::TalkDisabled.as_str());
    }
    if !core.proxy_enabled() {
        return disabled();
    }
    if session.direct_open() || core.talk_proxy_open() {
        return refused(UiErrorCode::TalkAlreadyRunning.as_str());
    }
    let backend = Backend::of(core);
    let destination = backend.destination(core);
    // Consent is tied to the actual destination and is given anew for every start (ADR-018), with
    // the answers going into the virtual microphone, where others hear them.
    if request.backend != backend.id()
        || request.destination != destination.as_str()
        || !request.consent_proxy
        || !request.virtual_mic_ack
    {
        return invalid(UiErrorCode::TalkProxyConsentRequired.as_str());
    }
    // Nothing leaves the PC before the sending band shows (ADR-018).
    if !request.indicator_visible {
        return invalid(UiErrorCode::TalkIndicatorRequired.as_str());
    }
    if core.config().read(keys::TALK_AI_PROXY_NOTICE_ACK) < NOTICE_VERSION {
        return refused(UiErrorCode::TalkProxyNoticeRequired.as_str());
    }
    if let Some(code) = core.proxy_missing().first() {
        return refused(code);
    }
    let key = match backend {
        Backend::OpenAi => match core.config().secret(OPENAI_SECRET) {
            Ok(Some(key)) => Some(key),
            Ok(None) => return refused(UiErrorCode::TalkKeyRequired.as_str()),
            Err(_) => return refused(UiErrorCode::TalkCredentialUnavailable.as_str()),
        },
        Backend::Local => None,
    };
    let settings = settings(core);
    let engine = ChatEngine {
        base: destination,
        model: core.config().read(keys::TALK_AI_PROXY_MODEL),
        key,
        names: settings.names.clone(),
        note: core.config().read(keys::TALK_AI_PROXY_INSTRUCTIONS),
        transport: Arc::clone(&core.services().translation.transport),
    };
    let chatbox = core.config().read(keys::TALK_AI_PROXY_OPTIONS).chatbox;
    let (sender, inputs) = mpsc::channel();
    // Anchor the monotonic session clock once. Retained entries already have Unix timestamps.
    let record = core.talk_proxy.get().map(|old| old.shared.lock().unwrap().transcript.clone()).unwrap_or_default();
    let started_wall_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let runtime = Arc::new(Runtime {
        id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
        backend,
        sender: sender.clone(),
        shared: Mutex::new(Shared { state: State::Connecting, error: None, transcript: record.clone(), clearing: false }),
    });
    let machine = Machine::new(settings, started_wall_ms).with_transcript(record);
    let worker = Worker {
        core: Arc::downgrade(core),
        runtime: Arc::clone(&runtime),
        engine: Arc::new(engine),
        sender,
        started: Instant::now(),
        started_wall_ms,
        chatbox,
        evaluation: None,
        speech: None,
        muted: false,
        mic: None,
        checked: Instant::now(),
        listening_lost: None,
    };
    let spawned = std::thread::Builder::new().name("talk-ai-proxy".into()).spawn(move || worker.run(machine, inputs));
    if spawned.is_err() {
        return refused(UiErrorCode::TalkProxyWorker.as_str());
    }
    *core.talk_proxy.0.lock().unwrap() = Some(Arc::clone(&runtime));
    session.set_proxy_last(true);
    runtime.send(Input::Ready);
    ok(runtime.status())
}

/// A request on the open session: "Stop the answer" or "Resume".
fn control(core: &Core, session_id: crate::protocol::input::talk_ai::TalkSessionId, input: Input) -> Reply {
    if !core.proxy_enabled() {
        return disabled();
    }
    let Some(runtime) = core.talk_proxy.open() else { return refused(UiErrorCode::TalkNotReady.as_str()) };
    if session_id.0 != Some(runtime.id) {
        return refused(UiErrorCode::TalkNotReady.as_str());
    }
    runtime.send(input);
    ok(true)
}

/// A setting of the proxy: saved, and the open session ends, as it was started with the old one.
fn store_typed<T>(core: &Core, key: crate::config::Setting<T>, value: Option<Value>) -> Reply {
    let _session = core.talk_ai.lock().unwrap();
    let Some(value) = value else {
        return invalid(UiErrorCode::TalkSettingsInvalid.as_str());
    };
    match core.config().write_json(key, value) {
        Ok(value) => {
            core.stop_talk_proxy();
            ok(value)
        }
        Err(_) => invalid(UiErrorCode::TalkSettingsInvalid.as_str()),
    }
}

fn clear_transcript(core: &Core) {
    // Serialize with start, but release both locks before calling the UI.
    // End may already be queued and the worker may never handle ClearTranscript.
    let id = {
        let _session = core.talk_ai.lock().unwrap();
        let Some(runtime) = core.talk_proxy.get() else { return };
        let mut shared = runtime.shared.lock().unwrap();
        shared.transcript = Transcript::default();
        if !shared.state.open() || shared.clearing {
            return;
        }
        shared.clearing = true;
        runtime.send(Input::ClearTranscript);
        runtime.id
    };
    core.notify("talk_ai_proxy_transcript", json!({"session_id": id, "silent": 0, "entries": []}));
}

pub(super) fn set_names_reply(core: &Core, names: Option<crate::protocol::input::settings_objects::ProxyNamesInput>) -> Reply {
    store_typed(core, keys::TALK_AI_PROXY_NAMES, names.map(|crate::protocol::input::settings_objects::ProxyNamesInput(n)| json!(n)))
}

pub(super) fn set_options_reply(core: &Core, options: Option<crate::protocol::input::settings_objects::ProxyOptionsChange>) -> Reply {
    store_typed(core, keys::TALK_AI_PROXY_OPTIONS, options.map(|o| o.to_value()))
}

pub(super) fn set_instructions_reply(core: &Core, note: Option<crate::protocol::input::talk_ai::TalkAiProxyInstructionsInput>) -> Reply {
    store_typed(core, keys::TALK_AI_PROXY_INSTRUCTIONS, note.map(|v| json!(v.0)))
}

pub(super) fn set_backend_reply(core: &Core, backend: Option<crate::protocol::input::talk_ai::TalkAiProxyBackendInput>) -> Reply {
    store_typed(core, keys::TALK_AI_PROXY_BACKEND, backend.map(|v| json!(v.0)))
}

pub(super) fn set_model_reply(core: &Core, model: Option<crate::protocol::input::talk_ai::TalkAiProxyModelInput>) -> Reply {
    store_typed(core, keys::TALK_AI_PROXY_MODEL, model.map(|v| json!(v.0)))
}

pub(super) fn set_local_url_reply(core: &Core, url: Option<crate::protocol::input::talk_ai::TalkAiProxyLocalUrlInput>) -> Reply {
    store_typed(core, keys::TALK_AI_PROXY_LOCAL_URL, url.map(|v| json!(v.0)))
}

pub(super) fn set_notice_ack_reply(core: &Core, ack: Option<crate::protocol::input::talk_ai::TalkAiProxyNoticeAckInput>) -> Reply {
    let Some(crate::protocol::input::talk_ai::TalkAiProxyNoticeAckInput(version)) = ack else {
        return invalid(UiErrorCode::TalkSettingsInvalid.as_str());
    };
    match core.config().write_json(keys::TALK_AI_PROXY_NOTICE_ACK, json!(version)) {
        Ok(value) => ok(value),
        Err(_) => invalid(UiErrorCode::TalkSettingsInvalid.as_str()),
    }
}

pub(super) fn readiness_reply(core: &Core) -> Reply {
    if !core.proxy_enabled() {
        return disabled();
    }
    ok(core.proxy_readiness())
}

pub(super) fn disable_reply(core: &Core) -> Reply {
    core.stop_talk_proxy();
    ok(core.talk_proxy_status().unwrap_or_else(|| core.talk_ai.lock().unwrap().idle_status()))
}

pub(super) fn stop_answer_reply(core: &Core, session: crate::protocol::input::talk_ai::TalkSessionId) -> Reply {
    control(core, session, Input::StopAnswer)
}

pub(super) fn resume_reply(core: &Core, session: crate::protocol::input::talk_ai::TalkSessionId) -> Reply {
    control(core, session, Input::Resume)
}

pub(super) fn transcript_reply(core: &Core) -> Reply {
    if !core.proxy_enabled() {
        return disabled();
    }
    ok(core.talk_proxy.get().map_or_else(|| json!({ "session_id": null, "silent": 0, "entries": [] }), |runtime| runtime.transcript()))
}

pub(super) fn clear_transcript_reply(core: &Core) -> Reply {
    if !core.proxy_enabled() {
        return disabled();
    }
    clear_transcript(core);
    ok(true)
}

pub(super) fn add(b: &mut super::super::routes::Builder<'_>) {
    use super::super::routes::OPEN;
    b.get("/get/data/talk_ai_proxy_names", OPEN, keys::TALK_AI_PROXY_NAMES);
    b.command("/set/data/talk_ai_proxy_names", OPEN, |core, names| set_names_reply(core, names));
    b.get("/get/data/talk_ai_proxy_options", OPEN, keys::TALK_AI_PROXY_OPTIONS);
    b.command("/set/data/talk_ai_proxy_options", OPEN, |core, options| set_options_reply(core, options));
    b.get("/get/data/talk_ai_proxy_instructions", OPEN, keys::TALK_AI_PROXY_INSTRUCTIONS);
    b.command("/set/data/talk_ai_proxy_instructions", OPEN, |core, note| set_instructions_reply(core, note));
    b.get("/get/data/talk_ai_proxy_backend", OPEN, keys::TALK_AI_PROXY_BACKEND);
    b.command("/set/data/talk_ai_proxy_backend", OPEN, |core, backend| set_backend_reply(core, backend));
    b.get("/get/data/talk_ai_proxy_model", OPEN, keys::TALK_AI_PROXY_MODEL);
    b.command("/set/data/talk_ai_proxy_model", OPEN, |core, model| set_model_reply(core, model));
    b.get("/get/data/talk_ai_proxy_local_url", OPEN, keys::TALK_AI_PROXY_LOCAL_URL);
    b.command("/set/data/talk_ai_proxy_local_url", OPEN, |core, url| set_local_url_reply(core, url));
    b.get("/get/data/talk_ai_proxy_notice_ack", OPEN, keys::TALK_AI_PROXY_NOTICE_ACK);
    b.command("/set/data/talk_ai_proxy_notice_ack", OPEN, |core, ack| set_notice_ack_reply(core, ack));
    b.with("/get/data/talk_ai_proxy_readiness", OPEN, |core, _| readiness_reply(core));
    b.command("/set/enable/talk_ai_proxy", OPEN, start);
    b.with("/set/disable/talk_ai_proxy", OPEN, |core, _| disable_reply(core));
    b.command("/set/data/talk_ai_proxy_stop_answer", OPEN, |core, session| stop_answer_reply(core, session));
    b.command("/set/data/talk_ai_proxy_resume", OPEN, |core, session| resume_reply(core, session));
    b.with("/get/data/talk_ai_proxy_transcript", OPEN, |core, _| transcript_reply(core));
    b.with("/set/data/talk_ai_proxy_clear_transcript", OPEN, |core, _| clear_transcript_reply(core));
}

// ------------------------------------------------------------------------------ the worker

/// An answer given to speech, until it is spoken or not.
struct Speech {
    turn: u64,
    /// The speech counts when it was given.
    before: super::super::voice::SpeechCounts,
    started: bool,
    at: Instant,
}

/// The user's voice in the microphone's level: as loud as the threshold for [`MIC_SPEECH_MS`],
/// told at most once each [`MIC_REPEAT_MS`].
struct Onset {
    threshold: u32,
    /// How long it has been loud, in samples at `rate`: pieces of any length add up exactly.
    loud: u64,
    rate: u32,
    told: Option<Instant>,
}

impl Onset {
    fn new(threshold: u32) -> Onset {
        Onset { threshold, loud: 0, rate: 0, told: None }
    }

    /// Whether the user speaks, as `mono` at `rate` heard at `now` says.
    fn hear(&mut self, mono: &[i16], rate: u32, now: Instant) -> bool {
        if rate == 0 || mono.is_empty() {
            return false;
        }
        if rate != self.rate {
            // Another rate counts anew.
            (self.loud, self.rate) = (0, rate);
        }
        if pcm::rms(mono) >= self.threshold {
            self.loud += mono.len() as u64;
        } else {
            self.loud = 0;
        }
        let long_enough = self.loud * 1000 >= MIC_SPEECH_MS * u64::from(rate);
        if !long_enough || self.told.is_some_and(|at| now.duration_since(at) < Duration::from_millis(MIC_REPEAT_MS)) {
            return false;
        }
        self.told = Some(now);
        true
    }
}

/// How the session hears the microphone's level.
enum MicWatch {
    /// A capture of the session's own, while nothing recognises the microphone.
    Capture(Box<dyn astarot_transcription::capture::Capture>),
    /// The capture of the voice conversion that runs on it (#1563): no second capture.
    Conversion(super::super::voice::MicrophoneHold),
}

impl MicWatch {
    fn stop(self) {
        match self {
            MicWatch::Capture(mut capture) => {
                capture.request_stop();
                let _ = capture.stop();
            }
            MicWatch::Conversion(hold) => drop(hold),
        }
    }
}

struct Worker {
    core: Weak<Core>,
    runtime: Arc<Runtime>,
    engine: Arc<ChatEngine>,
    sender: mpsc::Sender<Input>,
    started: Instant,
    started_wall_ms: u64,
    chatbox: bool,
    evaluation: Option<(u64, Cancel)>,
    speech: Option<Speech>,
    muted: bool,
    mic: Option<MicWatch>,
    checked: Instant,
    listening_lost: Option<Instant>,
}

impl Worker {
    fn now(&self) -> u64 {
        self.started_wall_ms + self.started.elapsed().as_millis() as u64
    }

    fn run(mut self, mut machine: Machine, inputs: mpsc::Receiver<Input>) {
        loop {
            let input = match inputs.recv_timeout(TICK) {
                Ok(input) => input,
                Err(mpsc::RecvTimeoutError::Timeout) => Input::Tick,
                Err(mpsc::RecvTimeoutError::Disconnected) => Input::End,
            };
            let mut pending = vec![input];
            if self.core.upgrade().is_none_or(|core| core.shutdown_requested()) {
                pending.push(Input::End);
            } else if matches!(pending[0], Input::Tick) {
                pending.extend(self.observe());
            }
            for input in pending {
                let cleared = matches!(input, Input::ClearTranscript);
                let effects = machine.step(input, self.now());
                let ended = self.carry_out(&machine, effects, cleared);
                if ended {
                    self.finish();
                    return;
                }
            }
        }
    }

    /// What changed outside the session since the last tick.
    fn observe(&mut self) -> Vec<Input> {
        let Some(core) = self.core.upgrade() else { return vec![Input::End] };
        let mut inputs = Vec::new();
        let muted = core.voice().is_some_and(|voice| voice.muted());
        if muted != self.muted {
            self.muted = muted;
            inputs.push(Input::Mute(muted));
        }
        if let Some(speech) = self.speech.as_mut() {
            let counts = core.voice().map(|voice| voice.speech_counts()).unwrap_or_default();
            if !speech.started && counts.active {
                speech.started = true;
                inputs.push(Input::PlaybackStarted { turn: speech.turn });
            }
            let settled = counts.settled() > speech.before.settled() && !counts.active && counts.queued == 0;
            if settled || speech.at.elapsed() >= SPEECH_WAIT {
                let completed = counts.completed > speech.before.completed;
                inputs.push(Input::PlaybackEnded { turn: speech.turn, completed });
                self.speech = None;
            }
        }
        if self.checked.elapsed() >= CHECK_EVERY {
            self.checked = Instant::now();
            if core.proxy_feedback() {
                inputs.push(Input::Feedback);
            }
            if core.proxy_listening() {
                self.listening_lost = None;
            } else if self.listening_lost.get_or_insert_with(Instant::now).elapsed() >= LISTENING_GRACE {
                inputs.push(Input::ListeningFailed);
            }
            self.watch_microphone(&core);
        }
        inputs
    }

    /// Hears the microphone's level: through the voice conversion's capture while a conversion
    /// runs on it, which costs no second capture, also while the microphone is recognised (the
    /// classic recorder tells only its finals); otherwise through a capture of the session's own,
    /// only while nothing recognises the microphone. A change is followed at the next check.
    fn watch_microphone(&mut self, core: &Arc<Core>) {
        let conversion = core.voice().filter(|voice| voice.conversion_hears_microphone()).cloned();
        let own = conversion.is_none() && !core.mic_recognised();
        match &self.mic {
            Some(MicWatch::Conversion(_)) if conversion.is_some() => return,
            Some(MicWatch::Capture(_)) if own => return,
            _ => self.stop_watching(),
        }
        if conversion.is_none() && !own {
            return;
        }
        let threshold = core.config().read(keys::MIC_THRESHOLD).max(1) as u32;
        if let Some(voice) = conversion {
            let onset = Mutex::new(Onset::new(threshold));
            let sender = self.sender.clone();
            let hold = voice.hear_microphone(Arc::new(move |bytes: &[u8]| {
                let spoke = onset.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hear(&pcm::samples(bytes), astarot_voice_conversion::protocol::RATE, Instant::now());
                if spoke {
                    let _ = sender.send(Input::UserSpoke);
                }
            }));
            self.mic = Some(MicWatch::Conversion(hold));
            return;
        }
        let capture = (core.services().transcription.capture)(core.config().environment());
        if !core.audio_devices().saved(Source::Mic).auto {
            core.audio_devices().refresh();
        }
        let Some(target) = super::audio::microphone(core, capture.as_ref())
            .and_then(|mic| super::audio::capture_target(mic, capture.as_ref()))
        else {
            return;
        };
        let sender = self.sender.clone();
        let mut onset = Onset::new(threshold);
        let on_audio = Box::new(move |samples: &[i16], rate: u32, channels: u16, _: Option<Duration>| -> bool {
            if channels == 0 {
                return true;
            }
            let mono = pcm::to_mono(samples, channels.into());
            if onset.hear(&mono, rate, Instant::now()) {
                return sender.send(Input::UserSpoke).is_ok();
            }
            true
        });
        if let Ok(capture) = capture.open(Source::Mic, &target, Duration::from_secs(5), on_audio, Box::new(|_| {})) {
            self.mic = Some(MicWatch::Capture(capture));
        }
    }

    /// Lets go of the microphone, however the session heard it.
    fn stop_watching(&mut self) {
        if let Some(mic) = self.mic.take() {
            mic.stop();
        }
    }

    /// Carries out what the machine asked for. Returns whether the session ended.
    fn carry_out(&mut self, machine: &Machine, effects: Vec<Effect>, cleared: bool) -> bool {
        let mut status = false;
        let mut transcript = false;
        let mut ended = None;
        for effect in effects {
            match effect {
                Effect::Evaluate { turn, context } => {
                    let cancel = Cancel::new();
                    let (engine, sender, stop) = (Arc::clone(&self.engine), self.sender.clone(), cancel.clone());
                    let spawned = std::thread::Builder::new().name("talk-ai-proxy-engine".into()).spawn(move || {
                        let input = match engine.decide(&context, &stop) {
                            Ok(decision) => Input::Decided { turn, decision },
                            Err(error) => Input::EngineFailed { turn, error },
                        };
                        if !stop.is_cancelled() {
                            let _ = sender.send(input);
                        }
                    });
                    if spawned.is_err() {
                        let _ = self.sender.send(Input::EngineFailed { turn, error: astarot_talk_ai::proxy::EngineError::Unreachable });
                    }
                    self.evaluation = Some((turn, cancel));
                }
                Effect::CancelEvaluation { turn } => {
                    if let Some((current, cancel)) = self.evaluation.take() {
                        if current == turn {
                            cancel.cancel();
                        } else {
                            self.evaluation = Some((current, cancel));
                        }
                    }
                }
                Effect::Speak { turn, spoken, reply } => self.speak(turn, &spoken, &reply),
                Effect::CancelSpeech { turn } => {
                    if self.speech.as_ref().is_some_and(|speech| speech.turn == turn) {
                        self.speech = None;
                        if let Some(voice) = self.core.upgrade().and_then(|core| core.voice().cloned()) {
                            voice.cancel_proxy_answer(&self.answer_id(turn));
                        }
                    }
                }
                Effect::State(_) => status = true,
                Effect::Transcript => transcript = true,
                Effect::Ended(ending) => ended = Some(ending),
            }
        }
        {
            let mut shared = self.runtime.shared.lock().unwrap();
            shared.state = machine.state();
            if cleared {
                shared.clearing = false;
            }
            // The synchronous clear already notified the UI. Suppress snapshots
            // from inputs ahead of the clear and the duplicate from the clear itself.
            transcript = transcript && !shared.clearing && !cleared;
            if transcript {
                #[cfg(test)]
                if let Some(core) = self.core.upgrade() {
                    core.received_by("conversation_history");
                }
                shared.transcript = machine.transcript().clone();
            }
            if let Some(ending) = ended {
                shared.error = ending.code();
            }
        }
        if let Some(core) = self.core.upgrade() {
            if status || ended.is_some() {
                core.notify("talk_ai_status", self.runtime.status());
            }
            if transcript {
                core.notify("talk_ai_proxy_transcript", self.runtime.transcript());
            }
        }
        ended.is_some()
    }

    /// Gives an answer to speech: into the virtual microphone, in the user's voice.
    fn speak(&mut self, turn: u64, spoken: &str, reply: &str) {
        let Some(core) = self.core.upgrade() else { return };
        let Some(voice) = core.voice().cloned() else {
            let _ = self.sender.send(Input::PlaybackEnded { turn, completed: false });
            return;
        };
        let before = voice.speech_counts();
        let japanese = astarot_talk_ai::proxy::safety::is_japanese(spoken);
        if voice.speak_proxy_answer(self.answer_id(turn), spoken, japanese) {
            self.speech = Some(Speech { turn, before, started: false, at: Instant::now() });
        } else {
            let _ = self.sender.send(Input::PlaybackEnded { turn, completed: false });
        }
        if self.chatbox {
            let _ = core.chatbox_send(&|| Some(format!("[AI Proxy] {reply}")));
        }
    }

    /// The speech bus's id of one turn's answer, which a cancel names.
    fn answer_id(&self, turn: u64) -> String {
        format!("talk-ai-proxy-{}-{turn}", self.runtime.id)
    }

    /// Lets go of everything the session holds.
    fn finish(&mut self) {
        if let Some((_, cancel)) = self.evaluation.take() {
            cancel.cancel();
        }
        if let Some(speech) = self.speech.take()
            && let Some(voice) = self.core.upgrade().and_then(|core| core.voice().cloned())
        {
            voice.cancel_proxy_answer(&self.answer_id(speech.turn));
        }
        self.stop_watching();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_notifies_even_when_end_is_already_queued() {
        use crate::controller::{Services, test_support};

        #[derive(Default)]
        struct Records(Mutex<Vec<Value>>);
        impl crate::dispatch::Output for Records {
            fn answer(&self, _: u16, endpoint: Option<&str>, result: &Value) {
                if endpoint == Some("/run/talk_ai_proxy_transcript") {
                    self.0.lock().unwrap().push(result.clone());
                }
            }
            fn received(&self, _: &str, _: &Value) {}
            fn note(&self, _: &str) {}
        }

        let dir = tempfile::tempdir().unwrap();
        let config = test_support::core(dir.path(), Services::default()).config().clone();
        let records = Arc::new(Records::default());
        let core = Core::new(config, Arc::new(crate::log::Log::disabled()), records.clone(), Services::default());
        let mut machine = Machine::new(Settings::default(), 0);
        machine.step(Input::Ready, 0);
        machine.step(Input::Heard(Heard {
            text: "Hello".into(), speakers: vec!["a".into(), "b".into()], voiced_ms: None, hint: String::new(),
        }), 1);
        assert_eq!(machine.transcript().silent(), 1);
        let (sender, queue) = mpsc::channel();
        let runtime = Arc::new(Runtime {
            id: 42, backend: Backend::Local, sender,
            shared: Mutex::new(Shared {
                state: State::Listening, error: None, transcript: machine.transcript().clone(), clearing: false,
            }),
        });
        *core.talk_proxy.0.lock().unwrap() = Some(runtime.clone());
        core.stop_talk_proxy();
        clear_transcript(&core);
        let end = queue.try_recv().unwrap();
        assert!(matches!(end, Input::End));
        assert!(!machine.step(end, 2).contains(&Effect::Transcript));
        assert!(matches!(queue.try_recv(), Ok(Input::ClearTranscript)));
        let empty = json!({"session_id":42, "entries":[], "silent":0});
        assert_eq!(runtime.transcript(), empty);
        assert_eq!(*records.0.lock().unwrap(), [empty]);
    }

    #[test]
    fn the_user_speaks_after_200_ms_as_loud_as_the_threshold_told_at_most_twice_a_second() {
        // 20 ms at 48 kHz, at a level.
        let part = |level: i16| vec![level; 960];
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut onset = Onset::new(300);
        // Nine parts as loud as the threshold are 180 ms: not yet; the tenth is 200 ms.
        for n in 0..9 {
            assert!(!onset.hear(&part(300), 48000, at(n * 20)), "part {n}");
        }
        assert!(onset.hear(&part(300), 48000, at(180)));
        // Still speaking: told again only 500 ms after it was told.
        assert!(!onset.hear(&part(300), 48000, at(200)));
        assert!(!onset.hear(&part(300), 48000, at(679)));
        assert!(onset.hear(&part(300), 48000, at(680)));
        // A quieter part starts the count again.
        assert!(!onset.hear(&part(299), 48000, at(1200)));
        for n in 0..9 {
            assert!(!onset.hear(&part(-1000), 48000, at(1220 + n * 20)), "part {n} after the pause");
        }
        assert!(onset.hear(&part(-1000), 48000, at(1400)));
        // The rate tells the length: 200 ms at 16 kHz is one piece of 3,200 samples.
        assert!(Onset::new(300).hear(&vec![400; 3200], 16000, start));
        assert!(!Onset::new(300).hear(&vec![400; 3199], 16000, start));
        // Pieces that are no whole number of milliseconds add up exactly: 75 pieces of 128
        // samples at 48 kHz (2.67 ms each) are 200 ms.
        let mut onset = Onset::new(300);
        for n in 0..74 {
            assert!(!onset.hear(&[400; 128], 48000, start), "piece {n}");
        }
        assert!(onset.hear(&[400; 128], 48000, start));
        // Another rate counts anew: 190 ms at 48 kHz, then 10 ms at 16 kHz, is not 200 ms.
        let mut onset = Onset::new(300);
        assert!(!onset.hear(&vec![400; 9120], 48000, start));
        assert!(!onset.hear(&[400; 160], 16000, start));
        // Nothing, or no rate, is never speech.
        assert!(!Onset::new(1).hear(&[], 48000, start));
        assert!(!Onset::new(1).hear(&part(1000), 0, start));
    }
}
