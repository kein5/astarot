//! The settings a node holds for itself: the device of a capture or of the virtual microphone, the
//! language preset of a translation, the voice of a speech node, and the pitch and the blend of a
//! voice changer.
//!
//! The voice of a speech node is a reference recording for speech.cpp, and one of the engine's own
//! voices for the others. A node holds the latter with the engine it is of, and never reads with
//! the voice of another one.
//!
//! - They are kept in [`GraphNode::settings`], and so in the workflow's file.
//! - A node without a value follows the common settings, and a translation the preset of its
//!   workflow. So does every node of a file written before, of a template and of a new workflow. A
//!   value that breaks the rules below counts as none.
//! - The runtime opens one microphone, one speaker capture, one voice, one conversion and one
//!   output. [`FreeGraph::node_in_use`] says whose settings it takes when a workflow has more nodes.
//! - A recognition and a text to speech run with the engine of their kind ([`super::runtimes`]).
//!   Each input goes through one recognition, as a text goes through one translation.
//! - A text is translated once, by the preset of the translation its source goes through
//!   ([`FreeGraph::translation_of`]). Each source can go through another one.

use super::Project;
use super::free_graph::{FreeGraph, GraphNode, ports_for_node};
use super::runtimes::{RECOGNITION_KINDS, SPEECH, SPEECH_KINDS, SettingsEngines, feature_of, is_recognition, runtime_of};
use crate::config::{EngineVoices, TABS};
use crate::voice_settings::DirectSettings;
pub use astarot_audio_routing::app_capture::SpeakerApp;
pub use astarot_audio_routing::selection::Saved;
use astarot_tts::settings::{EngineVoice, IRODORI_CPU, SPEECHCPP, VoiceSettings};
use serde_json::{Number, Value, json};

const TRANSLATION_KINDS: &[&str] = &["core.translate"];
const DEVICE: &str = "device";
const SPEAKER_APP: &str = "app";
const LANGUAGES: &str = "languagePreset";
const TRANSLATION_INSTRUCTIONS: &str = "translationInstructions";
const VOICE: &str = "voice";
const ENGINE_VOICE: &str = "engineVoice";
const PITCH: &str = "pitch";
const INDEX_RATE: &str = "indexRate";
const PROTECT: &str = "protect";
const FILTER_RADIUS: &str = "filterRadius";
const RMS_MIX_RATE: &str = "rmsMixRate";
const PLUGIN_PARAMS: &str = "pluginParams";
const RATE_LIMIT_INTERVAL_MS: &str = "intervalMs";
const RATE_LIMIT_OVERFLOW: &str = "overflow";
const DEBOUNCE_WINDOW_MS: &str = "windowMs";
const DEBOUNCE_MODE: &str = "mode";
const TEXT_FIND: &str = "find";
const TEXT_REPLACE: &str = "replace";
const TEXT_CASE_SENSITIVE: &str = "caseSensitive";
const TEXT_USE_REGEX: &str = "useRegex";
const TEXT_MASK_WORDS: &str = "maskWords";
const TEXT_MAX_CHARS: &str = "maxChars";
const TEXT_TEMPLATE: &str = "template";
const SPLIT_MAX_CHARS: &str = "maxChars";
const SPLIT_INTERVAL_MS: &str = "intervalMs";
const PHRASE_TEXT: &str = "phrase";
const SLEEP_DELAY_MS: &str = "delayMs";
const COUNTER_EVERY: &str = "every";
const GATE_OPEN: &str = "open";
const SWITCH_MATCH_BY: &str = "matchBy";
const SWITCH_PATTERN: &str = "pattern";
const RANDOM_CANDIDATES: &str = "candidates";
const TRIGGER_HOTKEY: &str = "hotkey";
const AUDIO_THRESHOLD_DB: &str = "thresholdDb";
const AUDIO_COOLDOWN_MS: &str = "cooldownMs";
const AUDIO_GAIN_DB: &str = "gainDb";
const REGION_X: &str = "regionX";
const REGION_Y: &str = "regionY";
const REGION_W: &str = "regionW";
const REGION_H: &str = "regionH";
const REGION_SOURCE: &str = "regionSource";
pub const DEFAULT_REGION_SOURCE: &str = "window";
const APPEND_FILE: &str = "appendFile";
const APPEND_FORMAT: &str = "appendFormat";
const OSC_HOST: &str = "oscHost";
const OSC_PORT: &str = "oscPort";
const OSC_ADDRESS: &str = "oscAddress";
const OSC_VALUE_TYPE: &str = "oscValueType";
/// The limits of the common settings for the same values.
const DEVICE_CHARS: usize = 512;
const VOICE_CHARS: usize = 128;
const PITCHES: std::ops::RangeInclusive<i64> = -24..=24;
pub const DEFAULT_RATE_LIMIT_INTERVAL_MS: u64 = 1500;
pub const RATE_LIMIT_INTERVAL_RANGE: std::ops::RangeInclusive<u64> = 100..=60_000;
pub const DEFAULT_DEBOUNCE_WINDOW_MS: u64 = 2000;
pub const DEBOUNCE_WINDOW_RANGE: std::ops::RangeInclusive<u64> = 100..=60_000;
pub const TEXT_FIND_MAX_CHARS: usize = 256;
pub const TEXT_MASK_MAX_CHARS: usize = 512;
pub const TEXT_REPLACE_MAX_CHARS_LIMIT: std::ops::RangeInclusive<u64> = 0..=2000;
pub const TEXT_TEMPLATE_MAX_CHARS: usize = 512;
pub const DEFAULT_TEXT_TEMPLATE: &str = "{text}";
pub const DEFAULT_SPLIT_MAX_CHARS: u64 = 144;
pub const SPLIT_MAX_CHARS_RANGE: std::ops::RangeInclusive<u64> = 10..=1000;
pub const SPLIT_INTERVAL_RANGE: std::ops::RangeInclusive<u64> = 0..=10_000;
pub const PHRASE_MAX_CHARS: usize = 500;
pub const DEFAULT_SLEEP_DELAY_MS: u64 = 1000;
pub const SLEEP_DELAY_RANGE: std::ops::RangeInclusive<u64> = 0..=30_000;
pub const DEFAULT_COUNTER_EVERY: u64 = 1;
pub const COUNTER_EVERY_RANGE: std::ops::RangeInclusive<u64> = 1..=1000;
pub const SWITCH_PATTERN_MAX_CHARS: usize = 256;
pub const RANDOM_CANDIDATES_MAX_CHARS: usize = 1024;
pub const TRIGGER_HOTKEY_MAX_CHARS: usize = 64;
pub const DEFAULT_TRIGGER_INTERVAL_MS: u64 = 10_000;
pub const TRIGGER_INTERVAL_RANGE: std::ops::RangeInclusive<u64> = 1_000..=3_600_000;
pub const DEFAULT_AUDIO_THRESHOLD_DB: i64 = -20;
pub const AUDIO_THRESHOLD_DB_RANGE: std::ops::RangeInclusive<i64> = -60..=0;
pub const DEFAULT_AUDIO_COOLDOWN_MS: u64 = 1000;
pub const AUDIO_COOLDOWN_RANGE: std::ops::RangeInclusive<u64> = 100..=60_000;
pub const DEFAULT_CAPTION_DELAY_MS: u64 = 500;
pub const CAPTION_DELAY_RANGE: std::ops::RangeInclusive<u64> = 0..=10_000;
pub const AUDIO_GAIN_DB_RANGE: std::ops::RangeInclusive<i64> = -24..=24;
pub const AUDIO_DELAY_RANGE: std::ops::RangeInclusive<u64> = 0..=2_000;
pub const REGION_ORIGIN_RANGE: std::ops::RangeInclusive<u64> = 0..=999;
pub const REGION_SIZE_RANGE: std::ops::RangeInclusive<u64> = 1..=1000;
pub const OSC_PORT_RANGE: std::ops::RangeInclusive<u64> = 1..=65535;

/// Where a text comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSource {
    Mic,
    Chat,
    Speaker,
    Ocr,
}

impl TextSource {
    pub const ALL: [Self; 4] = [Self::Mic, Self::Chat, Self::Speaker, Self::Ocr];

    /// Whether the text came from the user themselves (microphone or typed chat), as opposed to
    /// other people's speech (speaker capture or OCR).
    pub fn is_own_speech(self) -> bool {
        matches!(self, Self::Mic | Self::Chat)
    }

    pub(super) fn node_kind(self) -> &'static str {
        match self {
            Self::Mic => "core.mic",
            Self::Chat => "core.chat",
            Self::Speaker => "core.speaker",
            Self::Ocr => "core.ocr",
        }
    }
}

/// A setting of a node's own.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeValue {
    /// The device of a microphone or speaker node, or the system's default device.
    Capture(Saved),
    /// Per-application speaker capture target for a `core.speaker` node (`None` returns to
    /// whole-device capture).
    SpeakerApp(Option<SpeakerApp>),
    /// The device others hear, by its id and its name.
    Output { id: String, name: String },
    /// The language preset of a translation, one of [`TABS`].
    Languages(String),
    /// Per-node custom translation instructions overriding `LLM_TRANSLATION_INSTRUCTIONS`.
    /// Empty or whitespace clears the override so the node inherits the common setting.
    TranslationInstructions(String),
    /// The voice of a speech node; `none` reads without a reference recording.
    Voice(String),
    /// A voice of the engine a speech node runs with, for every engine but speech.cpp.
    EngineVoice(EngineVoice),
    /// In semitones.
    Pitch(i64),
    /// From 0 to 1.
    IndexRate(f64),
    Protect(f64),
    FilterRadius(u8),
    RmsMixRate(f64),
    /// Minimum interval between forwarded messages for `core.rate_limit` (100..=60000 ms).
    RateLimitIntervalMs(u64),
    /// Overflow policy for `core.rate_limit`: `"drop"` or `"queue"`.
    RateLimitOverflow(String),
    /// Suppression window for `core.debounce` (100..=60000 ms).
    DebounceWindowMs(u64),
    /// Suppression mode for `core.debounce`: `"duplicate"` or `"any"`.
    DebounceMode(String),
    /// Search pattern for `core.text_replace` (empty clears replacement).
    TextFind(String),
    /// Replacement string for `core.text_replace`.
    TextReplace(String),
    /// Case sensitivity toggle for `core.text_replace`.
    TextCaseSensitive(bool),
    /// Regular expression mode toggle for `core.text_replace` (defaults to literal mode).
    TextUseRegex(bool),
    /// Comma/newline separated words masked with `***` in `core.text_replace`.
    TextMaskWords(String),
    /// Maximum character length for `core.text_replace` (`0` = unlimited) or `core.text_split` (`10..=1000`).
    TextMaxChars(u64),
    /// Template format string for `core.text_template`.
    TextTemplate(String),
    /// Delay between split chunks for `core.text_split` (`0..=10000` ms).
    SplitIntervalMs(u64),
    /// Fixed phrase emitted by `core.phrase_source`.
    PhraseText(String),
    /// Non-blocking delay for `core.sleep` (`0..=30000` ms).
    SleepDelayMs(u64),
    /// Pass-every-N interval for `core.counter` (`1..=1000`).
    CounterEvery(u64),
    /// Initial open/closed state for `core.toggle_gate`.
    GateOpen(bool),
    /// Match field for `core.switch`: `"keyword"`, `"language"`, or `"speaker"`.
    SwitchMatchBy(String),
    /// Match pattern list (comma/pipe-separated) for `core.switch`.
    SwitchPattern(String),
    /// Pipe/newline-separated candidate texts for `core.random_choice`.
    RandomCandidates(String),
    /// Key combo for `core.trigger.hotkey`.
    TriggerHotkey(String),
    /// Periodic interval for `core.trigger.interval` (`1000..=3600000` ms).
    TriggerIntervalMs(u64),
    /// Level threshold in dBFS for `core.trigger.audio_level` (`-60..=0`).
    AudioThresholdDb(i64),
    /// Cooldown for `core.trigger.audio_level` (`100..=60000` ms).
    AudioCooldownMs(u64),
    /// Caption delay (`0..=10000` ms) for `core.caption_delay`.
    CaptionDelayMs(u64),
    /// Gain in dB (`-24..=24`) for `core.audio_gain`.
    AudioGainDb(i64),
    /// Audio delay (`0..=2000` ms) for `core.audio_delay`.
    AudioDelayMs(u64),
    /// Normalized permille capture region bounds (`0..=999`, `1..=1000`) for `core.screen_region`.
    RegionX(u64),
    RegionY(u64),
    RegionW(u64),
    RegionH(u64),
    /// Screen capture source (`"window"`, `"monitor"`, or `"vr"`) for `core.screen_region`.
    RegionSource(String),
    /// Relative filename (`.txt` / `.csv` / `.jsonl`) under the managed append folder for `core.file_append`.
    AppendFile(String),
    /// Entry format (`"plain"`, `"timestamped"`, `"csv"`, `"jsonl"`) for `core.file_append`.
    AppendFormat(String),
    /// Local loopback or private LAN IP literal (or `"localhost"`) for `core.osc_send`.
    OscHost(String),
    /// Destination UDP port (`1..=65535`) for `core.osc_send`.
    OscPort(u64),
    /// OSC 1.0 address path (e.g. `"/astarot/text"`) for `core.osc_send`.
    OscAddress(String),
    /// OSC argument type (`"string"`, `"int"`, `"float"`, `"bool"`) for `core.osc_send`.
    OscValueType(String),
}

/// What the nodes in use say for the runtime. `None` follows the common settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeValues {
    pub mic: Option<Saved>,
    pub speaker: Option<Saved>,
    pub speaker_app: Option<SpeakerApp>,
    pub output: Option<String>,
    pub voice: Option<String>,
    /// The voice of an engine, with the engine it is of.
    pub engine_voice: Option<(&'static str, EngineVoice)>,
    pub pitch: Option<i64>,
    pub index_rate: Option<f64>,
    pub protect: Option<f64>,
    pub filter_radius: Option<u8>,
    pub rms_mix_rate: Option<f64>,
    /// The recognition engine of the microphone and of the speaker.
    pub recognition: [Option<&'static str>; 2],
    /// The engine that reads Japanese aloud.
    pub speech: Option<&'static str>,
    /// Chat and microphone input stages, resolved only when a workflow is applied.
    pub speech_inputs: Option<[&'static str; 2]>,
}

fn plain(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// The kinds the runtime runs one of, together with `kind`. Empty for a kind without settings of
/// its own, and for a translation: each source has its own.
fn one_of(kind: &str) -> &'static [&'static str] {
    match feature_of(kind) {
        "core.mic" => &["core.mic"],
        "core.speaker" => &["core.speaker"],
        SPEECH => SPEECH_KINDS,
        "core.rvc" => &["core.rvc"],
        "core.output" => &["core.output"],
        _ => &[],
    }
}

fn keys(kind: &str) -> &'static [&'static str] {
    match kind {
        "core.mic" | "core.output" => &[DEVICE],
        "core.speaker" => &[DEVICE, SPEAKER_APP],
        SPEECH | "core.tts.irodori" => &[VOICE],
        kind if runtime_of(kind).is_some_and(|runtime| matches!(runtime.engine, SPEECHCPP | IRODORI_CPU)) => &[VOICE],
        kind if voices_of(kind).is_some() => &[ENGINE_VOICE],
        "core.rvc" => &[PITCH, INDEX_RATE, PROTECT, FILTER_RADIUS, RMS_MIX_RATE],
        "core.translate" => &[LANGUAGES, TRANSLATION_INSTRUCTIONS],
        "core.rate_limit" => &[RATE_LIMIT_INTERVAL_MS, RATE_LIMIT_OVERFLOW],
        "core.debounce" => &[DEBOUNCE_WINDOW_MS, DEBOUNCE_MODE],
        "core.text_replace" => &[TEXT_FIND, TEXT_REPLACE, TEXT_CASE_SENSITIVE, TEXT_USE_REGEX, TEXT_MASK_WORDS, TEXT_MAX_CHARS],
        "core.text_template" => &[TEXT_TEMPLATE],
        "core.text_split" => &[SPLIT_MAX_CHARS, SPLIT_INTERVAL_MS],
        "core.phrase_source" => &[PHRASE_TEXT],
        "core.sleep" => &[SLEEP_DELAY_MS],
        "core.counter" => &[COUNTER_EVERY],
        "core.toggle_gate" => &[GATE_OPEN],
        "core.switch" => &[SWITCH_MATCH_BY, SWITCH_PATTERN, TEXT_CASE_SENSITIVE],
        "core.random_choice" => &[RANDOM_CANDIDATES],
        "core.trigger.hotkey" => &[TRIGGER_HOTKEY],
        "core.trigger.interval" => &[RATE_LIMIT_INTERVAL_MS],
        "core.trigger.audio_level" => &[AUDIO_THRESHOLD_DB, AUDIO_COOLDOWN_MS],
        "core.caption_delay" => &[SLEEP_DELAY_MS],
        "core.audio_gain" => &[AUDIO_GAIN_DB],
        "core.audio_delay" => &[SLEEP_DELAY_MS],
        "core.screen_region" => &[REGION_X, REGION_Y, REGION_W, REGION_H, REGION_SOURCE],
        "core.file_append" => &[APPEND_FILE, APPEND_FORMAT],
        "core.osc_send" => &[OSC_HOST, OSC_PORT, OSC_ADDRESS, OSC_VALUE_TYPE],
        _ => &[],
    }
}

fn stored_voice(engine: &str, voice: &EngineVoice) -> Value {
    json!({ "engine": engine, "id": voice.id, "speaker": voice.speaker, "style": voice.style })
}

/// The engine whose voices a speech node of `kind` reads with. `None` for speech.cpp and
/// `irodori-cpu`, which read with a reference recording, and for what is no speech node.
pub fn voices_of(kind: &str) -> Option<&'static str> {
    runtime_of(kind)
        .filter(|runtime| runtime.feature == SPEECH && !matches!(runtime.engine, SPEECHCPP | IRODORI_CPU))
        .map(|runtime| runtime.engine)
}

impl GraphNode {
    fn own(&self, key: &str) -> Option<&Value> {
        self.settings.get(key).filter(|_| keys(&self.kind).contains(&key))
    }

    /// Whether a file for another person takes the node's own setting `key` along. A device and a
    /// reference recording are of this PC. A key that is not named here stays.
    pub(super) fn shares(&self, key: &str) -> bool {
        match key {
            LANGUAGES => self.own_languages().is_some(),
            TRANSLATION_INSTRUCTIONS => self.own_translation_instructions().is_some(),
            ENGINE_VOICE => self.own_engine_voice().is_some_and(|(engine, voice)| self.settings[ENGINE_VOICE] == stored_voice(engine, &voice)),
            PITCH => self.own_pitch().is_some(),
            INDEX_RATE => self.own_index_rate().is_some(),
            PROTECT => self.own_protect().is_some(),
            FILTER_RADIUS => self.own_filter_radius().is_some(),
            RMS_MIX_RATE => self.own_rms_mix_rate().is_some(),
            RATE_LIMIT_INTERVAL_MS => {
                self.own_rate_limit_interval_ms().is_some()
                    || self.own_split_interval_ms().is_some()
                    || self.own_trigger_interval_ms().is_some()
            }
            RATE_LIMIT_OVERFLOW => self.own_rate_limit_overflow().is_some(),
            DEBOUNCE_WINDOW_MS => self.own_debounce_window_ms().is_some(),
            DEBOUNCE_MODE => self.own_debounce_mode().is_some(),
            TEXT_FIND => self.own_text_find().is_some(),
            TEXT_REPLACE => self.own_text_replace().is_some(),
            TEXT_CASE_SENSITIVE => self.own_text_case_sensitive().is_some(),
            TEXT_USE_REGEX => self.own_text_use_regex().is_some(),
            TEXT_MASK_WORDS => self.own_text_mask_words().is_some(),
            TEXT_MAX_CHARS => self.own_text_max_chars().is_some() || self.own_split_max_chars().is_some(),
            TEXT_TEMPLATE => self.own_text_template().is_some(),
            PHRASE_TEXT => self.own_phrase_text().is_some(),
            SLEEP_DELAY_MS => {
                self.own_sleep_delay_ms().is_some()
                    || self.own_caption_delay_ms().is_some()
                    || self.own_audio_delay_ms().is_some()
            }
            COUNTER_EVERY => self.own_counter_every().is_some(),
            GATE_OPEN => self.own_gate_open().is_some(),
            SWITCH_MATCH_BY => self.own_switch_match_by().is_some(),
            SWITCH_PATTERN => self.own_switch_pattern().is_some(),
            RANDOM_CANDIDATES => self.own_random_candidates().is_some(),
            TRIGGER_HOTKEY => self.own_trigger_hotkey().is_some(),
            AUDIO_THRESHOLD_DB => self.own_audio_threshold_db().is_some(),
            AUDIO_COOLDOWN_MS => self.own_audio_cooldown_ms().is_some(),
            AUDIO_GAIN_DB => self.own_audio_gain_db().is_some(),
            REGION_X => self.own_region_x().is_some(),
            REGION_Y => self.own_region_y().is_some(),
            REGION_W => self.own_region_w().is_some(),
            REGION_H => self.own_region_h().is_some(),
            APPEND_FILE => self.own_append_file().is_some(),
            APPEND_FORMAT => self.own_append_format().is_some(),
            // `oscHost` is intentionally NOT exported in shared presets so imported workflows
            // always start targeting loopback (`127.0.0.1`) rather than another user's LAN IP.
            OSC_PORT => self.own_osc_port().is_some(),
            OSC_ADDRESS => self.own_osc_address().is_some(),
            OSC_VALUE_TYPE => self.own_osc_value_type().is_some(),
            PLUGIN_PARAMS => {
                self.kind == "core.plugin"
                    && self
                        .settings
                        .get(PLUGIN_PARAMS)
                        .is_some_and(crate::plugin::params::is_shareable_param_map)
            }
            _ => false,
        }
    }

    /// The device a microphone or speaker node captures.
    pub fn capture_choice(&self) -> Option<Saved> {
        let device = self.own(DEVICE)?;
        let auto = device.get("auto")?.as_bool()?;
        if auto {
            return Some(Saved { auto, ..Saved::default() });
        }
        let text = |key: &str| device.get(key).and_then(Value::as_str).filter(|text| plain(text, DEVICE_CHARS)).map(str::to_owned);
        Some(Saved { host: text("host").unwrap_or_default(), name: text("name")?, id: text("id")?, auto })
    }

    /// The target application a `core.speaker` node captures, if switched to per-app mode.
    pub fn speaker_app(&self) -> Option<SpeakerApp> {
        let app = self.own(SPEAKER_APP).filter(|_| self.kind == "core.speaker")?;
        let executable = app.get("executable")?.as_str()?;
        let label = app.get("label").and_then(Value::as_str).unwrap_or_default();
        SpeakerApp::new(executable, label)
    }

    /// The device of a virtual microphone node: its id and its name.
    pub fn output_choice(&self) -> Option<(&str, &str)> {
        let device = self.own(DEVICE).filter(|_| self.kind == "core.output")?;
        let text = |key: &str| device.get(key)?.as_str().filter(|text| plain(text, DEVICE_CHARS));
        Some((text("id")?, text("name").unwrap_or_default()))
    }

    /// The language preset a translation node holds, one of [`TABS`].
    pub fn own_languages(&self) -> Option<&'static str> {
        let held = self.own(LANGUAGES)?.as_str()?;
        TABS.into_iter().find(|tab| *tab == held)
    }

    /// Per-node custom translation instructions for a `core.translate` node.
    /// `None` means the node inherits the common `LLM_TRANSLATION_INSTRUCTIONS`.
    pub fn own_translation_instructions(&self) -> Option<&str> {
        let text = self.own(TRANSLATION_INSTRUCTIONS)?.as_str()?;
        (!text.trim().is_empty() && crate::config::schema::llm_instructions_valid(text)).then_some(text)
    }

    pub fn own_voice(&self) -> Option<&str> {
        self.own(VOICE)?.as_str().filter(|voice| !voice.trim().is_empty() && plain(voice, VOICE_CHARS))
    }

    /// The voice of its engine that a speech node holds, with that engine.
    pub fn own_engine_voice(&self) -> Option<(&'static str, EngineVoice)> {
        let held = self.own(ENGINE_VOICE)?;
        let text = |field: &str| held.get(field)?.as_str().map(str::to_owned);
        let engine = voices_of(&self.kind).filter(|engine| text("engine").as_deref() == Some(*engine))?;
        let voice = EngineVoice { id: text("id")?, speaker: text("speaker")?, style: text("style")? };
        EngineVoices::takes(&voice).then_some((engine, voice))
    }

    pub fn own_pitch(&self) -> Option<i64> {
        self.own(PITCH)?.as_i64().filter(|pitch| PITCHES.contains(pitch))
    }

    pub fn own_protect(&self) -> Option<f64> {
        self.own(PROTECT)?.as_f64().filter(|x| (0.0..=0.5).contains(x))
    }

    pub fn own_filter_radius(&self) -> Option<u8> {
        self.own(FILTER_RADIUS)?.as_u64().filter(|x| *x <= 7).map(|x| x as u8)
    }

    pub fn own_rms_mix_rate(&self) -> Option<f64> {
        self.own(RMS_MIX_RATE)?.as_f64().filter(|x| (0.0..=1.0).contains(x))
    }

    pub fn own_index_rate(&self) -> Option<f64> {
        self.own(INDEX_RATE)?.as_f64().filter(|rate| (0.0..=1.0).contains(rate))
    }

    pub fn own_rate_limit_interval_ms(&self) -> Option<u64> {
        (self.kind == "core.rate_limit")
            .then(|| self.own(RATE_LIMIT_INTERVAL_MS)?.as_u64())
            .flatten()
            .filter(|ms| RATE_LIMIT_INTERVAL_RANGE.contains(ms))
    }

    pub fn rate_limit_interval_ms(&self) -> u64 {
        self.own_rate_limit_interval_ms()
            .unwrap_or(DEFAULT_RATE_LIMIT_INTERVAL_MS)
    }

    pub fn own_rate_limit_overflow(&self) -> Option<&'static str> {
        match self.own(RATE_LIMIT_OVERFLOW)?.as_str()? {
            "drop" => Some("drop"),
            "queue" => Some("queue"),
            _ => None,
        }
    }

    pub fn rate_limit_overflow(&self) -> &'static str {
        self.own_rate_limit_overflow().unwrap_or("drop")
    }

    pub fn own_debounce_window_ms(&self) -> Option<u64> {
        self.own(DEBOUNCE_WINDOW_MS)?
            .as_u64()
            .filter(|ms| DEBOUNCE_WINDOW_RANGE.contains(ms))
    }

    pub fn debounce_window_ms(&self) -> u64 {
        self.own_debounce_window_ms()
            .unwrap_or(DEFAULT_DEBOUNCE_WINDOW_MS)
    }

    pub fn own_debounce_mode(&self) -> Option<&'static str> {
        match self.own(DEBOUNCE_MODE)?.as_str()? {
            "duplicate" => Some("duplicate"),
            "any" => Some("any"),
            _ => None,
        }
    }

    pub fn debounce_mode(&self) -> &'static str {
        self.own_debounce_mode().unwrap_or("duplicate")
    }

    pub fn own_text_find(&self) -> Option<&str> {
        self.own(TEXT_FIND)?.as_str().filter(|s| plain(s, TEXT_FIND_MAX_CHARS))
    }

    pub fn text_find(&self) -> &str {
        self.own_text_find().unwrap_or("")
    }

    pub fn own_text_replace(&self) -> Option<&str> {
        self.own(TEXT_REPLACE)?.as_str().filter(|s| plain(s, TEXT_FIND_MAX_CHARS))
    }

    pub fn text_replace(&self) -> &str {
        self.own_text_replace().unwrap_or("")
    }

    pub fn own_text_case_sensitive(&self) -> Option<bool> {
        self.own(TEXT_CASE_SENSITIVE)?.as_bool()
    }

    pub fn text_case_sensitive(&self) -> bool {
        self.own_text_case_sensitive().unwrap_or(false)
    }

    pub fn own_text_use_regex(&self) -> Option<bool> {
        self.own(TEXT_USE_REGEX)?.as_bool()
    }

    pub fn text_use_regex(&self) -> bool {
        self.own_text_use_regex().unwrap_or(false)
    }

    pub fn own_text_mask_words(&self) -> Option<&str> {
        self.own(TEXT_MASK_WORDS)?
            .as_str()
            .filter(|s| s.chars().count() <= TEXT_MASK_MAX_CHARS && !s.chars().any(|c| c.is_control() && c != '\n'))
    }

    pub fn text_mask_words(&self) -> &str {
        self.own_text_mask_words().unwrap_or("")
    }

    pub fn own_text_max_chars(&self) -> Option<u64> {
        (self.kind == "core.text_replace")
            .then(|| self.own(TEXT_MAX_CHARS)?.as_u64())
            .flatten()
            .filter(|n| TEXT_REPLACE_MAX_CHARS_LIMIT.contains(n))
    }

    pub fn text_max_chars(&self) -> u64 {
        self.own_text_max_chars().unwrap_or(0)
    }

    pub fn own_text_template(&self) -> Option<&str> {
        self.own(TEXT_TEMPLATE)?
            .as_str()
            .filter(|s| !s.is_empty() && plain(s, TEXT_TEMPLATE_MAX_CHARS))
    }

    pub fn text_template(&self) -> &str {
        self.own_text_template().unwrap_or(DEFAULT_TEXT_TEMPLATE)
    }

    pub fn own_split_max_chars(&self) -> Option<u64> {
        (self.kind == "core.text_split")
            .then(|| self.own(SPLIT_MAX_CHARS)?.as_u64())
            .flatten()
            .filter(|n| SPLIT_MAX_CHARS_RANGE.contains(n))
    }

    pub fn split_max_chars(&self) -> u64 {
        self.own_split_max_chars().unwrap_or(DEFAULT_SPLIT_MAX_CHARS)
    }

    pub fn own_split_interval_ms(&self) -> Option<u64> {
        (self.kind == "core.text_split")
            .then(|| self.own(SPLIT_INTERVAL_MS)?.as_u64())
            .flatten()
            .filter(|ms| SPLIT_INTERVAL_RANGE.contains(ms))
    }

    pub fn split_interval_ms(&self) -> u64 {
        self.own_split_interval_ms().unwrap_or(0)
    }

    pub fn own_phrase_text(&self) -> Option<&str> {
        self.own(PHRASE_TEXT)?.as_str().filter(|s| plain(s, PHRASE_MAX_CHARS))
    }

    pub fn phrase_text(&self) -> &str {
        self.own_phrase_text().unwrap_or("")
    }

    pub fn own_sleep_delay_ms(&self) -> Option<u64> {
        (self.kind == "core.sleep")
            .then(|| self.own(SLEEP_DELAY_MS)?.as_u64())
            .flatten()
            .filter(|ms| SLEEP_DELAY_RANGE.contains(ms))
    }

    pub fn sleep_delay_ms(&self) -> u64 {
        self.own_sleep_delay_ms().unwrap_or(DEFAULT_SLEEP_DELAY_MS)
    }

    pub fn own_counter_every(&self) -> Option<u64> {
        self.own(COUNTER_EVERY)?
            .as_u64()
            .filter(|n| COUNTER_EVERY_RANGE.contains(n))
    }

    pub fn counter_every(&self) -> u64 {
        self.own_counter_every().unwrap_or(DEFAULT_COUNTER_EVERY)
    }

    pub fn own_gate_open(&self) -> Option<bool> {
        self.own(GATE_OPEN)?.as_bool()
    }

    pub fn gate_open(&self) -> bool {
        self.own_gate_open().unwrap_or(true)
    }

    pub fn own_switch_match_by(&self) -> Option<&'static str> {
        match self.own(SWITCH_MATCH_BY)?.as_str()? {
            "keyword" => Some("keyword"),
            "language" => Some("language"),
            "speaker" => Some("speaker"),
            _ => None,
        }
    }

    pub fn switch_match_by(&self) -> &'static str {
        self.own_switch_match_by().unwrap_or("keyword")
    }

    pub fn own_switch_pattern(&self) -> Option<&str> {
        self.own(SWITCH_PATTERN)?.as_str().filter(|s| plain(s, SWITCH_PATTERN_MAX_CHARS))
    }

    pub fn switch_pattern(&self) -> &str {
        self.own_switch_pattern().unwrap_or("")
    }

    pub fn own_random_candidates(&self) -> Option<&str> {
        self.own(RANDOM_CANDIDATES)?
            .as_str()
            .filter(|s| s.chars().count() <= RANDOM_CANDIDATES_MAX_CHARS && !s.chars().any(|c| c.is_control() && c != '\n'))
    }

    pub fn random_candidates(&self) -> &str {
        self.own_random_candidates().unwrap_or("")
    }

    pub fn own_trigger_hotkey(&self) -> Option<&str> {
        self.own(TRIGGER_HOTKEY)?
            .as_str()
            .filter(|s| plain(s, TRIGGER_HOTKEY_MAX_CHARS))
    }

    pub fn trigger_hotkey(&self) -> &str {
        self.own_trigger_hotkey().unwrap_or("")
    }

    pub fn own_trigger_interval_ms(&self) -> Option<u64> {
        (self.kind == "core.trigger.interval")
            .then(|| self.own(RATE_LIMIT_INTERVAL_MS)?.as_u64())
            .flatten()
            .filter(|ms| TRIGGER_INTERVAL_RANGE.contains(ms))
    }

    pub fn trigger_interval_ms(&self) -> u64 {
        self.own_trigger_interval_ms()
            .unwrap_or(DEFAULT_TRIGGER_INTERVAL_MS)
    }

    pub fn own_audio_threshold_db(&self) -> Option<i64> {
        self.own(AUDIO_THRESHOLD_DB)?
            .as_i64()
            .filter(|db| AUDIO_THRESHOLD_DB_RANGE.contains(db))
    }

    pub fn audio_threshold_db(&self) -> i64 {
        self.own_audio_threshold_db()
            .unwrap_or(DEFAULT_AUDIO_THRESHOLD_DB)
    }

    pub fn own_audio_cooldown_ms(&self) -> Option<u64> {
        self.own(AUDIO_COOLDOWN_MS)?
            .as_u64()
            .filter(|ms| AUDIO_COOLDOWN_RANGE.contains(ms))
    }

    pub fn audio_cooldown_ms(&self) -> u64 {
        self.own_audio_cooldown_ms()
            .unwrap_or(DEFAULT_AUDIO_COOLDOWN_MS)
    }

    pub fn own_caption_delay_ms(&self) -> Option<u64> {
        (self.kind == "core.caption_delay")
            .then(|| self.own(SLEEP_DELAY_MS)?.as_u64())
            .flatten()
            .filter(|ms| CAPTION_DELAY_RANGE.contains(ms))
    }

    pub fn caption_delay_ms(&self) -> u64 {
        self.own_caption_delay_ms()
            .unwrap_or(DEFAULT_CAPTION_DELAY_MS)
    }

    pub fn own_audio_gain_db(&self) -> Option<i64> {
        self.own(AUDIO_GAIN_DB)?
            .as_i64()
            .filter(|db| AUDIO_GAIN_DB_RANGE.contains(db))
    }

    pub fn audio_gain_db(&self) -> i64 {
        self.own_audio_gain_db().unwrap_or(0)
    }

    pub fn own_audio_delay_ms(&self) -> Option<u64> {
        (self.kind == "core.audio_delay")
            .then(|| self.own(SLEEP_DELAY_MS)?.as_u64())
            .flatten()
            .filter(|ms| AUDIO_DELAY_RANGE.contains(ms))
    }

    pub fn audio_delay_ms(&self) -> u64 {
        self.own_audio_delay_ms().unwrap_or(0)
    }

    pub fn own_region_x(&self) -> Option<u64> {
        self.own(REGION_X)?.as_u64().filter(|v| REGION_ORIGIN_RANGE.contains(v))
    }

    pub fn own_region_y(&self) -> Option<u64> {
        self.own(REGION_Y)?.as_u64().filter(|v| REGION_ORIGIN_RANGE.contains(v))
    }

    pub fn own_region_w(&self) -> Option<u64> {
        self.own(REGION_W)?.as_u64().filter(|v| REGION_SIZE_RANGE.contains(v))
    }

    pub fn own_region_h(&self) -> Option<u64> {
        self.own(REGION_H)?.as_u64().filter(|v| REGION_SIZE_RANGE.contains(v))
    }

    pub fn own_region_source(&self) -> Option<&str> {
        self.own(REGION_SOURCE)?
            .as_str()
            .filter(|v| matches!(*v, "window" | "monitor" | "vr"))
    }

    pub fn screen_region_source(&self) -> &str {
        self.own_region_source().unwrap_or(DEFAULT_REGION_SOURCE)
    }

    /// Normalized capture region `(x, y, w, h)` in permille (`0..=1000`).
    pub fn screen_region_permille(&self) -> (u64, u64, u64, u64) {
        let x = self.own_region_x().unwrap_or(0).min(999);
        let y = self.own_region_y().unwrap_or(0).min(999);
        let w = self.own_region_w().unwrap_or(1000).clamp(1, 1000 - x);
        let h = self.own_region_h().unwrap_or(1000).clamp(1, 1000 - y);
        (x, y, w, h)
    }

    pub fn own_append_file(&self) -> Option<&str> {
        let raw = self.own(APPEND_FILE)?.as_str()?;
        crate::controller::messages::local_sinks::validate_append_file_name(raw).ok()
    }

    pub fn append_file(&self) -> &str {
        self.own_append_file()
            .unwrap_or(crate::controller::messages::local_sinks::DEFAULT_APPEND_FILE)
    }

    pub fn own_append_format(&self) -> Option<&'static str> {
        match self.own(APPEND_FORMAT)?.as_str()? {
            "plain" => Some("plain"),
            "timestamped" => Some("timestamped"),
            "csv" => Some("csv"),
            "jsonl" => Some("jsonl"),
            _ => None,
        }
    }

    pub fn append_format(&self) -> &'static str {
        self.own_append_format()
            .unwrap_or(crate::controller::messages::local_sinks::DEFAULT_APPEND_FORMAT)
    }

    pub fn own_osc_host(&self) -> Option<&str> {
        let raw = self.own(OSC_HOST)?.as_str()?.trim();
        crate::controller::messages::local_sinks::validate_local_osc_host(raw)
            .ok()
            .map(|_| raw)
    }

    pub fn osc_host(&self) -> &str {
        self.own_osc_host()
            .unwrap_or(crate::controller::messages::local_sinks::DEFAULT_OSC_HOST)
    }

    pub fn own_osc_port(&self) -> Option<u64> {
        self.own(OSC_PORT)?
            .as_u64()
            .filter(|p| OSC_PORT_RANGE.contains(p))
    }

    pub fn osc_port(&self) -> u16 {
        self.own_osc_port()
            .unwrap_or(crate::controller::messages::local_sinks::DEFAULT_OSC_PORT) as u16
    }

    pub fn own_osc_address(&self) -> Option<&str> {
        let raw = self.own(OSC_ADDRESS)?.as_str()?;
        crate::controller::messages::local_sinks::validate_osc_address(raw).ok()
    }

    pub fn osc_address(&self) -> &str {
        self.own_osc_address()
            .unwrap_or(crate::controller::messages::local_sinks::DEFAULT_OSC_ADDRESS)
    }

    pub fn own_osc_value_type(&self) -> Option<&'static str> {
        match self.own(OSC_VALUE_TYPE)?.as_str()? {
            "string" => Some("string"),
            "int" => Some("int"),
            "float" => Some("float"),
            "bool" => Some("bool"),
            _ => None,
        }
    }

    pub fn osc_value_type(&self) -> &'static str {
        self.own_osc_value_type()
            .unwrap_or(crate::controller::messages::local_sinks::DEFAULT_OSC_VALUE_TYPE)
    }

    /// Gives the node a setting of its own. Answers whether it changed: a value that is not the
    /// node's to hold, or that breaks the limits, changes nothing.
    pub fn set_own(&mut self, value: &NodeValue) -> bool {
        if let NodeValue::TranslationInstructions(text) = value
            && text.trim().is_empty()
        {
            if !keys(&self.kind).contains(&TRANSLATION_INSTRUCTIONS) {
                return false;
            }
            return self.settings.remove(TRANSLATION_INSTRUCTIONS).is_some();
        }
        if let NodeValue::SpeakerApp(None) = value {
            if !keys(&self.kind).contains(&SPEAKER_APP) {
                return false;
            }
            return self.settings.remove(SPEAKER_APP).is_some();
        }
        let (key, stored) = match value {
            NodeValue::Capture(Saved { auto: true, .. }) => (DEVICE, json!({ "auto": true })),
            NodeValue::Capture(saved) => (DEVICE, json!({ "auto": false, "id": saved.id, "name": saved.name, "host": saved.host })),
            NodeValue::SpeakerApp(Some(app)) => (SPEAKER_APP, json!({ "executable": app.executable, "label": app.label })),
            NodeValue::SpeakerApp(None) => unreachable!(),
            NodeValue::Output { id, name } => (DEVICE, json!({ "id": id, "name": name })),
            NodeValue::Languages(tab) => (LANGUAGES, json!(tab)),
            NodeValue::TranslationInstructions(text) => (TRANSLATION_INSTRUCTIONS, json!(text)),
            NodeValue::Voice(voice) => (VOICE, json!(voice)),
            NodeValue::EngineVoice(voice) => (ENGINE_VOICE, stored_voice(voices_of(&self.kind).unwrap_or_default(), voice)),
            NodeValue::Pitch(pitch) => (PITCH, json!(pitch)),
            NodeValue::IndexRate(rate) => (INDEX_RATE, json!(rate)),
            NodeValue::Protect(value) => (PROTECT, json!(value)),
            NodeValue::FilterRadius(value) => (FILTER_RADIUS, json!(value)),
            NodeValue::RmsMixRate(value) => (RMS_MIX_RATE, json!(value)),
            NodeValue::RateLimitIntervalMs(ms) => (RATE_LIMIT_INTERVAL_MS, json!(ms)),
            NodeValue::RateLimitOverflow(mode) => (RATE_LIMIT_OVERFLOW, json!(mode)),
            NodeValue::DebounceWindowMs(ms) => (DEBOUNCE_WINDOW_MS, json!(ms)),
            NodeValue::DebounceMode(mode) => (DEBOUNCE_MODE, json!(mode)),
            NodeValue::TextFind(text) => (TEXT_FIND, json!(text)),
            NodeValue::TextReplace(text) => (TEXT_REPLACE, json!(text)),
            NodeValue::TextCaseSensitive(flag) => (TEXT_CASE_SENSITIVE, json!(flag)),
            NodeValue::TextUseRegex(flag) => (TEXT_USE_REGEX, json!(flag)),
            NodeValue::TextMaskWords(words) => (TEXT_MASK_WORDS, json!(words)),
            NodeValue::TextMaxChars(n) => (TEXT_MAX_CHARS, json!(n)),
            NodeValue::TextTemplate(tpl) => (TEXT_TEMPLATE, json!(tpl)),
            NodeValue::SplitIntervalMs(ms) => (SPLIT_INTERVAL_MS, json!(ms)),
            NodeValue::PhraseText(phrase) => (PHRASE_TEXT, json!(phrase)),
            NodeValue::SleepDelayMs(ms) => (SLEEP_DELAY_MS, json!(ms)),
            NodeValue::CounterEvery(n) => (COUNTER_EVERY, json!(n)),
            NodeValue::GateOpen(open) => (GATE_OPEN, json!(open)),
            NodeValue::SwitchMatchBy(by) => (SWITCH_MATCH_BY, json!(by)),
            NodeValue::SwitchPattern(pat) => (SWITCH_PATTERN, json!(pat)),
            NodeValue::RandomCandidates(cands) => (RANDOM_CANDIDATES, json!(cands)),
            NodeValue::TriggerHotkey(keys) => (TRIGGER_HOTKEY, json!(keys)),
            NodeValue::TriggerIntervalMs(ms) => (RATE_LIMIT_INTERVAL_MS, json!(ms)),
            NodeValue::AudioThresholdDb(db) => (AUDIO_THRESHOLD_DB, json!(db)),
            NodeValue::AudioCooldownMs(ms) => (AUDIO_COOLDOWN_MS, json!(ms)),
            NodeValue::CaptionDelayMs(ms) => (SLEEP_DELAY_MS, json!(ms)),
            NodeValue::AudioGainDb(db) => (AUDIO_GAIN_DB, json!(db)),
            NodeValue::AudioDelayMs(ms) => (SLEEP_DELAY_MS, json!(ms)),
            NodeValue::RegionX(v) => (REGION_X, json!(v)),
            NodeValue::RegionY(v) => (REGION_Y, json!(v)),
            NodeValue::RegionW(v) => (REGION_W, json!(v)),
            NodeValue::RegionH(v) => (REGION_H, json!(v)),
            NodeValue::RegionSource(v) => (REGION_SOURCE, json!(v)),
            NodeValue::AppendFile(file) => (APPEND_FILE, json!(file.trim())),
            NodeValue::AppendFormat(fmt) => (APPEND_FORMAT, json!(fmt)),
            NodeValue::OscHost(host) => (OSC_HOST, json!(host.trim())),
            NodeValue::OscPort(port) => (OSC_PORT, json!(port)),
            NodeValue::OscAddress(addr) => (OSC_ADDRESS, json!(addr.trim())),
            NodeValue::OscValueType(kind) => (OSC_VALUE_TYPE, json!(kind)),
        };
        if self.settings.get(key) == Some(&stored) {
            return false;
        }
        let mut next = self.clone();
        next.settings.insert(key.into(), stored);
        let holds = match value {
            NodeValue::Capture(_) => matches!(self.kind.as_str(), "core.mic" | "core.speaker") && next.capture_choice().is_some(),
            NodeValue::SpeakerApp(Some(app)) => self.kind == "core.speaker" && app.is_valid() && next.speaker_app().as_ref() == Some(app),
            NodeValue::SpeakerApp(None) => unreachable!(),
            NodeValue::Output { .. } => next.output_choice().is_some(),
            NodeValue::Languages(_) => next.own_languages().is_some(),
            NodeValue::TranslationInstructions(_) => next.own_translation_instructions().is_some(),
            NodeValue::Voice(_) => next.own_voice().is_some(),
            NodeValue::EngineVoice(_) => next.own_engine_voice().is_some(),
            NodeValue::Pitch(_) => next.own_pitch().is_some(),
            NodeValue::IndexRate(_) => next.own_index_rate().is_some(),
            NodeValue::Protect(_) => next.own_protect().is_some(),
            NodeValue::FilterRadius(_) => next.own_filter_radius().is_some(),
            NodeValue::RmsMixRate(_) => next.own_rms_mix_rate().is_some(),
            NodeValue::RateLimitIntervalMs(_) => next.own_rate_limit_interval_ms().is_some(),
            NodeValue::RateLimitOverflow(_) => next.own_rate_limit_overflow().is_some(),
            NodeValue::DebounceWindowMs(_) => next.own_debounce_window_ms().is_some(),
            NodeValue::DebounceMode(_) => next.own_debounce_mode().is_some(),
            NodeValue::TextFind(_) => next.own_text_find().is_some(),
            NodeValue::TextReplace(_) => next.own_text_replace().is_some(),
            NodeValue::TextCaseSensitive(_) => next.own_text_case_sensitive().is_some(),
            NodeValue::TextUseRegex(_) => next.own_text_use_regex().is_some(),
            NodeValue::TextMaskWords(_) => next.own_text_mask_words().is_some(),
            NodeValue::TextMaxChars(_) => next.own_text_max_chars().is_some() || next.own_split_max_chars().is_some(),
            NodeValue::TextTemplate(_) => next.own_text_template().is_some(),
            NodeValue::SplitIntervalMs(_) => next.own_split_interval_ms().is_some(),
            NodeValue::PhraseText(_) => next.own_phrase_text().is_some(),
            NodeValue::SleepDelayMs(_) => next.own_sleep_delay_ms().is_some(),
            NodeValue::CounterEvery(_) => next.own_counter_every().is_some(),
            NodeValue::GateOpen(_) => next.own_gate_open().is_some(),
            NodeValue::SwitchMatchBy(_) => next.own_switch_match_by().is_some(),
            NodeValue::SwitchPattern(_) => next.own_switch_pattern().is_some(),
            NodeValue::RandomCandidates(_) => next.own_random_candidates().is_some(),
            NodeValue::TriggerHotkey(_) => next.own_trigger_hotkey().is_some(),
            NodeValue::TriggerIntervalMs(_) => next.own_trigger_interval_ms().is_some(),
            NodeValue::AudioThresholdDb(_) => next.own_audio_threshold_db().is_some(),
            NodeValue::AudioCooldownMs(_) => next.own_audio_cooldown_ms().is_some(),
            NodeValue::CaptionDelayMs(_) => next.own_caption_delay_ms().is_some(),
            NodeValue::AudioGainDb(_) => next.own_audio_gain_db().is_some(),
            NodeValue::AudioDelayMs(_) => next.own_audio_delay_ms().is_some(),
            NodeValue::RegionX(_) => next.own_region_x().is_some(),
            NodeValue::RegionY(_) => next.own_region_y().is_some(),
            NodeValue::RegionW(_) => next.own_region_w().is_some(),
            NodeValue::RegionH(_) => next.own_region_h().is_some(),
            NodeValue::RegionSource(_) => next.own_region_source().is_some(),
            NodeValue::AppendFile(_) => next.own_append_file().is_some(),
            NodeValue::AppendFormat(_) => next.own_append_format().is_some(),
            NodeValue::OscHost(_) => next.own_osc_host().is_some(),
            NodeValue::OscPort(_) => next.own_osc_port().is_some(),
            NodeValue::OscAddress(_) => next.own_osc_address().is_some(),
            NodeValue::OscValueType(_) => next.own_osc_value_type().is_some(),
        };
        if holds {
            *self = next;
        }
        holds
    }

    /// Whether the node holds a setting of its own.
    pub fn has_own(&self) -> bool {
        self.capture_choice().is_some()
            || self.speaker_app().is_some()
            || self.output_choice().is_some()
            || self.own_languages().is_some()
            || self.own_translation_instructions().is_some()
            || self.own_voice().is_some()
            || self.own_engine_voice().is_some()
            || self.own_pitch().is_some()
            || self.own_index_rate().is_some()
            || self.own_protect().is_some()
            || self.own_filter_radius().is_some()
            || self.own_rms_mix_rate().is_some()
            || self.own_rate_limit_interval_ms().is_some()
            || self.own_rate_limit_overflow().is_some()
            || self.own_debounce_window_ms().is_some()
            || self.own_debounce_mode().is_some()
            || self.own_text_find().is_some()
            || self.own_text_replace().is_some()
            || self.own_text_case_sensitive().is_some()
            || self.own_text_use_regex().is_some()
            || self.own_text_mask_words().is_some()
            || self.own_text_max_chars().is_some()
            || self.own_text_template().is_some()
            || self.own_split_max_chars().is_some()
            || self.own_split_interval_ms().is_some()
            || self.own_phrase_text().is_some()
            || self.own_sleep_delay_ms().is_some()
            || self.own_counter_every().is_some()
            || self.own_gate_open().is_some()
            || self.own_switch_match_by().is_some()
            || self.own_switch_pattern().is_some()
            || self.own_random_candidates().is_some()
            || self.own_trigger_hotkey().is_some()
            || self.own_trigger_interval_ms().is_some()
            || self.own_audio_threshold_db().is_some()
            || self.own_audio_cooldown_ms().is_some()
            || self.own_caption_delay_ms().is_some()
            || self.own_audio_gain_db().is_some()
            || self.own_audio_delay_ms().is_some()
            || self.own_region_x().is_some()
            || self.own_region_y().is_some()
            || self.own_region_w().is_some()
            || self.own_region_h().is_some()
            || self.own_region_source().is_some()
            || self.own_append_file().is_some()
            || self.own_append_format().is_some()
            || self.own_osc_host().is_some()
            || self.own_osc_port().is_some()
            || self.own_osc_address().is_some()
            || self.own_osc_value_type().is_some()
    }

    /// Drops the node's own settings: it follows the common ones again. Answers whether it had any.
    pub fn clear_own(&mut self) -> bool {
        let before = self.settings.len();
        for key in keys(&self.kind) {
            self.settings.remove(*key);
        }
        self.settings.len() != before
    }

    fn same_own(&self, other: &Self) -> bool {
        self.own_engine() == other.own_engine() && self.capture_choice() == other.capture_choice() && self.speaker_app() == other.speaker_app() && self.output_choice() == other.output_choice() && self.own_voice() == other.own_voice()
            && self.own_engine_voice() == other.own_engine_voice()
            && self.own_pitch() == other.own_pitch() && self.own_index_rate() == other.own_index_rate()
            && self.own_protect() == other.own_protect()
            && self.own_filter_radius() == other.own_filter_radius()
            && self.own_rms_mix_rate() == other.own_rms_mix_rate()
    }
}

impl FreeGraph {
    /// Whether every side of the node with ports has an enabled wire to an enabled node.
    fn wired(&self, node: &GraphNode) -> bool {
        let (inputs, outputs) = ports_for_node(node);
        let joined = |own: usize, other: usize| {
            self.edges.iter().any(|edge| {
                let ends = [&edge.from[0], &edge.to[0]];
                edge.is_enabled() && *ends[own] == node.id && self.node_is_enabled_in_graph(ends[other])
            })
        };
        (inputs.is_empty() || joined(1, 0)) && (outputs.is_empty() || joined(0, 1))
    }

    /// The node whose own settings the runtime takes for `kind`: of the nodes that are on, one that
    /// is wired before one that is not, and then the one placed first.
    pub fn node_in_use(&self, kind: &str) -> Option<&GraphNode> {
        let kinds = one_of(kind);
        let on = || self.nodes.iter().filter(|node| kinds.contains(&node.kind.as_str()) && self.node_is_enabled_in_graph(&node.id));
        on().find(|node| self.wired(node)).or_else(|| on().next())
    }

    /// The nodes of `kinds` that `source` reaches: over the nodes and the wires that are on, or
    /// over all of them.
    fn reached(&self, source: TextSource, kinds: &[&str], on: bool) -> Vec<&GraphNode> {
        let reached = self.nodes_between_kinds(&[source.node_kind()], kinds, on);
        self.nodes.iter().filter(|node| kinds.contains(&node.kind.as_str()) && reached.contains(&node.id)).collect()
    }

    pub(super) fn plugin_translation(&self, input: &str) -> Option<&GraphNode> {
        let mut nodes = self.nodes.iter().filter(|node| TRANSLATION_KINDS.contains(&node.kind.as_str())
            && self.has_enabled_path_in_graph(input, &node.id));
        nodes.clone().find(|node| self.wired(node)).or_else(|| nodes.next())
    }

    fn translations_of(&self, source: TextSource, on: bool) -> Vec<&GraphNode> {
        self.reached(source, TRANSLATION_KINDS, on)
    }

    /// The translation node whose preset a text of `source` takes: of the ones it reaches, one that
    /// goes on to an output before one that does not, and then the one placed first. A source whose
    /// way is off keeps the preset of the translation on it.
    pub fn translation_of(&self, source: TextSource) -> Option<&GraphNode> {
        self.first_of(source, TRANSLATION_KINDS)
    }

    /// The recognition node that hears `source`, chosen as a translation is
    /// ([`Self::translation_of`]).
    pub fn recognition_of(&self, source: TextSource) -> Option<&GraphNode> {
        self.first_of(source, RECOGNITION_KINDS)
    }

    fn first_of(&self, source: TextSource, kinds: &[&str]) -> Option<&GraphNode> {
        [true, false].into_iter().find_map(|on| {
            let nodes = self.reached(source, kinds, on);
            nodes.iter().find(|node| self.wired(node)).or(nodes.first()).copied()
        })
    }

    /// The node in use in place of `id`, where that makes a difference: both are on, and their own
    /// settings are not the same.
    pub fn used_instead(&self, id: &str) -> Option<&GraphNode> {
        let node = self.nodes.iter().find(|node| node.id == id)?;
        self.node_in_use(&node.kind)
            .filter(|used| used.id != id && self.node_is_enabled_in_graph(id) && !used.same_own(node))
    }

    /// The nodes of `kinds` used in place of the node `id` by the sources that reach it. Empty
    /// where one of them uses it, and where none reaches it.
    fn others_instead(&self, id: &str, kinds: &[&str]) -> Vec<&GraphNode> {
        let mut others = Vec::new();
        for source in TextSource::ALL {
            if self.reached(source, kinds, true).iter().any(|reached| reached.id == id) {
                match self.first_of(source, kinds) {
                    Some(used) if used.id != id => others.push(used),
                    _ => return Vec::new(),
                }
            }
        }
        others
    }
}

impl Project {
    /// The language preset of a translation node: its own, or the workflow's.
    pub fn preset_of_node<'a>(&'a self, node: &GraphNode) -> &'a str {
        node.own_languages().unwrap_or(&self.tab)
    }

    /// The languages of the preset `tab` as the translation `node` takes them: from yours, or into
    /// yours where only what others say reaches it.
    pub fn languages_at(&self, node: &GraphNode, tab: &str) -> String {
        let reached = |source: TextSource| self.graph.translations_of(source, false).iter().any(|reached| reached.id == node.id);
        let others = reached(TextSource::Speaker) || reached(TextSource::Ocr);
        if others && !reached(TextSource::Mic) && !reached(TextSource::Chat) {
            let (yours, theirs) = self.sides_of(tab);
            return format!("{theirs} → {yours}");
        }
        self.languages_of(tab)
    }

    /// The language preset of what `source` says: of the translation it goes through, or the
    /// workflow's without one.
    pub fn preset_of(&self, source: TextSource) -> &str {
        self.graph.translation_of(source).map_or(&self.tab, |node| self.preset_of_node(node))
    }

    /// The custom translation instructions of what `source` says: the node's own override, or
    /// `None` to inherit the common `LLM_TRANSLATION_INSTRUCTIONS`.
    pub fn translation_instructions_of(&self, source: TextSource) -> Option<&str> {
        self.graph.translation_of(source).and_then(GraphNode::own_translation_instructions)
    }

    /// Whether a translation holds a language preset of its own.
    pub fn has_node_presets(&self) -> bool {
        self.graph.nodes.iter().any(|node| node.own_languages().is_some())
    }

    /// The language presets that the sources of this workflow use, in their order. The workflow's
    /// own is one of them only where a source follows it.
    pub fn presets_in_use(&self) -> Vec<&'static str> {
        let mut used: Vec<&str> = TextSource::ALL.into_iter()
            .filter(|source| self.graph.nodes.iter().any(|node| node.kind == source.node_kind()))
            .map(|source| self.preset_of(source))
            .collect();
        used.extend(self.graph.plugin_routes().filter(|route| route.is_input())
            .filter_map(|route| self.graph.plugin_translation(route.node()))
            .map(|node| self.preset_of_node(node)));
        if used.is_empty() {
            used.push(&self.tab);
        }
        TABS.into_iter().filter(|tab| used.contains(tab)).collect()
    }

    /// The node in use in place of `id`, where that makes a difference
    /// ([`FreeGraph::used_instead`]). A translation and a recognition give way to another one of
    /// the same source.
    pub fn used_instead(&self, id: &str) -> Option<&GraphNode> {
        let node = self.graph.nodes.iter().find(|node| node.id == id)?;
        if node.kind == "core.translate" {
            return self.graph.others_instead(id, TRANSLATION_KINDS).into_iter().find(|used| {
                self.preset_of_node(used) != self.preset_of_node(node)
                    || used.own_translation_instructions() != node.own_translation_instructions()
            });
        }
        if is_recognition(&node.kind) {
            return self.graph.others_instead(id, RECOGNITION_KINDS).into_iter().find(|used| used.kind != node.kind);
        }
        self.graph.used_instead(id)
    }

    /// Bind input stages at the same time as devices and engine choices.
    pub(in crate::controller) fn runtime_values(&self) -> NodeValues {
        let mut values = self.node_values();
        let speech = self.graph.node_in_use(SPEECH);
        values.speech_inputs = Some([
            speech.map_or("off", |node| {
                let chat = self.graph.speech_input(TextSource::Chat.node_kind(), &node.id);
                if chat != "off" {
                    chat
                } else {
                    self.graph.keyboard_speech_stage(&node.id)
                }
            }),
            speech.map_or("off", |node| {
                self.graph.speech_input(TextSource::Mic.node_kind(), &node.id)
            }),
        ]);
        values
    }

    /// What this workflow's nodes say for the runtime.
    pub fn node_values(&self) -> NodeValues {
        let of = |kind: &str| self.graph.node_in_use(kind);
        let (conversion, speech) = (of("core.rvc"), of(SPEECH));
        let heard = |source: TextSource| self.graph.recognition_of(source).and_then(GraphNode::own_engine);
        NodeValues {
            mic: of("core.mic").and_then(GraphNode::capture_choice),
            speaker: of("core.speaker").and_then(GraphNode::capture_choice),
            speaker_app: of("core.speaker").and_then(GraphNode::speaker_app),
            output: of("core.output").and_then(GraphNode::output_choice).map(|(id, _)| id.to_owned()),
            voice: speech.and_then(GraphNode::own_voice).map(str::to_owned),
            engine_voice: speech.and_then(GraphNode::own_engine_voice),
            pitch: conversion.and_then(GraphNode::own_pitch),
            index_rate: conversion.and_then(GraphNode::own_index_rate),
            protect: conversion.and_then(GraphNode::own_protect),
            filter_radius: conversion.and_then(GraphNode::own_filter_radius),
            rms_mix_rate: conversion.and_then(GraphNode::own_rms_mix_rate),
            recognition: [heard(TextSource::Mic), heard(TextSource::Speaker)],
            speech: speech.and_then(GraphNode::own_engine),
            speech_inputs: None,
        }
    }
}

impl NodeValues {
    /// Whether a node recognizes, and whether one reads aloud, with another engine than `settings`.
    pub fn other_engines(&self, settings: &SettingsEngines) -> (bool, bool) {
        let recognition = settings.recognition.as_deref().unwrap_or(crate::languages::LOCAL_SPEECH_ENGINE);
        (self.recognition.iter().flatten().any(|engine| *engine != recognition), self.speech.is_some_and(|engine| engine != settings.speech))
    }

    /// The speech settings with the nodes' voice and output device over them. On the managed route
    /// (Linux) speech plays on the route itself, and the device waits.
    ///
    /// An engine reads with the node's voice of it. Without one, another engine than the common one
    /// reads with the voice last chosen for it, in `voices`.
    pub(crate) fn over_voice(&self, common: &VoiceSettings, voices: &EngineVoices) -> VoiceSettings {
        let mut settings = common.clone();
        // The saved modes only opt each source in. Wiring selects the stage, even on an
        // older workflow whose global preference used to disagree with the input wire.
        if let Some([chat, mic]) = self.speech_inputs {
            for (mode, stage) in [(&mut settings.mode, chat), (&mut settings.mic_mode, mic)] {
                if mode != "off" {
                    stage.clone_into(mode);
                }
            }
        }
        if let Some(engine) = self.speech {
            engine.clone_into(&mut settings.japanese_engine);
            let common_voice = engine == common.japanese_engine && !common.engine_voice_id.is_empty();
            if engine != SPEECHCPP && !common_voice {
                let voice = voices.get(engine);
                let text = |field: fn(&EngineVoice) -> &String| voice.map(field).cloned().unwrap_or_default();
                settings.engine_voice_id = text(|voice| &voice.id);
                settings.engine_voice_speaker = text(|voice| &voice.speaker);
                settings.engine_voice_style = text(|voice| &voice.style);
            }
        }
        if let Some(voice) = &self.voice {
            if let Some(tag) = astarot_tts::onnx::language(voice) {
                let model = if tag == "ja" { "japanese" } else { "multilingual" };
                settings.language_voices.insert(tag.into(), astarot_tts::settings::LanguageVoice { model: model.into(), voice: voice.clone() });
            } else {
                if settings.language_voices.get("ja").is_some_and(|v| v.voice.starts_with("onnx:")) {
                    settings.language_voices.remove("ja");
                }
                settings.japanese_voice.clone_from(voice);
            }
        }
        if let Some((_, voice)) = self.engine_voice.as_ref().filter(|(engine, _)| *engine == settings.japanese_engine) {
            settings.engine_voice_id.clone_from(&voice.id);
            settings.engine_voice_speaker.clone_from(&voice.speaker);
            settings.engine_voice_style.clone_from(&voice.style);
        }
        if let Some(device) = self.output.as_ref().filter(|_| settings.routing != "managed") {
            settings.output_device.clone_from(device);
            // The user's own copy never plays into the device others hear.
            if !device.is_empty() && settings.monitor_device == *device {
                settings.monitor = "off".into();
            }
        }
        settings
    }

    /// The voice changer's settings with the node's pitch and blend over them.
    pub(crate) fn over_direct(&self, mut settings: DirectSettings) -> DirectSettings {
        if let Some(pitch) = self.pitch {
            settings.rvc_pitch = pitch.into();
        }
        if let Some(rate) = self.index_rate.and_then(Number::from_f64) {
            settings.rvc_index_rate = rate;
        }
        if let Some(x) = self.protect.and_then(Number::from_f64) { settings.rvc_protect = x; }
        if let Some(x) = self.filter_radius { settings.rvc_filter_radius = x; }
        if let Some(x) = self.rms_mix_rate.and_then(Number::from_f64) { settings.rvc_rms_mix_rate = x; }
        settings
    }

    /// The options of a converted start with the node's pitch and blend over them.
    pub(crate) fn over_start(&self, mut options: Value) -> Value {
        if let Some(options) = options.as_object_mut() {
            options.extend(self.pitch.map(|pitch| ("pitch".to_owned(), json!(pitch))));
            options.extend(self.index_rate.map(|rate| ("index_rate".to_owned(), json!(rate))));
            options.extend(self.protect.map(|x| ("protect".to_owned(), json!(x))));
            options.extend(self.filter_radius.map(|x| ("filter_radius".to_owned(), json!(x))));
            options.extend(self.rms_mix_rate.map(|x| ("rms_mix_rate".to_owned(), json!(x))));
        }
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RouteSwitches;
    use crate::controller::{Services, test_support::core};

    fn fixed(name: &str) -> Saved {
        Saved { host: "PipeWire".into(), name: name.into(), id: format!("pipewire:{name}"), auto: false }
    }

    fn node<'a>(graph: &'a mut FreeGraph, id: &str) -> &'a mut GraphNode {
        graph.nodes.iter_mut().find(|node| node.id == id).unwrap_or_else(|| panic!("no node {id}"))
    }

    fn canonical() -> FreeGraph {
        let on = crate::config::RouteSwitch { on: true, translate: true };
        let mut routes = RouteSwitches::default();
        for id in Project::ROUTE_IDS {
            *routes.get_mut(id).unwrap() = on;
        }
        FreeGraph::canonical(&routes, "1", [0; 4], &Default::default())
    }

    #[test]
    fn speech_follows_the_applied_wires_without_changing_the_saved_opt_ins() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Speech".into());
        plan.graph = canonical();
        let saved = VoiceSettings { mode: "translated".into(), mic_mode: "original".into(), ..Default::default() };
        let read = |p: &Project, common: &VoiceSettings| {
            let v = p.runtime_values().over_voice(common, &EngineVoices::default());
            (v.mode, v.mic_mode)
        };
        plan.graph.disconnect_edge("in.chat", "text", "tx.send", "text").unwrap();
        plan.graph.connect_ports("in.chat", "text", "tts.self", "text").unwrap();
        plan.sync_runtime_from_graph();
        let plan = core.save_project(plan).unwrap();
        assert_eq!(read(&plan, &saved), ("original".into(), "translated".into()));
        assert_eq!(read(&plan, &VoiceSettings::default()), ("off".into(), "off".into()));
        let mut graph = plan.graph;
        graph.connect_ports("in.chat", "text", "tx.send", "text").unwrap();
        assert_eq!(graph.speech_input("core.chat", "tts.self"), "off", "both stages arrive");
        graph.disconnect_edge("in.chat", "text", "tx.send", "text").unwrap();
        graph.disconnect_edge("in.chat", "text", "tts.self", "text").unwrap();
        assert_eq!(graph.speech_input("core.chat", "tts.self"), "off");
        node(&mut graph, "tx.send").settings.insert("translate".into(), json!(false));
        assert_eq!(graph.speech_input("core.mic", "tts.self"), "original");
    }

    #[test]
    fn template_speech_inputs_start_off_and_follow_only_their_own_branch() {
        use super::super::free_graph::WorkflowTemplate;
        for template in WorkflowTemplate::ALL {
            let mut graph = template.build_graph("1");
            let Some(id) = graph.nodes.iter().find(|n| SPEECH_KINDS.contains(&n.kind.as_str())).map(|n| n.id.clone()) else {
                assert!(!matches!(template, WorkflowTemplate::Streaming | WorkflowTemplate::CaptionAndSpeech));
                continue;
            };
            let inputs = |g: &FreeGraph| ["core.chat", "core.mic"].map(|source| g.speech_input(source, &id));
            assert_eq!(inputs(&graph), ["off", "off"]);
            for node in &mut graph.nodes {
                node.settings.insert("enabled".into(), json!(true));
            }
            let expected = match template {
                WorkflowTemplate::Streaming => ["original", "off"],
                WorkflowTemplate::CaptionAndSpeech => ["off", "translated"],
                _ => panic!("unexpected speech template"),
            };
            assert_eq!(inputs(&graph), expected);
        }
    }

    #[test]
    fn a_node_takes_only_the_settings_of_its_kind_within_their_limits() {
        let mut graph = canonical();
        assert!(graph.nodes.iter().all(|node| !node.has_own()), "a new workflow follows the common settings");
        let automatic = Saved { auto: true, ..Saved::default() };
        for value in [NodeValue::Capture(fixed("desk")), NodeValue::Capture(automatic.clone())] {
            let NodeValue::Capture(saved) = &value else { unreachable!() };
            let mic = node(&mut graph, "in.mic");
            assert!(mic.set_own(&value) && mic.has_own());
            assert_eq!(mic.capture_choice().as_ref(), Some(saved));
            assert!(!mic.set_own(&value), "the same value again changes nothing");
        }
        assert!(node(&mut graph, "in.mic").clear_own());
        assert!(!node(&mut graph, "in.mic").has_own() && !node(&mut graph, "in.mic").clear_own());

        for (id, value) in [
            ("in.mic", NodeValue::Pitch(3)),
            ("in.mic", NodeValue::Output { id: "a".into(), name: "A".into() }),
            ("in.mic", NodeValue::Capture(Saved { id: "a\nb".into(), ..fixed("desk") })),
            ("in.mic", NodeValue::Languages("2".into())),
            ("tx.send", NodeValue::Languages("4".into())),
            ("tx.send", NodeValue::Languages(String::new())),
            ("out.audio", NodeValue::Capture(fixed("desk"))),
            ("out.audio", NodeValue::Output { id: "x".repeat(513), name: String::new() }),
            ("tts.self", NodeValue::Voice("x".repeat(129))),
            ("tts.self", NodeValue::Voice(" ".into())),
            ("rvc.self", NodeValue::Voice("aoi".into())),
            ("rvc.self", NodeValue::Pitch(25)),
            ("rvc.self", NodeValue::IndexRate(1.01)),
            ("rvc.self", NodeValue::IndexRate(f64::NAN)),
            ("out.caption", NodeValue::Pitch(0)),
        ] {
            let before = node(&mut graph, id).clone();
            assert!(!node(&mut graph, id).set_own(&value), "{id} {value:?}");
            assert_eq!(*node(&mut graph, id), before, "{id} {value:?}");
        }
        let rvc = node(&mut graph, "rvc.self");
        assert!(rvc.set_own(&NodeValue::Pitch(-24)) && rvc.set_own(&NodeValue::IndexRate(1.0)));
        assert_eq!((rvc.own_pitch(), rvc.own_index_rate()), (Some(-24), Some(1.0)));
        // What a file holds out of the limits counts as none.
        for broken in [json!(25), json!("3"), json!(1.5), Value::Null] {
            rvc.settings.insert(PITCH.into(), broken.clone());
            assert_eq!(rvc.own_pitch(), None, "{broken}");
        }
        for broken in [json!("desk"), json!({}), json!({ "auto": "yes" }), json!({ "auto": false, "id": 3, "name": "desk" }), json!({ "auto": false, "name": "desk" })] {
            node(&mut graph, "in.mic").settings.insert(DEVICE.into(), broken.clone());
            assert_eq!(node(&mut graph, "in.mic").capture_choice(), None, "{broken}");
        }
    }

    #[test]
    fn a_source_takes_the_preset_of_the_translation_it_goes_through() {
        use TextSource::*;
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Two languages".into());
        let presets = |plan: &Project| TextSource::ALL.map(|source| plan.preset_of(source).to_owned());
        assert_eq!((presets(&plan), plan.presets_in_use()), (["1", "1", "1", "1"].map(String::from), vec!["1"]));
        assert!(node(&mut plan.graph, "tx.receive").set_own(&NodeValue::Languages("2".into())));
        assert_eq!((presets(&plan), plan.presets_in_use()), (["1", "1", "2", "2"].map(String::from), vec!["1", "2"]));
        assert_eq!(plan.languages(), ["1", "2"].map(|tab| plan.languages_of(tab)).join(" / "));
        // A translation of what others say goes the other way.
        let at = |plan: &Project, id: &str| plan.languages_at(plan.graph.nodes.iter().find(|node| node.id == id).unwrap(), "2");
        assert_eq!(["tx.send", "tx.receive"].map(|id| at(&plan, id)), ["Japanese → English", "English → Japanese"]);
        // The workflow's preset moves the translations without one of their own.
        plan.tab = "3".into();
        plan.sync_graph();
        assert_eq!((presets(&plan), plan.presets_in_use()), (["3", "3", "2", "2"].map(String::from), vec!["2", "3"]));
        assert!(plan.is_runtime_in_sync_with_graph());
        // A route that is off keeps the languages of its translation.
        plan.routes.get_mut("speaker_caption").unwrap().on = false;
        plan.routes.get_mut("ocr_caption").unwrap().on = false;
        plan.sync_graph();
        assert!(!plan.graph.node_is_enabled_in_graph("tx.receive"));
        assert_eq!(plan.preset_of(Speaker), "2");
        for broken in [json!("4"), json!(2), Value::Null] {
            node(&mut plan.graph, "tx.receive").settings.insert(LANGUAGES.into(), broken.clone());
            assert_eq!(plan.preset_of(Speaker), "3", "{broken}");
        }
        // A source without a translation follows the workflow, and one that is not there uses none.
        let mut captions = Project { graph: FreeGraph::default(), ..plan };
        let ids = ["core.mic", "core.asr", "core.caption"].map(|kind| captions.graph.add_node(kind, [0, 0]).unwrap());
        captions.graph.connect_ports(&ids[0], "audio", &ids[1], "audio").unwrap();
        captions.graph.connect_ports(&ids[1], "text", &ids[2], "text").unwrap();
        assert_eq!((captions.preset_of(Mic), captions.presets_in_use()), ("3", vec!["3"]));
        captions.graph = FreeGraph::default();
        assert_eq!(captions.presets_in_use(), ["3"]);
    }

    #[test]
    fn of_two_translations_of_a_source_the_wired_one_placed_first_is_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Two translations".into());
        node(&mut plan.graph, "out.chatbox").confirm_consent();
        plan.graph.set_node_enabled("out.chatbox", true).unwrap();
        let second = plan.graph.duplicate_node("tx.send", [40, 40]).unwrap();
        plan.graph.set_node_enabled(&second, true).unwrap();
        node(&mut plan.graph, &second).set_own(&NodeValue::Languages("2".into()));
        assert!(plan.used_instead(&second).is_none(), "nothing reaches it: its card says so");
        plan.graph.connect_ports("asr.mic", "text", &second, "text").unwrap();
        let instead = |plan: &Project, id: &str| plan.used_instead(id).map(|node| node.id.clone());
        assert_eq!((plan.preset_of(TextSource::Mic), instead(&plan, &second).as_deref()), ("1", Some("tx.send")));
        assert_eq!(instead(&plan, "tx.send"), None);
        assert_eq!(plan.languages_at(plan.graph.nodes.iter().find(|node| node.id == second).unwrap(), "1"), plan.languages_of("1"));
        // With the same languages it makes no difference which one is used.
        node(&mut plan.graph, &second).set_own(&NodeValue::Languages("1".into()));
        assert_eq!(instead(&plan, &second), None);
        // Typed chat goes through `second` too, and through no other: it is in use.
        node(&mut plan.graph, &second).set_own(&NodeValue::Languages("2".into()));
        plan.graph.connect_ports(&second, "text", "out.chatbox", "text").unwrap();
        plan.graph.disconnect_edge("in.chat", "text", "tx.send", "text").unwrap();
        plan.graph.connect_ports("in.chat", "text", &second, "text").unwrap();
        assert_eq!((plan.preset_of(TextSource::Chat), plan.preset_of(TextSource::Mic)), ("2", "1"));
        assert_eq!(instead(&plan, &second), None);
        // The first one goes nowhere: the microphone takes the second too.
        plan.graph.edges.retain(|edge| edge.from[0] != "tx.send");
        assert_eq!((plan.preset_of(TextSource::Mic), instead(&plan, "tx.send")), ("2", Some(second)));
    }

    #[test]
    fn of_two_nodes_of_a_kind_the_wired_one_placed_first_is_in_use() {
        let mut graph = canonical();
        let second = graph.duplicate_node("in.mic", [40, 40]).unwrap();
        node(&mut graph, "in.mic").set_own(&NodeValue::Capture(fixed("desk")));
        node(&mut graph, &second).set_own(&NodeValue::Capture(fixed("headset")));
        let used = |graph: &FreeGraph| graph.node_in_use("core.mic").map(|node| node.id.clone());
        // The copy starts turned off.
        assert_eq!(used(&graph).as_deref(), Some("in.mic"));
        assert!(graph.used_instead(&second).is_none(), "a node that is off explains itself");
        graph.set_node_enabled(&second, true).unwrap();
        assert_eq!(used(&graph).as_deref(), Some("in.mic"));
        assert_eq!(graph.used_instead(&second).map(|node| node.id.as_str()), Some("in.mic"));
        assert!(graph.used_instead("in.mic").is_none());
        // The first one is off: the runtime takes the second.
        graph.set_node_enabled("in.mic", false).unwrap();
        assert_eq!(used(&graph), Some(second.clone()));
        // On, and only the second is wired.
        graph.set_node_enabled("in.mic", true).unwrap();
        graph.edges.retain(|edge| edge.from[0] != "in.mic");
        let asr = graph.nodes.iter().find(|node| node.kind == "core.asr").unwrap().id.clone();
        graph.connect_ports(&second, "audio", &asr, "audio").unwrap();
        assert_eq!(used(&graph), Some(second.clone()));
        assert_eq!(graph.used_instead("in.mic").map(|node| node.id.clone()), Some(second.clone()));
        // With the same settings it makes no difference which one runs.
        node(&mut graph, "in.mic").set_own(&NodeValue::Capture(fixed("headset")));
        assert!(graph.used_instead("in.mic").is_none());
        graph.nodes.retain(|node| node.kind != "core.mic");
        assert_eq!(used(&graph), None);
    }

    #[test]
    fn the_values_come_back_from_the_file_and_an_older_file_follows_the_common_settings() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        core.config().write(crate::config::keys::SELECTED_TRANSCRIPTION_ENGINE, Some("SpeechCpp".into())).unwrap();
        let mut plan = core.default_project().duplicate("Two voices".into());
        let copy = plan.graph.duplicate_node("rvc.self", [40, 40]).unwrap();
        for (id, value) in [
            ("in.mic", NodeValue::Capture(fixed("desk"))),
            ("in.speaker", NodeValue::Capture(Saved { auto: true, ..Saved::default() })),
            ("tts.self", NodeValue::Voice("aoi".into())),
            ("rvc.self", NodeValue::Pitch(3)),
            ("rvc.self", NodeValue::IndexRate(0.5)),
            ("rvc.self", NodeValue::Protect(0.33)),
            ("rvc.self", NodeValue::FilterRadius(5)),
            ("rvc.self", NodeValue::RmsMixRate(0.75)),
            (copy.as_str(), NodeValue::Pitch(-5)),
            ("tx.receive", NodeValue::Languages("2".into())),
            ("out.audio", NodeValue::Output { id: "headphones".into(), name: "Headphones".into() }),
        ] {
            assert!(node(&mut plan.graph, id).set_own(&value), "{id} {value:?}");
        }
        let saved = core.save_project(plan.clone()).unwrap();
        let read = core.read_project(saved.id).unwrap();
        assert!(read.unresolved.is_empty());
        assert_eq!(read, saved);
        assert_eq!(read.node_values(), NodeValues {
            mic: Some(fixed("desk")),
            speaker: Some(Saved { auto: true, ..Saved::default() }),
            speaker_app: None,
            output: Some("headphones".into()),
            voice: Some("aoi".into()),
            engine_voice: None,
            pitch: Some(3),
            index_rate: Some(0.5),
            protect: Some(0.33),
            filter_radius: Some(5),
            rms_mix_rate: Some(0.75),
            recognition: [Some("SpeechCpp"); 2],
            speech: Some("speechcpp"),
            speech_inputs: None,
        });
        assert_eq!(read.graph.nodes.iter().find(|node| node.id == copy).unwrap().own_pitch(), Some(-5));
        // Device overrides stay in the node settings.
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(core.project_path(saved.id)).unwrap()).unwrap();
        assert_eq!(raw["schema"], 4);
        let stored = |id: &str| raw["nodes"].as_array().unwrap().iter().find(|node| node["id"] == id).unwrap()["settings"].clone();
        assert_eq!(stored("in.mic")["device"], json!({ "auto": false, "id": "pipewire:desk", "name": "desk", "host": "PipeWire" }));
        assert_eq!(stored("in.speaker")["device"], json!({ "auto": true }));
        assert_eq!((read.preset_of(TextSource::Speaker), read.preset_of(TextSource::Mic)), ("2", "1"));
        // The translation node can override the workflow preset.
        assert_eq!((stored("tx.receive")["languagePreset"].clone(), stored("tx.receive")["tab"].clone(), raw["defaults"]["tab"].clone()), (json!("2"), json!("1"), json!("1")));
        assert_eq!((stored("rvc.self")["pitch"].clone(), stored("rvc.self")["indexRate"].clone()), (json!(3), json!(0.5)));
        // A shared file leaves the devices and the names of this PC behind.
        let shared = read.share();
        assert!(!shared.to_string().contains("desk") && !shared.to_string().contains("headphones") && !shared.to_string().contains("aoi"));

        // Without values of their own the nodes still have the runtimes they were saved with.
        let mut older = core.default_project().duplicate("Older".into());
        older.graph.duplicate_node("rvc.self", [40, 40]).unwrap();
        let older = core.save_project(older).unwrap();
        let read = core.read_project(older.id).unwrap();
        assert!(read.unresolved.is_empty());
        assert_eq!(read.node_values(), NodeValues { recognition: [Some("SpeechCpp"); 2], speech: Some("speechcpp"), ..NodeValues::default() });
    }

    #[test]
    fn each_input_goes_through_the_recognition_wired_to_it() {
        let mut plan = Project { graph: canonical(), ..crate::controller::test_support::core_for(tempfile::tempdir().unwrap().path(), crate::config::Platform::Windows).default_project() };
        let of = |graph: &FreeGraph, source| graph.recognition_of(source).map(|node| node.id.clone());
        let asr = ["asr.mic", "asr.speaker"];
        assert_eq!((of(&plan.graph, TextSource::Mic), of(&plan.graph, TextSource::Speaker)), (Some(asr[0].into()), Some(asr[1].into())));
        assert_eq!(plan.node_values().recognition, [None; 2], "the engine of the settings");
        // A second recognition of the microphone: the one placed first hears it for both.
        let second = plan.graph.add_node("core.asr.deepgram", [0, 0]).unwrap();
        plan.graph.connect_ports("in.mic", "audio", &second, "audio").unwrap();
        plan.graph.connect_ports(&second, "text", "out.caption", "text").unwrap();
        plan.graph.set_node_enabled(&second, true).unwrap();
        for (id, kind) in [(asr[0], "core.asr.speechcpp"), (asr[1], "core.asr.groq")] {
            let node = node(&mut plan.graph, id);
            (node.kind, node.version) = (kind.into(), super::super::runtimes::OWN_RUNTIME);
        }
        assert_eq!(plan.node_values().recognition, [Some("SpeechCpp"), Some("Groq_Whisper")]);
        assert_eq!(plan.used_instead(&second).map(|node| node.id.as_str()), Some(asr[0]));
        assert!(asr.iter().all(|id| plan.used_instead(id).is_none()));
        // Of the same runtime it makes no difference which one hears.
        node(&mut plan.graph, &second).kind = "core.asr.speechcpp".into();
        assert!(plan.used_instead(&second).is_none());
        plan.graph.set_node_enabled(asr[0], false).unwrap();
        assert_eq!(of(&plan.graph, TextSource::Mic), Some(second));
    }

    #[test]
    fn a_speech_node_switches_only_its_local_language_assignment() {
        let common = VoiceSettings::read_fields(&json!({"language_voices":{
            "zh":{"model":"multilingual","voice":"onnx:suqing-zh-CN"},
            "ja":{"model":"japanese","voice":"onnx:k2-ja"}
        }})).unwrap();
        let select = |id: &str| NodeValues { voice: Some(id.into()), ..Default::default() }
            .over_voice(&common, &EngineVoices::default());
        let chinese = select("onnx:k2-zh-CN");
        assert_eq!(chinese.local_voice("zh"), Ok(Some("onnx:k2-zh-CN")));
        assert_eq!(chinese.local_voice("ja"), Ok(Some("onnx:k2-ja")));
        let ordinary = select("none");
        assert_eq!(ordinary.local_voice("ja"), Ok(None));
        assert_eq!(ordinary.local_voice("zh"), Ok(Some("onnx:suqing-zh-CN")));
    }

    #[test]
    fn a_node_of_another_engine_reads_with_the_voice_chosen_for_it() {
        let voice = |engine: &str, id: &str| VoiceSettings { japanese_engine: engine.into(), engine_voice_id: id.into(), engine_voice_speaker: format!("{engine} {id}"), ..VoiceSettings::default() };
        let mut voices = EngineVoices::default();
        assert!(voices.remember(&voice("voicevox", "3")) && !voices.remember(&voice("voicevox", "3")));
        assert!(!voices.remember(&voice("voicevox", "")) && !voices.remember(&voice(SPEECHCPP, "1")), "nothing to keep");
        let read = |engine: &'static str, common: &VoiceSettings| {
            let over = NodeValues { speech: Some(engine), ..NodeValues::default() }.over_voice(common, &voices);
            (over.japanese_engine, over.engine_voice_id, over.engine_voice_speaker)
        };
        let expected = |engine: &str, id: &str, name: &str| (engine.to_owned(), id.to_owned(), name.to_owned());
        assert_eq!(read("voicevox", &VoiceSettings::default()), expected("voicevox", "3", "voicevox 3"));
        assert_eq!(read("voicevox", &voice("voicevox", "8")), expected("voicevox", "8", "voicevox 8"), "the voice of the settings, of the same engine");
        assert_eq!(read("voicevox", &voice("voicevox", "")), expected("voicevox", "3", "voicevox 3"));
        assert_eq!(read("voicevox", &voice("aivis", "8")).1, "3", "never a voice of another engine");
        assert_eq!(read("coeiroink", &voice("aivis", "8")), expected("coeiroink", "", ""), "none is chosen yet");
        assert_eq!(read(SPEECHCPP, &voice("aivis", "8")).0, SPEECHCPP);
    }

    #[test]
    fn a_node_reads_with_its_own_voice_of_its_engine_alone() {
        let voice = |id: &str| EngineVoice { id: id.into(), speaker: "ずんだもん".into(), style: "ノーマル".into() };
        let mut plan = Project { graph: canonical(), ..core(tempfile::tempdir().unwrap().path(), Services::default()).default_project() };
        let set = |plan: &mut Project, kind: &str| {
            let speech = node(&mut plan.graph, "tts.self");
            (speech.kind, speech.version) = (kind.into(), super::super::runtimes::OWN_RUNTIME);
        };
        set(&mut plan, "core.tts.speechcpp");
        assert!(!node(&mut plan.graph, "tts.self").set_own(&NodeValue::EngineVoice(voice("3"))), "speech.cpp reads with a recording");
        set(&mut plan, "core.tts.voicevox_app");
        for id in ["", "a", "3\n"] {
            assert!(!node(&mut plan.graph, "tts.self").set_own(&NodeValue::EngineVoice(voice(id))), "{id:?}");
        }
        assert!(node(&mut plan.graph, "tts.self").set_own(&NodeValue::EngineVoice(voice("3"))));
        assert!(!node(&mut plan.graph, "tts.self").set_own(&NodeValue::EngineVoice(voice("3"))) && node(&mut plan.graph, "tts.self").has_own());
        let read = |plan: &Project, engine: &str| {
            let common = VoiceSettings { japanese_engine: engine.into(), engine_voice_id: "8".into(), engine_voice_speaker: "四国めたん".into(), ..VoiceSettings::default() };
            let over = plan.node_values().over_voice(&common, &EngineVoices::default());
            (over.japanese_engine, over.engine_voice_id, over.engine_voice_speaker)
        };
        let own = ("voicevox".to_owned(), "3".to_owned(), "ずんだもん".to_owned());
        assert_eq!([read(&plan, "voicevox"), read(&plan, "aivis")], [own.clone(), own]);

        // The node runs with another engine now: the voice is not of it, and its own is not known.
        set(&mut plan, "core.tts.aivis");
        assert!(!node(&mut plan.graph, "tts.self").has_own());
        assert_eq!(read(&plan, "aivis").1, "8", "the voice of the settings");
        assert_eq!(read(&plan, "voicevox").1, "", "none is chosen for this engine");
        // It is still the node's if the engine comes back, until the node follows the settings.
        set(&mut plan, "core.tts.voicevox_app");
        assert!(node(&mut plan.graph, "tts.self").clear_own());
        assert_eq!(read(&plan, "voicevox").1, "8");
    }

    #[test]
    fn the_nodes_values_go_over_the_common_settings_and_the_rest_stays() {
        let common = VoiceSettings {
            japanese_voice: "ryan".into(), output_device: "cable".into(), monitor: "on".into(), monitor_device: "headphones".into(), ..VoiceSettings::default()
        };
        assert_eq!(NodeValues::default().over_voice(&common, &EngineVoices::default()), common);
        let nodes = NodeValues { voice: Some("aoi".into()), output: Some("speakers".into()), pitch: Some(-3), ..NodeValues::default() };
        let over = nodes.over_voice(&common, &EngineVoices::default());
        assert_eq!((over.japanese_voice.as_str(), over.output_device.as_str(), over.monitor.as_str()), ("aoi", "speakers", "on"));
        // The user's own copy is not played into the device others hear.
        let nodes = NodeValues { output: Some("headphones".into()), ..nodes };
        assert_eq!(nodes.over_voice(&common, &EngineVoices::default()).monitor, "off");
        // On the managed route the device waits, as in the common settings.
        let managed = VoiceSettings { routing: "managed".into(), ..common.clone() };
        assert_eq!(nodes.over_voice(&managed, &EngineVoices::default()), VoiceSettings { japanese_voice: "aoi".into(), ..managed.clone() });

        let nodes = NodeValues { protect: Some(0.33), filter_radius: Some(3), rms_mix_rate: Some(0.75), ..nodes };
        let start = nodes.over_start(json!({ "engine": "rvc", "pitch": 5, "index_rate": 0.25 }));
        assert_eq!(start, json!({ "engine": "rvc", "pitch": -3, "index_rate": 0.25, "protect": 0.33, "filter_radius": 3, "rms_mix_rate": 0.75 }));
        let direct = nodes.over_direct(DirectSettings::default());
        assert_eq!((direct.rvc_protect.as_f64(), direct.rvc_filter_radius, direct.rvc_rms_mix_rate.as_f64()), (Some(0.33), 3, Some(0.75)));
        assert_eq!((direct.rvc_pitch.as_i64(), direct.rvc_index_rate), (Some(-3), DirectSettings::default().rvc_index_rate));
    }

    #[test]
    fn translation_instructions_inherit_override_validate_and_carry_in_shared_files() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Custom prompt".into());
        assert_eq!(plan.translation_instructions_of(TextSource::Mic), None);
        assert_eq!(plan.translation_instructions_of(TextSource::Chat), None);
        assert_eq!(plan.translation_instructions_of(TextSource::Speaker), None);

        // Non-translation nodes reject translation instructions.
        assert!(!node(&mut plan.graph, "in.mic").set_own(&NodeValue::TranslationInstructions("Casual".into())));
        // Over-length and control characters are rejected.
        let too_long = "a".repeat(crate::config::schema::LLM_INSTRUCTIONS_MAX_CHARS + 1);
        assert!(!node(&mut plan.graph, "tx.send").set_own(&NodeValue::TranslationInstructions(too_long)));
        assert!(!node(&mut plan.graph, "tx.send").set_own(&NodeValue::TranslationInstructions("line1\nline2".into())));
        assert!(!node(&mut plan.graph, "tx.send").has_own());

        // Setting an override applies only to sources routed through that node.
        assert!(node(&mut plan.graph, "tx.send").set_own(&NodeValue::TranslationInstructions("Use casual tone".into())));
        assert!(node(&mut plan.graph, "tx.send").has_own());
        assert_eq!(plan.translation_instructions_of(TextSource::Mic), Some("Use casual tone"));
        assert_eq!(plan.translation_instructions_of(TextSource::Chat), Some("Use casual tone"));
        assert_eq!(plan.translation_instructions_of(TextSource::Speaker), None);

        // Shared workflow files carry valid per-node translation instructions as non-secret strings.
        let shared = plan.share().to_string();
        assert!(shared.contains("translationInstructions"));
        assert!(shared.contains("Use casual tone"));

        // Clearing with empty/whitespace removes the override so the node inherits common settings
        // and no longer writes translationInstructions to shared files.
        assert!(node(&mut plan.graph, "tx.send").set_own(&NodeValue::TranslationInstructions("   ".into())));
        assert!(!node(&mut plan.graph, "tx.send").has_own());
        assert_eq!(plan.translation_instructions_of(TextSource::Mic), None);
        assert!(!plan.share().to_string().contains("translationInstructions"));
        assert!(!node(&mut plan.graph, "tx.send").set_own(&NodeValue::TranslationInstructions(String::new())));
    }

    #[test]
    fn speaker_app_persists_validates_stays_local_and_warns_across_duplicate_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut plan = core.default_project().duplicate("Per-app speaker".into());
        let vrchat = SpeakerApp::new("VRChat.exe", "VRChat").unwrap();
        let firefox = SpeakerApp::new("firefox", "Firefox").unwrap();

        // Only core.speaker accepts SpeakerApp.
        assert!(!node(&mut plan.graph, "in.mic").set_own(&NodeValue::SpeakerApp(Some(vrchat.clone()))));
        assert!(!node(&mut plan.graph, "in.mic").set_own(&NodeValue::SpeakerApp(None)));
        // Invalid app names are rejected.
        let bad = SpeakerApp { executable: "bad\napp.exe".into(), label: "Bad".into() };
        assert!(!node(&mut plan.graph, "in.speaker").set_own(&NodeValue::SpeakerApp(Some(bad))));
        assert_eq!(plan.node_values().speaker_app, None);

        // Setting SpeakerApp on core.speaker persists in the workflow and does not leak into shared files.
        assert!(node(&mut plan.graph, "in.speaker").set_own(&NodeValue::SpeakerApp(Some(vrchat.clone()))));
        assert!(!node(&mut plan.graph, "in.speaker").set_own(&NodeValue::SpeakerApp(Some(vrchat.clone()))));
        assert!(node(&mut plan.graph, "in.speaker").has_own());
        assert_eq!(plan.node_values().speaker_app.as_ref(), Some(&vrchat));

        let saved = core.save_project(plan.clone()).unwrap();
        let read = core.read_project(saved.id).unwrap();
        assert_eq!(read.node_values().speaker_app.as_ref(), Some(&vrchat));
        let shared = read.share().to_string();
        assert!(!shared.contains("VRChat.exe"), "local executable must stay out of shared workflows");

        // Two enabled core.speaker nodes targeting different apps trigger used_instead warning.
        let mut multi = read;
        let second = multi.graph.duplicate_node("in.speaker", [40, 40]).unwrap();
        multi.graph.set_node_enabled(&second, true).unwrap();
        assert!(node(&mut multi.graph, &second).set_own(&NodeValue::SpeakerApp(Some(firefox))));
        assert_eq!(multi.used_instead(&second).map(|n| n.id.as_str()), Some("in.speaker"));

        // Clearing SpeakerApp returns the node to device mode without removing device choice.
        assert!(node(&mut multi.graph, "in.speaker").set_own(&NodeValue::Capture(fixed("headphones"))));
        assert!(node(&mut multi.graph, "in.speaker").set_own(&NodeValue::SpeakerApp(None)));
        assert_eq!(multi.node_values().speaker_app, None);
        assert_eq!(multi.node_values().speaker, Some(fixed("headphones")));
        assert!(!node(&mut multi.graph, "in.speaker").set_own(&NodeValue::SpeakerApp(None)));
    }
}
