//! Free-placement node graph schema (schema 3) for ASTAROT conversion plans.
//!
//! Each saved plan stores explicit node coordinates (`xy`), typed ports, directed edges,
//! dependency declarations (`requires`) and workflow defaults. The graph determines
//! which routes and file outputs are active.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use astarot_speech_server::Profile;
use astarot_tts::settings::Platform as TtsPlatform;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{Config, EngineVoices, Platform as CorePlatform, RouteSwitches};

use super::{files, runtimes};

/// Schema version for free-placement graph plans.
pub const FREE_GRAPH_SCHEMA: u64 = 3;

/// Built-in text flow-control and shaping utility node kinds.
pub const RATE_LIMIT_KIND: &str = "core.rate_limit";
pub const DEBOUNCE_KIND: &str = "core.debounce";
pub const TEXT_REPLACE_KIND: &str = "core.text_replace";
pub const TEXT_TEMPLATE_KIND: &str = "core.text_template";
pub const TEXT_SPLIT_KIND: &str = "core.text_split";
pub const PHRASE_SOURCE_KIND: &str = "core.phrase_source";
pub const SLEEP_KIND: &str = "core.sleep";
pub const COUNTER_KIND: &str = "core.counter";
pub const TOGGLE_GATE_KIND: &str = "core.toggle_gate";
pub const SWITCH_KIND: &str = "core.switch";
pub const LANGUAGE_DETECT_KIND: &str = "core.language_detect";
pub const RANDOM_CHOICE_KIND: &str = "core.random_choice";
pub const TRIGGER_HOTKEY_KIND: &str = "core.trigger.hotkey";
pub const TRIGGER_INTERVAL_KIND: &str = "core.trigger.interval";
pub const TRIGGER_AUDIO_LEVEL_KIND: &str = "core.trigger.audio_level";
pub const CAPTION_DELAY_KIND: &str = "core.caption_delay";
pub const AUDIO_GAIN_KIND: &str = "core.audio_gain";
pub const AUDIO_DELAY_KIND: &str = "core.audio_delay";
pub const AUDIO_MIXER_KIND: &str = "core.audio_mixer";
pub const SCREEN_REGION_KIND: &str = "core.screen_region";
pub const FOCUSED_TEXT_INPUT_KIND: &str = "core.focused_text_input";
pub const TRIMASEL_INPUT_KIND: &str = "core.trimasel_input";
pub const FILE_APPEND_KIND: &str = "core.file_append";
pub const OSC_SEND_KIND: &str = "core.osc_send";

/// Whether `kind` is a built-in in-process text flow-control / shaping utility node.
pub fn is_text_utility_kind(kind: &str) -> bool {
    matches!(
        kind,
        RATE_LIMIT_KIND
            | DEBOUNCE_KIND
            | TEXT_REPLACE_KIND
            | TEXT_TEMPLATE_KIND
            | TEXT_SPLIT_KIND
            | SLEEP_KIND
            | COUNTER_KIND
            | TOGGLE_GATE_KIND
            | SWITCH_KIND
            | LANGUAGE_DETECT_KIND
            | RANDOM_CHOICE_KIND
            | CAPTION_DELAY_KIND
    )
}

/// Built-in node kinds recognized by this version. Any other `kind` (including third-party
/// `external.*` declarations outside the built-in plugin node) marks a plan unresolved
/// and keeps the original file read-only.
pub const KNOWN_NODE_KINDS: &[&str] = &[
    "core.mic",
    "core.chat",
    "core.speaker",
    "core.ocr",
    PHRASE_SOURCE_KIND,
    SCREEN_REGION_KIND,
    TRIGGER_HOTKEY_KIND,
    TRIGGER_INTERVAL_KIND,
    TRIGGER_AUDIO_LEVEL_KIND,
    // Without a runtime, as versions before the split wrote it.
    "core.asr",
    "core.asr.speechcpp",
    "core.asr.groq",
    "core.asr.openai",
    "core.asr.deepgram",
    "core.asr.custom",
    "core.translate",
    "core.glossary",
    RATE_LIMIT_KIND,
    DEBOUNCE_KIND,
    TEXT_REPLACE_KIND,
    TEXT_TEMPLATE_KIND,
    TEXT_SPLIT_KIND,
    SLEEP_KIND,
    COUNTER_KIND,
    TOGGLE_GATE_KIND,
    SWITCH_KIND,
    LANGUAGE_DETECT_KIND,
    RANDOM_CHOICE_KIND,
    CAPTION_DELAY_KIND,
    AUDIO_GAIN_KIND,
    AUDIO_DELAY_KIND,
    AUDIO_MIXER_KIND,
    "core.talk_ai",
    // The same. The two names chose nothing.
    "core.tts",
    "core.tts.irodori",
    "core.tts.voicevox",
    "core.tts.speechcpp",
    "core.tts.irodori_cpu",
    "core.tts.voicevox_core",
    "core.tts.voicevox_app",
    "core.tts.coeiroink",
    "core.tts.aivis",
    "core.tts.sharevox",
    "core.rvc",
    "core.chatbox",
    TRIMASEL_INPUT_KIND,
    FOCUSED_TEXT_INPUT_KIND,
    "core.caption",
    "core.output",
    "core.speaker_output",
    "core.file.txt",
    "core.file.srt",
    "core.file.translated_srt",
    "core.file.wav",
    FILE_APPEND_KIND,
    OSC_SEND_KIND,
    "core.avatar_link",
    "core.plugin",
];

/// The catalog node kinds offered in the Add Node dialog, ordered by category. A recognition or a
/// text to speech is offered by its runtime ([`super::runtimes`]).
pub const ADDABLE_NODE_KINDS: &[&str] = &[
    // Input
    "core.mic",
    "core.speaker",
    "core.chat",
    PHRASE_SOURCE_KIND,
    SCREEN_REGION_KIND,
    TRIMASEL_INPUT_KIND,
    FOCUSED_TEXT_INPUT_KIND,
    // Recognize & Transform
    "core.asr.speechcpp",
    "core.asr.groq",
    "core.asr.openai",
    "core.asr.deepgram",
    "core.asr.custom",
    "core.translate",
    "core.glossary",
    "core.rvc",
    "core.talk_ai",
    TEXT_REPLACE_KIND,
    TEXT_TEMPLATE_KIND,
    TEXT_SPLIT_KIND,
    AUDIO_GAIN_KIND,
    AUDIO_DELAY_KIND,
    AUDIO_MIXER_KIND,
    // Speech (TTS)
    "core.tts.speechcpp",
    "core.tts.irodori_cpu",
    "core.tts.voicevox_core",
    "core.tts.voicevox_app",
    "core.tts.coeiroink",
    "core.tts.aivis",
    "core.tts.sharevox",
    // Output
    "core.caption",
    "core.chatbox",
    "core.output",
    "core.speaker_output",
    "core.file.srt",
    FILE_APPEND_KIND,
    OSC_SEND_KIND,
    // Triggers & Control
    TRIGGER_HOTKEY_KIND,
    TRIGGER_INTERVAL_KIND,
    TRIGGER_AUDIO_LEVEL_KIND,
    RATE_LIMIT_KIND,
    DEBOUNCE_KIND,
    SLEEP_KIND,
    COUNTER_KIND,
    TOGGLE_GATE_KIND,
    SWITCH_KIND,
    LANGUAGE_DETECT_KIND,
    RANDOM_CHOICE_KIND,
    CAPTION_DELAY_KIND,
    // Extension
    "core.avatar_link",
    "core.plugin",
];

/// Palette category for the Add Node dialog (6 groups, 2-column grid).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeCategory {
    Input,
    RecognizeTransform,
    Speech,
    Output,
    Utility,
    Extension,
}

impl NodeCategory {
    pub const ALL: [Self; 6] = [
        Self::Input,
        Self::RecognizeTransform,
        Self::Speech,
        Self::Output,
        Self::Utility,
        Self::Extension,
    ];
}

/// Returns the UI category for a built-in node `kind`.
pub fn category_for_kind(kind: &str) -> NodeCategory {
    match runtimes::feature_of(kind) {
        "core.mic"
        | "core.speaker"
        | "core.chat"
        | "core.ocr"
        | PHRASE_SOURCE_KIND
        | SCREEN_REGION_KIND
        | TRIMASEL_INPUT_KIND | FOCUSED_TEXT_INPUT_KIND => NodeCategory::Input,
        runtimes::RECOGNITION
        | "core.translate"
        | "core.glossary"
        | "core.rvc"
        | "core.talk_ai"
        | TEXT_REPLACE_KIND
        | TEXT_TEMPLATE_KIND
        | TEXT_SPLIT_KIND
        | AUDIO_GAIN_KIND
        | AUDIO_DELAY_KIND
        | AUDIO_MIXER_KIND => NodeCategory::RecognizeTransform,
        runtimes::SPEECH => NodeCategory::Speech,
        "core.caption"
        | "core.chatbox"
        | "core.output"
        | "core.speaker_output"
        | "core.file.txt"
        | "core.file.srt"
        | "core.file.translated_srt"
        | "core.file.wav"
        | FILE_APPEND_KIND
        | OSC_SEND_KIND => NodeCategory::Output,
        TRIGGER_HOTKEY_KIND
        | TRIGGER_INTERVAL_KIND
        | TRIGGER_AUDIO_LEVEL_KIND
        | RATE_LIMIT_KIND
        | DEBOUNCE_KIND
        | SLEEP_KIND
        | COUNTER_KIND
        | TOGGLE_GATE_KIND
        | SWITCH_KIND
        | LANGUAGE_DETECT_KIND
        | RANDOM_CHOICE_KIND
        | CAPTION_DELAY_KIND => NodeCategory::Utility,
        _ => NodeCategory::Extension,
    }
}

/// Data type carried by a node port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortKind {
    Audio,
    Text,
    Event,
    Image,
}

/// How many incoming edges a port accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortCardinality {
    Single,
    Multi,
}

/// Static port declaration for a built-in node kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortSpec {
    pub id: &'static str,
    pub kind: PortKind,
    pub cardinality: PortCardinality,
}

impl PortSpec {
    pub const fn single(id: &'static str, kind: PortKind) -> Self {
        Self { id, kind, cardinality: PortCardinality::Single }
    }

    pub const fn multi(id: &'static str, kind: PortKind) -> Self {
        Self { id, kind, cardinality: PortCardinality::Multi }
    }

    /// Whether this input port accepts multiple simultaneous incoming wires.
    pub const fn allows_multiple_inputs(self) -> bool {
        matches!(self.cardinality, PortCardinality::Multi)
    }
}

/// Snapshot of real ASTAROT settings read from [`Config`] so node cards display live
/// configured values without fabricating placeholder figures.
///
/// This struct is runtime-only (never serialized to plan files and ignored by `Project::eq`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeConfigSummary {
    pub populated: bool,
    pub mic_device: String,
    pub auto_mic_select: bool,
    pub speaker_device: String,
    pub auto_speaker_select: bool,
    pub quick_chat_hotkey: Option<String>,
    pub asr_model: String,
    pub asr_device: String,
    /// True when Listening runs on its own dedicated `AsrListening` model/server rather than sharing `Profile::Asr`.
    pub asr_listening_apart: bool,
    /// The model named for a speech.cpp server the user runs, which recognizes in place of the
    /// app's own.
    pub asr_external: Option<String>,
    /// The model of each recognition service whose key is saved, by the engine's id. It is empty
    /// until one is chosen.
    pub recognition_services: BTreeMap<String, String>,
    /// Whether the recognition services run on this system.
    pub services_run: bool,
    /// Whether `irodori-cpu` runs on this system (Linux only, ADR-031).
    pub irodori_cpu_runs: bool,
    pub vocabulary_builtin: bool,
    pub vocabulary_builtin_count: usize,
    pub vocabulary_user_count: usize,
    pub rvc_pitch: i64,
    pub rvc_device: String,
    pub rvc_model: String,
    pub talk_ai_provider: String,
    pub talk_ai_avatar_model: String,
    pub talk_ai_proxy_notice_ack: i64,
    /// The voice of each speech engine but speech.cpp.
    pub voices: EngineVoices,
    pub voicevox_device: String,
    pub tts_model: String,
    pub tts_device: String,
    /// A speech.cpp server the user runs reads Japanese in place of the app's own.
    pub tts_external: bool,
    pub caption_vr: bool,
    pub caption_desktop: bool,
    pub caption_multiline: bool,
    pub osc_port: i64,
    pub osc_query: bool,
    pub avatar_link: bool,
    pub chatbox_confirm: bool,
    pub chatbox_filter_words: usize,
    pub virtual_mic_device: String,
    pub voice_routing: String,
    pub speaker_output_device: String,
    pub srt_log_dir: Option<String>,
    pub safe_mode: bool,
    pub resource_budget_deduction_gib: i64,
}

impl NodeConfigSummary {
    /// Captures real configured values from `config` for every node kind.
    pub fn from_config(config: &Config) -> Self {
        let audio = config.audio();
        let hotkeys = config.hotkeys();
        let transcription = config.transcription();
        let speech_servers = config.speech_servers();
        let voice = config.voice();
        let talk_ai = config.talk_ai();
        let overlay = config.overlay();
        let adapters = config.adapters();
        let messages = config.messages();
        let app = config.app();

        let asr_profile = speech_servers.settings.profile(Profile::Asr);
        let tts_profile = speech_servers.settings.profile(Profile::Japanese);
        let quick_chat_hotkey = hotkeys
            .hotkeys
            .get("open_quick_chat")
            .and_then(|entry| match entry {
                crate::config::HotkeyEntry::Keys(keys) => {
                    let parts: Vec<&str> = keys.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                    (!parts.is_empty()).then(|| parts.join("+"))
                }
                crate::config::HotkeyEntry::Other(val) => val
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                crate::config::HotkeyEntry::Unbound => None,
            });

        let builtin_total = astarot_transcription::speechcpp::vrchat_terms().len();
        let builtin_active = if transcription.realtime.vocabulary.builtin {
            builtin_total.saturating_sub(transcription.realtime.vocabulary.removed.len())
        } else {
            0
        };

        let tts_platform = match config.environment().platform {
            CorePlatform::Windows => TtsPlatform::Windows,
            CorePlatform::Linux => TtsPlatform::Other,
        };
        let voicevox_device = match voice.speech.voicevox_device_on(tts_platform) {
            astarot_tts::settings::Device::Gpu => "GPU",
            astarot_tts::settings::Device::Cpu => "CPU",
        }
        .to_owned();

        let recognition_services = super::runtimes::RUNTIMES
            .iter()
            .filter(|runtime| runtime.feature == super::runtimes::RECOGNITION)
            .filter(|runtime| transcription.auth_keys.has(runtime.engine))
            .filter(|runtime| runtime.engine != "Custom_Whisper" || !transcription.custom_url.is_empty())
            .map(|runtime| {
                let model = crate::controller::transcription::model_keys(runtime.engine).and_then(|(_, chosen)| config.read(chosen));
                (runtime.engine.to_owned(), model.unwrap_or_default())
            })
            .collect();
        Self {
            populated: true,
            mic_device: audio.mic_device,
            auto_mic_select: audio.auto_mic_select,
            speaker_device: audio.speaker_device,
            auto_speaker_select: audio.auto_speaker_select,
            quick_chat_hotkey,
            asr_model: asr_profile.model.clone(),
            asr_device: asr_profile.device.clone(),
            asr_listening_apart: asr_profile.listening_apart(),
            asr_external: (!transcription.realtime.bundled()).then_some(transcription.realtime.model),
            recognition_services,
            services_run: config.environment().platform == CorePlatform::Windows,
            irodori_cpu_runs: config.environment().platform == CorePlatform::Linux,
            vocabulary_builtin: transcription.realtime.vocabulary.builtin,
            vocabulary_builtin_count: builtin_active,
            vocabulary_user_count: transcription.realtime.vocabulary.terms.len(),
            rvc_pitch: voice.direct.rvc_pitch.as_i64().unwrap_or(0),
            rvc_device: voice.direct.rvc_device,
            rvc_model: voice.direct.rvc_model,
            talk_ai_provider: talk_ai.provider,
            talk_ai_avatar_model: talk_ai.avatar_model,
            talk_ai_proxy_notice_ack: talk_ai.proxy_notice_ack,
            voices: EngineVoices::of(config),
            voicevox_device,
            tts_model: tts_profile.model.clone(),
            tts_device: tts_profile.device.clone(),
            tts_external: voice.speech.japanese_server == "external",
            caption_vr: overlay.small_log || overlay.large_log,
            caption_desktop: overlay.desktop,
            caption_multiline: overlay.large_log,
            osc_port: adapters.osc_port,
            osc_query: adapters.osc_query,
            avatar_link: config.experimental().features.is_on(crate::controller::avatar::FEATURE_ID),
            chatbox_confirm: transcription.mic_confirm_before_send,
            chatbox_filter_words: transcription.mic_word_filter.len(),
            virtual_mic_device: voice.speech.output_device,
            voice_routing: voice.speech.routing,
            speaker_output_device: voice.speech.monitor_device,
            srt_log_dir: messages.log_directory,
            safe_mode: app.safe_mode,
            resource_budget_deduction_gib: app.resource_budget_deduction_gib,
        }
    }
}

/// A single node on the free-placement canvas. Two nodes compare as [`super::runtimes`] says.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub kind: String,
    pub version: u32,
    /// Logical canvas coordinates `[x, y]`.
    pub xy: [i32; 2],
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
}

impl GraphNode {
    pub const DEFAULT_WIDTH: i32 = 284;
    pub const MIN_WIDTH: i32 = 220;
    pub const MAX_WIDTH: i32 = 720;

    /// Keep optional layout metadata in the extensible map. Older schema 3 readers
    /// reject unknown top-level fields but preserve additional settings.
    pub fn card_width(&self) -> i32 {
        self.settings.get("cardWidth").and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok()).unwrap_or(Self::DEFAULT_WIDTH)
            .clamp(Self::MIN_WIDTH, Self::MAX_WIDTH)
    }

    pub fn set_card_width(&mut self, width: i32) {
        let width = width.clamp(Self::MIN_WIDTH, Self::MAX_WIDTH);
        if width == Self::DEFAULT_WIDTH {
            self.settings.remove("cardWidth");
        } else {
            self.settings.insert("cardWidth".into(), json!(width));
        }
    }


    /// The longest name of a node, in characters.
    const NAME_CHARS: usize = 64;

    /// Whether [`FreeGraph::rename_node`] can give a node this name.
    pub(super) fn takes_name(name: &str) -> bool {
        !name.trim().is_empty() && name.chars().count() <= Self::NAME_CHARS && !name.chars().any(char::is_control)
    }

    /// Custom user-assigned name if non-empty, otherwise `None` (caller falls back to kind name).
    pub fn custom_name(&self) -> Option<&str> {
        self.settings
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Explicit node-level on/off toggle stored in `settings["enabled"]`, if present.
    pub fn explicit_enabled(&self) -> Option<bool> {
        self.settings.get("enabled").and_then(Value::as_bool)
    }

    fn consent_version(&self) -> u64 {
        // Version 2 also covers sending workflow phrases from the avatar menu.
        if self.kind == "core.avatar_link" { 2 } else { 1 }
    }

    pub fn consent_confirmed(&self) -> bool {
        self.settings.get("consentConfirmed").and_then(Value::as_bool) == Some(true)
            && self.settings.get("consentVersion").and_then(Value::as_u64) == Some(self.consent_version())
            && self.kind != "core.plugin"
    }

    /// Only the confirmation dialog issues this record. A switch is not consent.
    pub fn confirm_consent(&mut self) {
        if matches!(
            self.kind.as_str(),
            "core.chatbox" | "core.talk_ai" | "core.avatar_link" | SCREEN_REGION_KIND | FILE_APPEND_KIND | OSC_SEND_KIND
        ) {
            self.settings.insert("consentVersion".into(), json!(self.consent_version()));
            self.settings.insert("consentConfirmed".into(), json!(true));
        }
    }

    /// Revokes explicit node consent and disables the node so a fresh confirmation is required
    /// before capturing or sending again (ADR-039).
    pub fn revoke_consent(&mut self) {
        self.settings.remove("consentConfirmed");
        self.settings.remove("consentVersion");
        self.settings.insert("enabled".into(), json!(false));
    }

    /// Whether this node has been flagged as a required safety guard that cannot be bypassed.
    pub fn is_required_guard(&self) -> bool {
        self.settings.get("requiredGuard").and_then(Value::as_bool) == Some(true)
            || self.settings.get("wordFilterGuard").and_then(Value::as_bool) == Some(true)
    }
}

/// A directed edge between `[nodeId, portId]` endpoints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GraphEdge {
    pub from: [String; 2],
    pub to: [String; 2],
    /// Whether the edge is currently active. Omitted when true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl GraphEdge {
    pub(crate) fn is_recording_upstream(&self) -> bool {
        matches!(
            (self.from[0].as_str(), self.to[0].as_str()),
            ("in.mic", "asr.mic")
                | ("asr.mic", "tx.send")
                | ("asr.mic", "tx.mic")
                | ("asr.mic", "tts.self")
                | ("tx.send", "tts.self")
                | ("tx.mic", "tts.self")
                | ("in.chat", "tx.send")
                | ("in.chat", "tx.chat")
                | ("in.chat", "tts.self")
                | ("tx.chat", "tts.self")
                | ("in.speaker", "asr.speaker")
                | ("asr.speaker", "tx.receive")
                | ("asr.speaker", "tx.speaker")
                | ("in.ocr", "tx.receive")
                | ("in.ocr", "tx.ocr")
        )
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }
}

/// External model dependency declared by a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelRequirement {
    #[serde(rename = "ref")]
    pub reference: String,
    pub catalog_id: String,
    pub version: String,
}

/// External plugin dependency declared by a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PluginRequirement {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub protocol_major: u32,
}

/// Model and plugin requirements recorded in a plan document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GraphRequires {
    #[serde(default)]
    pub models: Vec<ModelRequirement>,
    #[serde(default)]
    pub plugins: Vec<PluginRequirement>,
}

/// Template provenance recorded in a schema 3 plan (`templateOrigin: { id, version }`).
///
/// Records which bundled template and version a workflow was created from so future
/// template updates can offer a diff without ever auto-overwriting the user's copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TemplateOrigin {
    pub id: String,
    pub version: u32,
}

/// Free-placement node graph embedded in Schema 3 and 4 workflows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FreeGraph {
    /// The program of each plugin node that the user turned on, checked against the registration
    /// on this device. Never read from a file.
    #[serde(skip)]
    pub(crate) programs: BTreeMap<String, crate::plugin::Entry>,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    #[serde(default)]
    pub requires: GraphRequires,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_origin: Option<TemplateOrigin>,
}

/// Input and output port specifications for a built-in node `kind`.
pub fn ports_for_kind(kind: &str) -> (&'static [PortSpec], &'static [PortSpec]) {
    const EMPTY: &[PortSpec] = &[];
    const AUDIO_IN_SINGLE: &[PortSpec] = &[PortSpec::single("audio", PortKind::Audio)];
    const AUDIO_IN_MULTI: &[PortSpec] = &[PortSpec::multi("audio", PortKind::Audio)];
    const AUDIO_OUT: &[PortSpec] = &[PortSpec::multi("audio", PortKind::Audio)];
    const TEXT_IN_SINGLE: &[PortSpec] = &[PortSpec::single("text", PortKind::Text)];
    const TEXT_IN_MULTI: &[PortSpec] = &[PortSpec::multi("text", PortKind::Text)];
    const TEXT_OUT: &[PortSpec] = &[PortSpec::multi("text", PortKind::Text)];
    const EVENT_IN_MULTI: &[PortSpec] = &[PortSpec::multi("event", PortKind::Event)];
    const EVENT_OUT: &[PortSpec] = &[PortSpec::multi("event", PortKind::Event)];
    const IMAGE_IN_MULTI: &[PortSpec] = &[PortSpec::multi("image", PortKind::Image)];
    const SCREEN_REGION_OUT: &[PortSpec] = &[
        PortSpec::multi("image", PortKind::Image),
        PortSpec::multi("text", PortKind::Text),
    ];
    const TOGGLE_GATE_IN: &[PortSpec] = &[
        PortSpec::multi("text", PortKind::Text),
        PortSpec::multi("toggle", PortKind::Event),
    ];
    const SWITCH_OUT: &[PortSpec] = &[
        PortSpec::multi("match", PortKind::Text),
        PortSpec::multi("else", PortKind::Text),
    ];
    const TALK_AI_IN: &[PortSpec] = &[
        PortSpec::single("audio", PortKind::Audio),
        PortSpec::multi("image", PortKind::Image),
    ];
    const TALK_AI_OUT: &[PortSpec] = &[
        PortSpec::multi("audio", PortKind::Audio),
        PortSpec::multi("text", PortKind::Text),
    ];
    const CAPTION_IN_MULTI: &[PortSpec] = &[
        PortSpec::multi("text", PortKind::Text),
        PortSpec::multi("translated", PortKind::Text),
    ];

    match runtimes::feature_of(kind) {
        "core.mic" | "core.speaker" => (EMPTY, AUDIO_OUT),
        "core.chat" | TRIMASEL_INPUT_KIND | FOCUSED_TEXT_INPUT_KIND => (EMPTY, TEXT_OUT),
        "core.ocr" => (IMAGE_IN_MULTI, TEXT_OUT),
        PHRASE_SOURCE_KIND => (EVENT_IN_MULTI, TEXT_OUT),
        SCREEN_REGION_KIND => (EVENT_IN_MULTI, SCREEN_REGION_OUT),
        TRIGGER_HOTKEY_KIND | TRIGGER_INTERVAL_KIND => (EMPTY, EVENT_OUT),
        TRIGGER_AUDIO_LEVEL_KIND => (AUDIO_IN_SINGLE, EVENT_OUT),
        runtimes::RECOGNITION => (AUDIO_IN_SINGLE, TEXT_OUT),
        "core.translate"
        | "core.glossary"
        | RATE_LIMIT_KIND
        | DEBOUNCE_KIND
        | TEXT_REPLACE_KIND
        | TEXT_TEMPLATE_KIND
        | TEXT_SPLIT_KIND
        | SLEEP_KIND
        | COUNTER_KIND
        | LANGUAGE_DETECT_KIND
        | RANDOM_CHOICE_KIND
        | CAPTION_DELAY_KIND => (TEXT_IN_MULTI, TEXT_OUT),
        TOGGLE_GATE_KIND => (TOGGLE_GATE_IN, TEXT_OUT),
        SWITCH_KIND => (TEXT_IN_MULTI, SWITCH_OUT),
        "core.plugin" => (TEXT_IN_SINGLE, TEXT_OUT),
        "core.rvc" | AUDIO_GAIN_KIND | AUDIO_DELAY_KIND => (AUDIO_IN_SINGLE, AUDIO_OUT),
        AUDIO_MIXER_KIND => (AUDIO_IN_MULTI, AUDIO_OUT),
        "core.talk_ai" => (TALK_AI_IN, TALK_AI_OUT),
        runtimes::SPEECH => (TEXT_IN_MULTI, AUDIO_OUT),
        "core.caption" => (CAPTION_IN_MULTI, EMPTY),
        "core.chatbox"
        | "core.file.txt"
        | "core.file.srt"
        | "core.file.translated_srt"
        | FILE_APPEND_KIND
        | OSC_SEND_KIND => (TEXT_IN_MULTI, EMPTY),
        "core.output" | "core.speaker_output" | "core.file.wav" => (AUDIO_IN_SINGLE, EMPTY),
        _ => (EMPTY, EMPTY),
    }
}

/// Whether `kind` is a built-in node supported by this version.
pub fn is_known_kind(kind: &str) -> bool {
    KNOWN_NODE_KINDS.contains(&kind)
}

/// Safety-critical nodes whose confirmation or word-filter guards cannot be bypassed by graph edits.
pub fn is_safety_guarded_kind(kind: &str) -> bool {
    matches!(kind, "core.chatbox" | "core.output")
}

/// Server-backed kinds that show "停止中" rather than "オフ" even when toggled off directly.
pub fn is_server_kind(kind: &str) -> bool {
    runtimes::is_speech(kind) || kind == "core.plugin"
}

/// Kinds that start disabled when placed and require explicit user confirmation before enabling.
pub fn requires_consent_kind(kind: &str) -> bool {
    matches!(
        kind,
        "core.talk_ai" | "core.chatbox" | "core.avatar_link" | "core.plugin" | SCREEN_REGION_KIND | FILE_APPEND_KIND | OSC_SEND_KIND
    )
}

/// Input and output port specifications for a `core.plugin` node given its `settings.pluginRole`.
pub fn ports_for_plugin_role(role: Option<&str>) -> (&'static [PortSpec], &'static [PortSpec]) {
    const EMPTY: &[PortSpec] = &[];
    const TEXT_IN_SINGLE: &[PortSpec] = &[PortSpec::single("text", PortKind::Text)];
    const TEXT_OUT: &[PortSpec] = &[PortSpec::multi("text", PortKind::Text)];
    const EVENT_IN_MULTI: &[PortSpec] = &[PortSpec::multi("event", PortKind::Event)];
    const EVENT_OUT: &[PortSpec] = &[PortSpec::multi("event", PortKind::Event)];

    const AUDIO_IN: &[PortSpec] = &[PortSpec::single("audio", PortKind::Audio)];
    const AUDIO_OUT: &[PortSpec] = &[PortSpec::multi("audio", PortKind::Audio)];
    match role {
        None | Some("transform") => (TEXT_IN_SINGLE, TEXT_OUT),
        Some("sink") => (TEXT_IN_SINGLE, EMPTY),
        Some("input") => (EMPTY, TEXT_OUT),
        Some("event_source") => (EMPTY, EVENT_OUT),
        Some("event_sink") => (EVENT_IN_MULTI, EMPTY),
        Some("audio.convert") => (AUDIO_IN, AUDIO_OUT),
        Some("audio.recognize") => (AUDIO_IN, TEXT_OUT),
        Some("screen.region") => (EMPTY, TEXT_OUT),
        Some("audio.mic") => (AUDIO_IN, AUDIO_OUT),
        Some("audio.post") => (AUDIO_IN, AUDIO_OUT),
        Some("audio.tts") => (TEXT_IN_SINGLE, AUDIO_OUT),
        Some(_) => (EMPTY, EMPTY),
    }
}

/// Input and output port specifications for a concrete [`GraphNode`], accounting for
/// `core.plugin` role metadata (`settings.pluginRole`).
pub fn ports_for_node(node: &GraphNode) -> (&'static [PortSpec], &'static [PortSpec]) {
    if node.kind == "core.plugin" {
        ports_for_plugin_role(node.settings.get("pluginRole").and_then(Value::as_str))
    } else {
        ports_for_kind(&node.kind)
    }
}

/// Whether `node` is an active receiver-side `text.input` plugin node (`pluginRole == "input"`).
pub fn is_plugin_input_node(node: &GraphNode) -> bool {
    node.kind == "core.plugin"
        && node.settings.get("pluginRole").and_then(Value::as_str) == Some("input")
}

/// Whether `node` is a private / incoming source whose data must never reach public VRChat outputs
/// (`core.speaker`, `core.ocr`, or a receiver-side `text.input` plugin node; ADR-022 / ADR-034).
pub fn is_private_source_node(node: &GraphNode) -> bool {
    is_private_source_kind(&node.kind) || is_plugin_input_node(node)
        || (node.kind == "core.plugin" && node.settings.get("pluginRole").and_then(Value::as_str) == Some("screen.region"))
}

/// Private / incoming sources whose data must never be routed without authorization into public outputs.
pub fn is_private_source_kind(kind: &str) -> bool {
    matches!(kind, "core.speaker" | "core.ocr" | SCREEN_REGION_KIND)
}

/// Public outputs visible or audible to other players in VRChat or sent over local OSC.
pub fn is_public_sink_kind(kind: &str) -> bool {
    matches!(kind, "core.chatbox" | "core.output" | OSC_SEND_KIND)
}

/// Standard file-output formats mapped to `(format_id, node_kind, file_bit, port_kind)`.
const FILE_FORMATS: [(&str, &str, u8, PortKind); 4] = [
    ("txt", "core.file.txt", files::TXT, PortKind::Text),
    ("srt", "core.file.srt", files::SRT, PortKind::Text),
    ("translated_srt", "core.file.translated_srt", files::TRANSLATED, PortKind::Text),
    ("wav", "core.file.wav", files::WAV, PortKind::Audio),
];

/// Maps a recording source slot index (`0..4`: mic, chat, speaker, ocr) to its source node kind.
pub const fn source_kind_for_index(src_idx: usize) -> Option<&'static str> {
    match src_idx {
        0 => Some("core.mic"),
        1 => Some("core.chat"),
        2 => Some("core.speaker"),
        3 => Some("core.ocr"),
        _ => None,
    }
}

fn parse_canonical_file_upstream(
    node_id: &str,
    text_upstreams: [&'static str; 4],
) -> Option<(&'static str, &'static str)> {
    let rest = node_id.strip_prefix("out.file.")?;
    let (source, fmt) = rest.split_once('.')?;
    let src_idx = files::SOURCES.iter().position(|s| *s == source)?;
    let (_, _, _, port_kind) = FILE_FORMATS.iter().find(|(f, ..)| *f == fmt)?;
    let upstream = if *port_kind == PortKind::Audio {
        "tts.self"
    } else {
        text_upstreams[src_idx]
    };
    Some((files::SOURCES[src_idx], upstream))
}

/// Returns `(source_name, canonical_upstream_node_id)` for a canonical `out.file.<source>.<fmt>` node.
pub fn canonical_file_upstream(node_id: &str) -> Option<(&'static str, &'static str)> {
    parse_canonical_file_upstream(node_id, ["tx.send", "tx.send", "tx.receive", "tx.receive"])
}

/// Legacy 4-translate upstream node ID for `out.file.<source>.<fmt>` (`tx.mic`..`tx.ocr`).
pub(crate) fn legacy_file_upstream(node_id: &str) -> Option<(&'static str, &'static str)> {
    parse_canonical_file_upstream(node_id, ["tx.mic", "tx.chat", "tx.speaker", "tx.ocr"])
}

/// Default coordinates for the canonical built-in nodes, sized for 284 px × 118..144 px cards
/// with generous horizontal clearance for cubic Bezier edges and zero overlap:
/// - Upper band (outgoing: Mic & Typed chat -> ASR -> shared Translate -> Chatbox, plus TTS -> RVC -> Audio output)
/// - Lower band (incoming: Speaker & OCR -> ASR -> shared Translate -> Captions)
pub fn default_xy(id: &str) -> [i32; 2] {
    match id {
        "in.mic" => [32, 32],
        "asr.mic" => [380, 32],
        "tx.mic" => [728, 32],
        "tx.send" => [728, 110],
        "out.chatbox" => [1076, 84],
        "in.chat" => [380, 188],
        "tx.chat" => [728, 188],
        "tts.self" => [1076, 252],
        "rvc.self" => [1424, 252],
        "out.audio" => [1772, 252],
        "in.speaker" => [32, 436],
        "asr.speaker" => [380, 436],
        "tx.speaker" => [728, 436],
        "tx.receive" => [728, 514],
        "out.caption" => [1076, 492],
        "in.ocr" => [380, 592],
        "tx.ocr" => [728, 592],
        other => {
            if let Some(rest) = other.strip_prefix("out.file.")
                && let Some((source, fmt)) = rest.split_once('.')
            {
                let src_idx = files::SOURCES.iter().position(|s| *s == source).unwrap_or(0) as i32;
                let fmt_idx = FILE_FORMATS.iter().position(|(f, ..)| *f == fmt).unwrap_or(0) as i32;
                let base_y = match src_idx {
                    0 => 32,
                    1 => 188,
                    2 => 436,
                    _ => 592,
                };
                // Dedicated non-overlapping file-output columns to the right of `out.audio` (1772 + 284 = 2056):
                // each format occupies its own column (324 px pitch > 284 px card width) and each source keeps its own row
                // (minimum 156 px vertical pitch > 118 px card height).
                return [2120 + fmt_idx * 324, base_y];
            }
            [32, 748]
        }
    }
}

fn node(id: &str, kind: &str, saved_xy: &HashMap<String, [i32; 2]>, settings: BTreeMap<String, Value>) -> GraphNode {
    GraphNode {
        id: id.to_owned(),
        kind: kind.to_owned(),
        version: 1,
        xy: saved_xy.get(id).copied().unwrap_or_else(|| default_xy(id)),
        settings,
    }
}

fn edge(from_node: &str, from_port: &str, to_node: &str, to_port: &str, enabled: bool) -> GraphEdge {
    GraphEdge {
        from: [from_node.to_owned(), from_port.to_owned()],
        to: [to_node.to_owned(), to_port.to_owned()],
        enabled: (!enabled).then_some(false),
    }
}

/// Outcome of a successful [`FreeGraph::connect_ports`] operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectOutcome {
    Unchanged,
    /// Connected to a previously empty input port.
    Added,
    /// Replaced one or more existing edges on the input port (single-input rule).
    Replaced { removed: Vec<GraphEdge> },
}

/// Outcome of [`FreeGraph::remove_node`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedNode {
    pub node: GraphNode,
    pub removed_edges: Vec<GraphEdge>,
}

/// Failure modes for interactive graph editing operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphEditError {
    UnknownNodeKind(String),
    MissingNode(String),
    UnknownPort { node: String, port: String },
    SelfConnection,
    IncompatiblePortTypes { from: PortKind, to: PortKind },
    CycleDetected,
    PrivateSourceToPublicSink { source_kind: String, sink_kind: String },
    SafetyGuardBypass(String),
    CanonicalFileSourceMismatch { expected_source: String },
    SharedFileOutput,
    UpstreamUnavailable,
    SpliceAmbiguousInputs,
    AutoFallbackForbidden,
}

fn canonical_translate_node(
    id: &str,
    route: Option<&str>,
    tab: &str,
    translate: bool,
    saved_xy: &HashMap<String, [i32; 2]>,
) -> GraphNode {
    let mut settings = BTreeMap::from([
        ("tab".into(), json!(tab)),
        ("translate".into(), json!(translate)),
    ]);
    if let Some(r) = route {
        settings.insert("route".into(), json!(r));
    }
    node(id, "core.translate", saved_xy, settings)
}

fn canonical_base_nodes(
    tab: &str,
    saved_xy: &HashMap<String, [i32; 2]>,
    tx_after_asr_mic: Option<GraphNode>,
    tx_after_chat: GraphNode,
    tx_after_asr_speaker: Option<GraphNode>,
    tx_after_ocr: GraphNode,
) -> Vec<GraphNode> {
    let mut nodes = Vec::with_capacity(15);
    nodes.push(node("in.mic", "core.mic", saved_xy, BTreeMap::from([("deviceRole".into(), json!("mic"))])));
    nodes.push(node("asr.mic", "core.asr", saved_xy, BTreeMap::from([("source".into(), json!("mic"))])));
    if let Some(tx) = tx_after_asr_mic {
        nodes.push(tx);
    }
    nodes.push(node("in.chat", "core.chat", saved_xy, BTreeMap::from([("source".into(), json!("chat"))])));
    nodes.push(tx_after_chat);
    nodes.push(node(
        "out.chatbox",
        "core.chatbox",
        saved_xy,
        BTreeMap::from([("guard".into(), json!("confirm_and_filter"))]),
    ));
    nodes.push(node("tts.self", "core.tts", saved_xy, BTreeMap::from([("tab".into(), json!(tab))])));
    nodes.push(node("rvc.self", "core.rvc", saved_xy, BTreeMap::new()));
    nodes.push(node(
        "out.audio",
        "core.output",
        saved_xy,
        BTreeMap::from([("deviceRole".into(), json!("voice_output"))]),
    ));
    nodes.push(node(
        "in.speaker",
        "core.speaker",
        saved_xy,
        BTreeMap::from([("deviceRole".into(), json!("speaker"))]),
    ));
    nodes.push(node("asr.speaker", "core.asr", saved_xy, BTreeMap::from([("source".into(), json!("speaker"))])));
    if let Some(tx) = tx_after_asr_speaker {
        nodes.push(tx);
    }
    nodes.push(node("in.ocr", "core.ocr", saved_xy, BTreeMap::from([("source".into(), json!("ocr"))])));
    nodes.push(tx_after_ocr);
    nodes.push(node("out.caption", "core.caption", saved_xy, BTreeMap::new()));
    nodes
}

fn finish_canonical(
    mut nodes: Vec<GraphNode>,
    mut edges: Vec<GraphEdge>,
    files_bits: [u8; 4],
    text_upstreams: [&str; 4],
    saved_xy: &HashMap<String, [i32; 2]>,
) -> FreeGraph {
    for (i, source) in files::SOURCES.iter().enumerate() {
        for (fmt, kind, bit, port_kind) in FILE_FORMATS {
            if files_bits[i] & bit == 0 {
                continue;
            }
            let id = format!("out.file.{source}.{fmt}");
            let settings = BTreeMap::from([
                ("source".into(), json!(source)),
                ("format".into(), json!(fmt)),
            ]);
            nodes.push(node(&id, kind, saved_xy, settings));
            let (from_node, from_port, to_port) = match port_kind {
                PortKind::Audio => ("tts.self", "audio", "audio"),
                PortKind::Text | PortKind::Event | PortKind::Image => (text_upstreams[i], "text", "text"),
            };
            edges.push(edge(from_node, from_port, &id, to_port, true));
        }
    }

    FreeGraph {
        nodes,
        edges,
        programs: BTreeMap::new(),
        requires: GraphRequires::default(),
        template_origin: None,
    }
}

impl FreeGraph {
    pub(crate) fn has_avatar_link(&self) -> bool {
        self.nodes.iter().any(|n| n.kind == "core.avatar_link")
    }

    // All Avatar Link nodes operate the same menu. Keep their settings in sync so
    // deleting any one of them leaves the workflow's remaining nodes intact.
    pub fn avatar_phrases(&self) -> &[Value] {
        self.nodes.iter().filter(|n| n.kind == "core.avatar_link")
            .find_map(|n| n.settings.get("phrases")?.as_array()).map_or(&[], Vec::as_slice)
    }

    pub fn set_avatar_phrase(&mut self, slot: usize, text: String) {
        if !(1..=32).contains(&slot) { return; }
        let mut phrases = self.avatar_phrases().to_vec();
        phrases.resize(phrases.len().max(slot), json!(""));
        phrases[slot - 1] = Value::String(text);
        while phrases.last().and_then(Value::as_str) == Some("") { phrases.pop(); }
        for node in self.nodes.iter_mut().filter(|n| n.kind == "core.avatar_link") {
            if phrases.is_empty() {
                node.settings.remove("phrases");
            } else {
                node.settings.insert("phrases".into(), Value::Array(phrases.clone()));
            }
        }
    }

    /// Older workflows follow the experimental switch alone. Copies of a node share
    /// the same OSC destination, so one confirmed, enabled node suffices.
    pub(crate) fn allows_avatar_link(&self) -> bool {
        let mut present = false;
        for node in self.nodes.iter().filter(|node| node.kind == "core.avatar_link") {
            present = true;
            if node.consent_confirmed() && node.explicit_enabled() == Some(true) {
                return true;
            }
        }
        !present
    }

    /// Builds the canonical free-placement graph for a plan's routes, active language tab,
    /// and file outputs, preserving any previously saved `[x, y]` coordinates by node ID.
    ///
    /// Uses two shared translation nodes (`tx.send` for outgoing mic/chat, `tx.receive` for
    /// incoming speaker/OCR) and normalized caption ports (`text` = original, `translated` =
    /// translated). When the two routes in a pair disagree on `.translate`, the untranslated
    /// source bypasses the shared translation node directly to the multi-input sink.
    pub fn canonical(
        routes: &RouteSwitches,
        tab: &str,
        files_bits: [u8; 4],
        saved_xy: &HashMap<String, [i32; 2]>,
    ) -> Self {
        let mic = routes.get("mic_chatbox");
        let chat = routes.get("chat_chatbox");
        let speaker = routes.get("speaker_caption");
        let ocr = routes.get("ocr_caption");

        let send_translate = if mic.translate == chat.translate { mic.translate } else { true };
        let receive_translate = if speaker.translate == ocr.translate { speaker.translate } else { true };
        let mic_uses_tx = mic.translate == chat.translate || mic.translate;
        let chat_uses_tx = mic.translate == chat.translate || chat.translate;
        let speaker_uses_tx = speaker.translate == ocr.translate || speaker.translate;
        let ocr_uses_tx = speaker.translate == ocr.translate || ocr.translate;

        let nodes = canonical_base_nodes(
            tab,
            saved_xy,
            None,
            canonical_translate_node("tx.send", None, tab, send_translate, saved_xy),
            None,
            canonical_translate_node("tx.receive", None, tab, receive_translate, saved_xy),
        );

        let mut edges = vec![edge("in.mic", "audio", "asr.mic", "audio", mic.on)];
        if mic_uses_tx {
            edges.push(edge("asr.mic", "text", "tx.send", "text", mic.on));
        } else {
            edges.push(edge("asr.mic", "text", "out.chatbox", "text", mic.on));
            edges.push(edge("asr.mic", "text", "tts.self", "text", mic.on));
        }
        if chat_uses_tx {
            edges.push(edge("in.chat", "text", "tx.send", "text", chat.on));
        } else {
            edges.push(edge("in.chat", "text", "out.chatbox", "text", chat.on));
            edges.push(edge("in.chat", "text", "tts.self", "text", chat.on));
        }
        let tx_send_on = (mic_uses_tx && mic.on) || (chat_uses_tx && chat.on);
        edges.push(edge("tx.send", "text", "out.chatbox", "text", tx_send_on));
        edges.push(edge("tx.send", "text", "tts.self", "text", tx_send_on));
        edges.push(edge("tts.self", "audio", "rvc.self", "audio", true));
        edges.push(edge("rvc.self", "audio", "out.audio", "audio", true));

        edges.push(edge("in.speaker", "audio", "asr.speaker", "audio", speaker.on));
        edges.push(edge("asr.speaker", "text", "out.caption", "text", speaker.on));
        if speaker_uses_tx {
            edges.push(edge("asr.speaker", "text", "tx.receive", "text", speaker.on));
        }
        edges.push(edge("in.ocr", "text", "out.caption", "text", ocr.on));
        if ocr_uses_tx {
            edges.push(edge("in.ocr", "text", "tx.receive", "text", ocr.on));
        }
        let tx_receive_on = (speaker_uses_tx && speaker.on) || (ocr_uses_tx && ocr.on);
        edges.push(edge("tx.receive", "text", "out.caption", "translated", tx_receive_on));

        let text_upstreams = [
            if mic_uses_tx { "tx.send" } else { "asr.mic" },
            if chat_uses_tx { "tx.send" } else { "in.chat" },
            if speaker_uses_tx { "tx.receive" } else { "asr.speaker" },
            if ocr_uses_tx { "tx.receive" } else { "in.ocr" },
        ];
        finish_canonical(nodes, edges, files_bits, text_upstreams, saved_xy)
    }

    /// Builds the legacy 4-translate canonical graph (`tx.mic`, `tx.chat`, `tx.speaker`, `tx.ocr`)
    /// so saved pre-multi-input Schema 3 plans continue to validate and sync without
    /// rewriting user workflows.
    pub(crate) fn canonical_legacy_four_tx(
        routes: &RouteSwitches,
        tab: &str,
        files_bits: [u8; 4],
        saved_xy: &HashMap<String, [i32; 2]>,
    ) -> Self {
        let mic = routes.get("mic_chatbox");
        let chat = routes.get("chat_chatbox");
        let speaker = routes.get("speaker_caption");
        let ocr = routes.get("ocr_caption");

        let nodes = canonical_base_nodes(
            tab,
            saved_xy,
            Some(canonical_translate_node("tx.mic", Some("mic_chatbox"), tab, mic.translate, saved_xy)),
            canonical_translate_node("tx.chat", Some("chat_chatbox"), tab, chat.translate, saved_xy),
            Some(canonical_translate_node("tx.speaker", Some("speaker_caption"), tab, speaker.translate, saved_xy)),
            canonical_translate_node("tx.ocr", Some("ocr_caption"), tab, ocr.translate, saved_xy),
        );

        let edges = vec![
            edge("in.mic", "audio", "asr.mic", "audio", mic.on),
            edge("asr.mic", "text", "tx.mic", "text", mic.on),
            edge("tx.mic", "text", "out.chatbox", "text", mic.on),
            edge("in.chat", "text", "tx.chat", "text", chat.on),
            edge("tx.chat", "text", "out.chatbox", "text", chat.on),
            edge("tx.mic", "text", "tts.self", "text", mic.on),
            edge("tx.chat", "text", "tts.self", "text", chat.on),
            edge("tts.self", "audio", "rvc.self", "audio", true),
            edge("rvc.self", "audio", "out.audio", "audio", true),
            edge("in.speaker", "audio", "asr.speaker", "audio", speaker.on),
            edge("asr.speaker", "text", "tx.speaker", "text", speaker.on),
            edge("tx.speaker", "text", "out.caption", "text", speaker.on),
            edge("in.ocr", "text", "tx.ocr", "text", ocr.on),
            edge("tx.ocr", "text", "out.caption", "translated", ocr.on),
        ];

        finish_canonical(nodes, edges, files_bits, ["tx.mic", "tx.chat", "tx.speaker", "tx.ocr"], saved_xy)
    }

    /// Whether this graph uses any legacy 4-translate canonical node ID (`tx.mic`..`tx.ocr`).
    pub(crate) fn has_legacy_four_tx_nodes(&self) -> bool {
        self.nodes.iter().any(|n| {
            matches!(n.id.as_str(), "tx.mic" | "tx.chat" | "tx.speaker" | "tx.ocr")
        })
    }

    /// Resolves `(source_name, expected_upstream_node_id)` for a canonical file output node,
    /// honoring legacy 4-translate nodes when present in this graph.
    pub(crate) fn canonical_file_upstream_in_graph(&self, node_id: &str) -> Option<(&'static str, &'static str)> {
        if let Some((source, legacy_up)) = legacy_file_upstream(node_id)
            && legacy_up != "tts.self"
            && self.nodes.iter().any(|n| n.id == legacy_up)
        {
            return Some((source, legacy_up));
        }
        canonical_file_upstream(node_id)
    }

    /// Collects current `[x, y]` coordinates keyed by node ID.
    pub fn coordinates(&self) -> HashMap<String, [i32; 2]> {
        self.nodes.iter().map(|n| (n.id.clone(), n.xy)).collect()
    }

    /// Updates a single node's canvas position, clamping to safe logical coordinates.
    pub fn set_node_xy(&mut self, id: &str, xy: [i32; 2]) -> bool {
        let clamped = [xy[0].clamp(-50_000, 50_000), xy[1].clamp(-50_000, 50_000)];
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            if node.xy != clamped {
                node.xy = clamped;
                return true;
            }
        }
        false
    }

    /// Adds a new node of `kind` at `xy` and returns its generated unique ID.
    ///
    /// Consent-requiring kinds always start OFF.
    /// `core.chatbox` is always initialized with the immutable `confirm_and_filter` core guard.
    pub fn add_node(&mut self, kind: &str, xy: [i32; 2]) -> Result<String, GraphEditError> {
        if !is_known_kind(kind) {
            return Err(GraphEditError::UnknownNodeKind(kind.to_owned()));
        }
        let stem = kind.strip_prefix("core.").unwrap_or(kind);
        let mut seq = 1usize;
        let id = loop {
            let candidate = format!("node.{stem}.{seq}");
            if !self.nodes.iter().any(|n| n.id == candidate) {
                break candidate;
            }
            seq += 1;
        };
        let clamped = [xy[0].clamp(-50_000, 50_000), xy[1].clamp(-50_000, 50_000)];
        let mut settings = BTreeMap::new();
        if matches!(kind, TRIMASEL_INPUT_KIND | FOCUSED_TEXT_INPUT_KIND) || requires_consent_kind(kind) {
            settings.insert("enabled".into(), json!(false));
        } else {
            settings.insert("enabled".into(), json!(true));
        }
        if kind == "core.avatar_link" && !self.avatar_phrases().is_empty() {
            settings.insert("phrases".into(), Value::Array(self.avatar_phrases().to_vec()));
        }
        if kind == "core.chatbox" {
            settings.insert("guard".into(), json!("confirm_and_filter"));
        }
        self.nodes.push(GraphNode {
            id: id.clone(),
            kind: kind.to_owned(),
            version: GraphNode::version_for(kind),
            xy: clamped,
            settings,
        });
        Ok(id)
    }

    /// Duplicates an existing node `id` with an offset `[dx, dy]`, starting disabled per screen rules.
    pub fn duplicate_node(&mut self, id: &str, offset: [i32; 2]) -> Result<String, GraphEditError> {
        let src = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .cloned()
            .ok_or_else(|| GraphEditError::MissingNode(id.to_owned()))?;
        let new_id = self.add_node(&src.kind, [src.xy[0] + offset[0], src.xy[1] + offset[1]])?;
        if let Some(dst) = self.nodes.iter_mut().find(|n| n.id == new_id) {
            dst.settings = src.settings;
            dst.version = src.version;
            dst.settings.remove("consentConfirmed");
            dst.settings.remove("consentVersion");
            dst.settings.insert("enabled".into(), json!(false));
            if dst.kind == "core.chatbox" {
                dst.settings.insert("guard".into(), json!("confirm_and_filter"));
            }
        }
        Ok(new_id)
    }

    /// Renames a node inline. Empty / whitespace-only input leaves the current name unchanged.
    pub fn rename_node(&mut self, id: &str, new_name: &str) -> Result<bool, GraphEditError> {
        let trimmed = new_name.trim();
        let node = self
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| GraphEditError::MissingNode(id.to_owned()))?;
        if trimmed.is_empty() {
            return Ok(false);
        }
        let capped: String = trimmed.chars().filter(|c| !c.is_control()).take(GraphNode::NAME_CHARS).collect();
        if capped.is_empty() {
            return Ok(false);
        }
        let changed = node.custom_name() != Some(capped.as_str());
        if changed {
            node.settings.insert("name".into(), json!(capped));
        }
        Ok(changed)
    }

    /// Sets a node's own on/off switch in the draft.
    ///
    /// Only Core::enable_plugin may turn a plugin on.
    pub fn set_node_enabled(&mut self, id: &str, enabled: bool) -> Result<bool, GraphEditError> {
        let node = self
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| GraphEditError::MissingNode(id.to_owned()))?;
        if enabled && node.kind == "core.plugin" {
            return Err(GraphEditError::SafetyGuardBypass("plugin_consent_required".into()));
        }
        if enabled && node.kind == "core.avatar_link" && !node.consent_confirmed() {
            return Err(GraphEditError::SafetyGuardBypass("avatar_link_consent_required".into()));
        }
        if enabled && node.kind == "core.talk_ai" && !node.consent_confirmed() {
            return Err(GraphEditError::SafetyGuardBypass("talk_ai_consent_required".into()));
        }
        if enabled && node.kind == "core.chatbox" && !node.consent_confirmed() {
            return Err(GraphEditError::SafetyGuardBypass("chatbox_consent_required".into()));
        }
        if node.kind == "core.plugin" {
            self.programs.remove(id);
        }
        let prev = node.explicit_enabled();
        node.settings.insert("enabled".into(), json!(enabled));
        Ok(prev != Some(enabled))
    }

    /// Connects `(from_node, from_port)` -> `(to_node, to_port)` enforcing:
    /// - typed port matching
    /// - no self-connection
    /// - port cardinality (`PortCardinality::Single` replaces existing edges on that input;
    ///   `PortCardinality::Multi` adds alongside existing wires and re-enables exact duplicates)
    /// - acyclicity
    /// - safety boundaries (no private source -> public sink path, no guard bypass)
    pub fn connect_ports(
        &mut self,
        from_node: &str,
        from_port: &str,
        to_node: &str,
        to_port: &str,
    ) -> Result<ConnectOutcome, GraphEditError> {
        if from_node == to_node {
            return Err(GraphEditError::SelfConnection);
        }
        let src = self
            .nodes
            .iter()
            .find(|n| n.id == from_node)
            .ok_or_else(|| GraphEditError::MissingNode(from_node.to_owned()))?;
        let dst = self
            .nodes
            .iter()
            .find(|n| n.id == to_node)
            .ok_or_else(|| GraphEditError::MissingNode(to_node.to_owned()))?;

        let (_, out_ports) = ports_for_node(src);
        let (in_ports, _) = ports_for_node(dst);
        let out_spec = out_ports
            .iter()
            .find(|p| p.id == from_port)
            .ok_or_else(|| GraphEditError::UnknownPort {
                node: from_node.to_owned(),
                port: from_port.to_owned(),
            })?;
        let in_spec = in_ports
            .iter()
            .find(|p| p.id == to_port)
            .ok_or_else(|| GraphEditError::UnknownPort {
                node: to_node.to_owned(),
                port: to_port.to_owned(),
            })?;
        if out_spec.kind != in_spec.kind {
            return Err(GraphEditError::IncompatiblePortTypes {
                from: out_spec.kind,
                to: in_spec.kind,
            });
        }

        // Screen region capture is restricted to explicit user actions (e.g. hotkey), never periodic polling.
        if dst.kind == SCREEN_REGION_KIND && matches!(src.kind.as_str(), TRIGGER_INTERVAL_KIND | TRIGGER_AUDIO_LEVEL_KIND) {
            return Err(GraphEditError::SafetyGuardBypass(
                "screen_region_continuous_trigger_refused".into(),
            ));
        }

        // Check chatbox guard integrity on target and bypass flags on endpoints.
        if dst.kind == "core.chatbox"
            && dst.settings.get("guard").and_then(Value::as_str) != Some("confirm_and_filter")
        {
            return Err(GraphEditError::SafetyGuardBypass("chatbox_guard_missing".into()));
        }
        if src.settings.get("bypassGuard").and_then(Value::as_bool) == Some(true)
            || dst.settings.get("bypassGuard").and_then(Value::as_bool) == Some(true)
        {
            return Err(GraphEditError::SafetyGuardBypass("guard_bypass_flag".into()));
        }

        // Build candidate edge list according to the target port's cardinality.
        let mut candidate = self.clone();
        let mut removed = Vec::new();
        match in_spec.cardinality {
            PortCardinality::Single => {
                candidate.edges.retain(|e| {
                    let same_input = e.to[0] == to_node && e.to[1] == to_port;
                    if same_input {
                        removed.push(e.clone());
                    }
                    !same_input
                });
                if let [existing] = removed.as_slice()
                    && existing.is_enabled()
                    && existing.from[0] == from_node
                    && existing.from[1] == from_port
                {
                    return Ok(ConnectOutcome::Unchanged);
                }
                candidate.edges.push(edge(from_node, from_port, to_node, to_port, true));
            }
            PortCardinality::Multi => {
                let mut exact_indices = Vec::new();
                for (idx, e) in candidate.edges.iter().enumerate() {
                    if e.from[0] == from_node
                        && e.from[1] == from_port
                        && e.to[0] == to_node
                        && e.to[1] == to_port
                    {
                        exact_indices.push(idx);
                    }
                }
                if let [idx] = exact_indices.as_slice()
                    && candidate.edges[*idx].is_enabled()
                {
                    return Ok(ConnectOutcome::Unchanged);
                }
                if exact_indices.is_empty() {
                    candidate.edges.push(edge(from_node, from_port, to_node, to_port, true));
                } else {
                    candidate.edges[exact_indices[0]].enabled = None;
                    for &dup in exact_indices[1..].iter().rev() {
                        candidate.edges.remove(dup);
                    }
                }
            }
        }

        // Enforce acyclicity and safety boundaries atomically on the candidate graph.
        if candidate.has_any_cycle() {
            return Err(GraphEditError::CycleDetected);
        }
        if let Some((source_kind, sink_kind)) = candidate.find_private_to_public_path() {
            return Err(GraphEditError::PrivateSourceToPublicSink {
                source_kind,
                sink_kind,
            });
        }
        // Prevent rewiring or adding a parallel bypass around an active required guard into a
        // public sink: check both replaced guards (Single-input) and every active required guard
        // feeding any public sink in the candidate graph (including `from_node` itself on Multi).
        if is_public_sink_kind(&dst.kind) {
            for old_edge in &removed {
                if let Some(old_src) = self.nodes.iter().find(|n| n.id == old_edge.from[0])
                    && old_src.is_required_guard()
                    && old_src.id != from_node
                    && (!candidate.is_reachable_enabled(&old_src.id, from_node)
                        || candidate.has_enabled_source_bypass(&old_src.id, from_node))
                {
                    return Err(GraphEditError::SafetyGuardBypass("rewire_bypassed_guard".into()));
                }
            }
        }
        if candidate.has_public_sink_guard_bypass() {
            return Err(GraphEditError::SafetyGuardBypass("rewire_bypassed_guard".into()));
        }
        // Canonical file outputs (`out.file.<source>.<fmt>`) are backed by `Project.files[source]`,
        // so refuse direct OR intermediate rewiring that disconnects a downstream canonical file
        // from its expected recording source or feeds it from a different recording source.
        for file_node in &candidate.nodes {
            let Some((expected_source, expected_upstream)) =
                candidate.canonical_file_upstream_in_graph(&file_node.id)
            else {
                continue;
            };
            if file_node.id != to_node && !candidate.is_reachable(to_node, &file_node.id) {
                continue;
            }
            let expected_src_kind = match expected_source {
                "mic" => "core.mic",
                "chat" => "core.chat",
                "speaker" => "core.speaker",
                _ => "core.ocr",
            };
            let is_audio = file_node.kind == "core.file.wav";
            let is_shared_tx = matches!(expected_upstream, "tx.send" | "tx.receive");
            let has_expected_upstream = candidate.nodes.iter().any(|n| n.id == expected_upstream);
            let reaches_via_expected = has_expected_upstream
                && candidate.is_reachable(expected_upstream, &file_node.id);
            if has_expected_upstream && !reaches_via_expected && !is_shared_tx {
                return Err(GraphEditError::CanonicalFileSourceMismatch {
                    expected_source: expected_source.to_owned(),
                });
            }
            if !is_audio {
                let sibling_kind = match expected_upstream {
                    "tx.send" if expected_src_kind == "core.mic" => Some("core.chat"),
                    "tx.send" if expected_src_kind == "core.chat" => Some("core.mic"),
                    "tx.receive" if expected_src_kind == "core.speaker" => Some("core.ocr"),
                    "tx.receive" if expected_src_kind == "core.ocr" => Some("core.speaker"),
                    _ => None,
                };
                // With a shared canonical translator (`tx.send` / `tx.receive`), the sibling source
                // in the same lane may reach `file_node` ONLY through that shared translator. Any
                // other source, or a direct bypass from the sibling, is rejected.
                let mut found_expected = false;
                for source in &candidate.nodes {
                    if matches!(source.kind.as_str(), "core.mic" | "core.chat" | "core.speaker" | "core.ocr")
                        && candidate.is_reachable(&source.id, &file_node.id)
                    {
                        if source.kind != expected_src_kind {
                            let allowed_via_shared = is_shared_tx
                                && reaches_via_expected
                                && sibling_kind == Some(source.kind.as_str())
                                && !candidate.is_reachable_without(&source.id, &file_node.id, expected_upstream);
                            if !allowed_via_shared {
                                return Err(GraphEditError::CanonicalFileSourceMismatch {
                                    expected_source: expected_source.to_owned(),
                                });
                            }
                        } else {
                            found_expected = true;
                        }
                    }
                }
                if !found_expected && !reaches_via_expected {
                    return Err(GraphEditError::CanonicalFileSourceMismatch {
                        expected_source: expected_source.to_owned(),
                    });
                }
            }
        }

        // A legacy Chatbox can infer its state from incoming edges. Pin it off before
        // publishing a new wire, including a wire completing the path further upstream.
        for node in &mut self.nodes {
            if node.kind == "core.chatbox"
                && !node.consent_confirmed()
                && candidate.is_reachable_enabled(to_node, &node.id)
            {
                node.settings.insert("enabled".into(), json!(false));
            }
        }
        self.edges = candidate.edges;
        // Once an incoming wire is explicitly connected to a standalone file output node, clear
        // the `standalone` marker so a subsequent disconnect clears the file bit normally.
        if let Some(dst_mut) = self.nodes.iter_mut().find(|n| n.id == to_node) {
            dst_mut.settings.remove("standalone");
        }
        if removed.is_empty() {
            Ok(ConnectOutcome::Added)
        } else {
            Ok(ConnectOutcome::Replaced { removed })
        }
    }

    /// Removes one exact edge if present.
    pub fn disconnect_edge(
        &mut self,
        from_node: &str,
        from_port: &str,
        to_node: &str,
        to_port: &str,
    ) -> Option<GraphEdge> {
        let pos = self.edges.iter().position(|e| {
            e.from[0] == from_node
                && e.from[1] == from_port
                && e.to[0] == to_node
                && e.to[1] == to_port
        })?;
        let edge = self.edges.remove(pos);
        Some(edge)
    }

    /// Removes a node and all incident edges. Never auto-splices upstream inputs into downstream
    /// public outputs, and refuses to delete nodes marked as required safety guards.
    pub fn remove_node(&mut self, id: &str) -> Result<RemovedNode, GraphEditError> {
        let pos = self
            .nodes
            .iter()
            .position(|n| n.id == id)
            .ok_or_else(|| GraphEditError::MissingNode(id.to_owned()))?;
        if self.nodes[pos].is_required_guard() {
            return Err(GraphEditError::SafetyGuardBypass("cannot_delete_required_guard".into()));
        }
        let node = self.nodes.remove(pos);
        let mut removed_edges = Vec::new();
        self.edges.retain(|e| {
            let incident = e.from[0] == id || e.to[0] == id;
            if incident {
                removed_edges.push(e.clone());
            }
            !incident
        });
        Ok(RemovedNode { node, removed_edges })
    }

    /// Attempts to remove a node while splicing its upstream inputs directly to its downstream
    /// outputs. Always refuses if the node is a safety guard or sits on a path into a guarded
    /// public output (`core.chatbox` / `core.output`), preventing confirmation/filter bypass.
    pub fn try_splice_remove_node(&mut self, id: &str) -> Result<RemovedNode, GraphEditError> {
        let target = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or_else(|| GraphEditError::MissingNode(id.to_owned()))?;
        if target.is_required_guard() || is_safety_guarded_kind(&target.kind) {
            return Err(GraphEditError::SafetyGuardBypass("splice_bypass_refused".into()));
        }
        // If any downstream node reachable from `id` is a public sink (chatbox / virtual mic),
        // splicing around an intermediate node (filter / glossary / translate / etc.) is forbidden.
        let feeds_public = self.nodes.iter().any(|n| {
            n.id != id && is_public_sink_kind(&n.kind) && self.is_reachable(id, &n.id)
        });
        if feeds_public {
            return Err(GraphEditError::SafetyGuardBypass("splice_into_public_sink_refused".into()));
        }
        let incoming: Vec<GraphEdge> = self.edges.iter().filter(|e| e.to[0] == id).cloned().collect();
        let outgoing: Vec<GraphEdge> = self.edges.iter().filter(|e| e.from[0] == id).cloned().collect();
        let mut candidate = self.clone();
        let removed = candidate.remove_node(id)?;
        if !outgoing.is_empty() && !incoming.is_empty() {
            // Aggregate incoming edges by `(from_node, from_port)` before wiring so edge order
            // cannot overwrite an enabled path with a disabled edge.
            let mut grouped_inputs: Vec<(&str, &str, bool)> = Vec::new();
            for inc in &incoming {
                if let Some(slot) = grouped_inputs
                    .iter_mut()
                    .find(|(fn_, fp, _)| *fn_ == inc.from[0] && *fp == inc.from[1])
                {
                    slot.2 |= inc.is_enabled();
                } else {
                    grouped_inputs.push((inc.from[0].as_str(), inc.from[1].as_str(), inc.is_enabled()));
                }
            }
            let mut grouped_outputs: Vec<(&str, &str, bool)> = Vec::new();
            for out in &outgoing {
                if let Some(slot) = grouped_outputs
                    .iter_mut()
                    .find(|(tn, tp, _)| *tn == out.to[0] && *tp == out.to[1])
                {
                    slot.2 |= out.is_enabled();
                } else {
                    grouped_outputs.push((out.to[0].as_str(), out.to[1].as_str(), out.is_enabled()));
                }
            }
            for (dst_node, dst_port, out_enabled) in grouped_outputs {
                let dst_cardinality = candidate
                    .nodes
                    .iter()
                    .find(|n| n.id == dst_node)
                    .and_then(|n| ports_for_node(n).0.iter().find(|p| p.id == dst_port))
                    .map_or(PortCardinality::Single, |p| p.cardinality);
                if dst_cardinality == PortCardinality::Single && grouped_inputs.len() > 1 {
                    return Err(GraphEditError::SpliceAmbiguousInputs);
                }
                for &(src_node, src_port, inc_enabled) in &grouped_inputs {
                    // Inspect existing incoming edges already targeting `(dst_node, dst_port)`:
                    // - On a single-input port, an unrelated edge from a different source would be
                    //   silently overwritten -> refuse without mutating.
                    // - If an edge already connects the SAME `(src_node, src_port)`, preserve its
                    //   enabled state with OR so a disabled spliced path never disables an active wire.
                    let mut existing_same_enabled = false;
                    for existing in &candidate.edges {
                        if existing.to[0] == dst_node && existing.to[1] == dst_port {
                            if existing.from[0] != src_node || existing.from[1] != src_port {
                                if dst_cardinality == PortCardinality::Single {
                                    return Err(GraphEditError::SpliceAmbiguousInputs);
                                }
                                continue;
                            }
                            existing_same_enabled |= existing.is_enabled();
                        }
                    }
                    candidate.connect_ports(src_node, src_port, dst_node, dst_port)?;
                    let final_enabled = existing_same_enabled || (inc_enabled && out_enabled);
                    if !final_enabled
                        && let Some(new_edge) = candidate.edges.iter_mut().find(|e| {
                            e.from[0] == src_node
                                && e.from[1] == src_port
                                && e.to[0] == dst_node
                                && e.to[1] == dst_port
                        })
                    {
                        new_edge.enabled = Some(false);
                    }
                }
            }
        }
        *self = candidate;
        Ok(removed)
    }

    /// Returns whether `node_id` has at least one input port and no incoming edge connected.
    pub fn node_has_missing_input(&self, node_id: &str) -> bool {
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
            return false;
        };
        if matches!(node.kind.as_str(), "core.ocr" | PHRASE_SOURCE_KIND | SCREEN_REGION_KIND) {
            return false;
        }
        let (in_ports, _) = ports_for_node(node);
        if in_ports.is_empty() {
            return false;
        }
        !self.edges.iter().any(|e| e.to[0] == node_id)
    }

    /// Resolves whether a node is enabled purely from the graph itself (no circular dependency
    /// on legacy `RouteSwitches`):
    /// - `core.plugin` requires a program registered on this device and connections it can run with.
    /// - Explicit `settings["enabled"]` always wins when present.
    /// - Canonical nodes without an explicit `enabled` flag derive from their own graph edges:
    ///   route chain nodes stay enabled whenever at least one incident edge is enabled (or when
    ///   they have no edges yet), so disconnecting `tx.mic -> out.chatbox` never disables `tx.mic`
    ///   for sibling file outputs like `out.file.mic.srt`. Canonical `out.chatbox` is enabled iff
    ///   it has at least one enabled incoming edge.
    pub fn node_is_enabled_in_graph(&self, node_id: &str) -> bool {
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
            return false;
        };
        if matches!(node.kind.as_str(), TRIMASEL_INPUT_KIND | FOCUSED_TEXT_INPUT_KIND) {
            return node.explicit_enabled() == Some(true);
        }
        if node.kind == "core.plugin" {
            if let Some(entry) = self.programs.get(node_id)
                && entry.manifest.kind == "media"
            {
                return node.explicit_enabled() == Some(true)
                    && crate::plugin::stream::route(self, node_id, entry).is_ok();
            }
            return self.plugin_route(node_id).is_some_and(|route| route.is_ok());
        }
        if let Some(explicit) = node.explicit_enabled() {
            return explicit;
        }
        match node.id.as_str() {
            "in.mic" | "asr.mic" | "tx.send" | "tx.mic"
            | "in.chat" | "tx.chat"
            | "in.speaker" | "asr.speaker" | "tx.receive" | "tx.speaker"
            | "in.ocr" | "tx.ocr" => {
                let mut has_any = false;
                for e in &self.edges {
                    if e.from[0] == node.id || e.to[0] == node.id {
                        has_any = true;
                        if e.is_enabled() {
                            return true;
                        }
                    }
                }
                !has_any
            }
            "out.chatbox" => self.edges.iter().any(|e| e.to[0] == node.id && e.is_enabled()),
            _ => !requires_consent_kind(&node.kind),
        }
    }

    /// Resolves whether a node is enabled in this plan (delegates to the single graph-owned
    /// implementation [`Self::node_is_enabled_in_graph`]).
    pub fn node_is_enabled(&self, node_id: &str, _routes: &RouteSwitches) -> bool {
        self.node_is_enabled_in_graph(node_id)
    }

    /// Returns true if there is a directed path from `start_id` to `target_id` traversing only
    /// enabled nodes ([`Self::node_is_enabled_in_graph`]) and enabled edges.
    pub fn has_enabled_path_in_graph(&self, start_id: &str, target_id: &str) -> bool {
        self.bfs_reaches(start_id, target_id, GraphEdge::is_enabled, |id| self.node_is_enabled_in_graph(id))
    }

    /// Returns true if there is a directed path from `start_id` to `target_id` traversing only
    /// enabled nodes and enabled edges.
    pub fn has_enabled_path(&self, start_id: &str, target_id: &str, _routes: &RouteSwitches) -> bool {
        self.has_enabled_path_in_graph(start_id, target_id)
    }

    /// Collects all nodes lying on at least one directed path from any node matching `source_kinds`
    /// to any node matching `sink_kinds` (`forward ∩ backward`). When `enabled_only` is true,
    /// traverses only enabled nodes ([`Self::node_is_enabled_in_graph`]) and enabled edges.
    pub fn nodes_between_kinds(
        &self,
        source_kinds: &[&str],
        sink_kinds: &[&str],
        enabled_only: bool,
    ) -> BTreeSet<String> {
        self.nodes_between(
            |n| source_kinds.contains(&n.kind.as_str()),
            |n| sink_kinds.contains(&n.kind.as_str()),
            |id| !enabled_only || self.node_is_enabled_in_graph(id),
            |e| !enabled_only || e.is_enabled(),
        )
    }

    /// Which text reaches the selected speech node from this source. A bypassed translator
    /// passes the input through. Never pick an arbitrary branch when both texts are wired.
    pub(super) fn speech_input(&self, source: &str, sink: &str) -> &'static str {
        let translates = |node: &GraphNode| node.kind == "core.translate"
            && node.settings.get("translate").and_then(Value::as_bool).unwrap_or(true);
        let path = |direct: bool| self.nodes_between(
            |n| n.kind == source,
            |n| n.id == sink,
            |id| self.node_is_enabled_in_graph(id) && self.nodes.iter().any(|n| n.id == id
                && n.kind != "core.talk_ai" && !(direct && translates(n))),
            GraphEdge::is_enabled,
        );
        let connected = path(false);
        if connected.is_empty() {
            return "off";
        }
        if !self.nodes.iter().any(|n| connected.contains(&n.id) && translates(n)) {
            return "original";
        }
        if path(true).is_empty() { "translated" } else { "off" }
    }

    /// Which text reaches the selected speech node from this specific input node ID.
    /// A bypassed translator passes the input through. Never pick an arbitrary branch when both
    /// original and translated paths are wired.
    pub(crate) fn speech_input_for_node(&self, node_id: &str, sink: &str) -> &'static str {
        let translates = |node: &GraphNode| node.kind == "core.translate"
            && node.settings.get("translate").and_then(Value::as_bool).unwrap_or(true);
        let path = |direct: bool| self.nodes_between(
            |n| n.id == node_id,
            |n| n.id == sink,
            |id| self.node_is_enabled_in_graph(id) && self.nodes.iter().any(|n| n.id == id
                && n.kind != "core.talk_ai" && !(direct && translates(n))),
            GraphEdge::is_enabled,
        );
        let connected = path(false);
        if connected.is_empty() {
            return "off";
        }
        if !self.nodes.iter().any(|n| connected.contains(&n.id) && translates(n)) {
            return "original";
        }
        if path(true).is_empty() { "translated" } else { "off" }
    }

    /// Returns whether the graph has at least one enabled `core.trimasel_input` node (ADR-044).
    pub fn has_enabled_trimasel_input(&self) -> bool {
        self.nodes
            .iter()
            .any(|n| n.kind == TRIMASEL_INPUT_KIND && n.explicit_enabled() == Some(true))
    }

    /// Returns enabled `core.trimasel_input` node IDs in deterministic graph order.
    pub fn enabled_trimasel_input_ids(&self) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|n| n.kind == TRIMASEL_INPUT_KIND && n.explicit_enabled() == Some(true))
            .map(|n| n.id.clone())
            .collect()
    }

    /// Computes chatbox delivery and translation flags for a specific input node ID:
    /// `on` requires an enabled path to an enabled consent-confirmed `core.chatbox`;
    /// `translate` requires an enabled path through an enabled `core.translate` that itself
    /// reaches an enabled consent-confirmed `core.chatbox`.
    pub(crate) fn chatbox_route_for_node(&self, node_id: &str) -> crate::config::RouteSwitch {
        let on = self.nodes.iter().any(|cb| {
            cb.kind == "core.chatbox"
                && cb.consent_confirmed()
                && self.node_is_enabled_in_graph(&cb.id)
                && self.has_enabled_path_in_graph(node_id, &cb.id)
        });
        let translate = on
            && self.nodes.iter().any(|tx| {
                tx.kind == "core.translate"
                    && self.node_is_enabled_in_graph(&tx.id)
                    && self.has_enabled_path_in_graph(node_id, &tx.id)
                    && self.nodes.iter().any(|cb| {
                        cb.kind == "core.chatbox"
                            && cb.consent_confirmed()
                            && self.node_is_enabled_in_graph(&cb.id)
                            && self.has_enabled_path_in_graph(&tx.id, &cb.id)
                    })
            });
        crate::config::RouteSwitch { on, translate }
    }

    pub(crate) fn keyboard_input_ids(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().filter(|node| {
            matches!(node.kind.as_str(), FOCUSED_TEXT_INPUT_KIND | TRIMASEL_INPUT_KIND)
                && node.explicit_enabled() == Some(true)
        }).map(|node| node.id.as_str())
    }

    /// Evaluates whether any enabled keyboard input node has an unambiguous speech stage
    /// to `sink`, checking each input node individually so distinct TRIMASEL inputs wired to
    /// original vs translated branches do not cancel each other out.
    pub(crate) fn keyboard_speech_stage(&self, sink: &str) -> &'static str {
        let mut saw_original = false;
        let mut saw_translated = false;
        for id in self.keyboard_input_ids() {
            match self.speech_input_for_node(id, sink) {
                "original" => saw_original = true,
                "translated" => saw_translated = true,
                _ => {}
            }
        }
        match (saw_original, saw_translated) {
            (true, false) => "original",
            (false, true) => "translated",
            (true, true) => "original",
            (false, false) => "off",
        }
    }

    /// Whether the text of a node of `source` reaches the captions, over nodes and lines that are
    /// on. Talk AI gives on an answer of its own and not what it hears, so no text passes it.
    pub fn text_reaches_captions(&self, source: &str) -> bool {
        let passes = |id: &str| self.nodes.iter().any(|n| n.id == id && (n.kind == source || n.kind != "core.talk_ai"));
        !self
            .nodes_between(
                |n| n.kind == source,
                |n| n.kind == "core.caption",
                |id| passes(id) && self.node_is_enabled_in_graph(id),
                GraphEdge::is_enabled,
            )
            .is_empty()
    }

    fn nodes_between(
        &self,
        source: impl Fn(&GraphNode) -> bool,
        sink: impl Fn(&GraphNode) -> bool,
        node_ok: impl Fn(&str) -> bool,
        edge_ok: impl Fn(&GraphEdge) -> bool,
    ) -> BTreeSet<String> {
        let mut forward = BTreeSet::new();
        let mut fq = VecDeque::new();
        for n in &self.nodes {
            if source(n)
                && node_ok(&n.id)
                && forward.insert(n.id.clone())
            {
                fq.push_back(n.id.clone());
            }
        }
        while let Some(cur) = fq.pop_front() {
            for e in &self.edges {
                if e.from[0] == cur
                    && edge_ok(e)
                    && node_ok(&e.to[0])
                    && forward.insert(e.to[0].clone())
                {
                    fq.push_back(e.to[0].clone());
                }
            }
        }

        let mut backward = BTreeSet::new();
        let mut bq = VecDeque::new();
        for n in &self.nodes {
            if sink(n)
                && node_ok(&n.id)
                && backward.insert(n.id.clone())
            {
                bq.push_back(n.id.clone());
            }
        }
        while let Some(cur) = bq.pop_front() {
            for e in &self.edges {
                if e.to[0] == cur
                    && edge_ok(e)
                    && node_ok(&e.from[0])
                    && backward.insert(e.from[0].clone())
                {
                    bq.push_back(e.from[0].clone());
                }
            }
        }

        forward.intersection(&backward).cloned().collect()
    }

    /// Nodes on upstream paths for a canonical recording: every node along the path (including user-added
    /// intermediate nodes like `core.glossary`) must be enabled, except canonical `upstream_chain`
    /// nodes are only blocked by an explicit `enabled: false` (independent of `mic_chatbox.on`),
    /// and canonical route edges between chain nodes may carry `enabled: Some(false)` when the
    /// sibling chatbox/caption route is off.
    fn canonical_recording_nodes(
        &self,
        start_id: &str,
        target_id: &str,
        upstream_chain: &[&str],
    ) -> BTreeSet<String> {
        let node_ok = |id: &str| {
            if upstream_chain.contains(&id) {
                self.nodes
                    .iter()
                    .find(|n| n.id == id)
                    .is_some_and(|n| n.explicit_enabled() != Some(false))
            } else {
                self.node_is_enabled_in_graph(id)
            }
        };
        self.nodes_between(
            |n| n.id == start_id,
            |n| n.id == target_id,
            node_ok,
            |e| e.is_enabled() || e.is_recording_upstream(),
        )
    }

    /// Single owner for deriving runtime `(routes, files, tab)` purely from this graph.
    ///
    /// Both UI edits (node toggles, consent approval, wiring, deletion, templates, undo/redo,
    /// inspector changes) and workflow loading use this derivation so the
    /// same graph always produces the exact same runtime `routes`, `files`, and `tab`.
    pub fn derive_runtime_state(
        &self,
        base_routes: &RouteSwitches,
    ) -> (RouteSwitches, [u8; 4], Option<String>) {
        let mut routes = base_routes.clone();
        const ROUTE_SPECS: [(&str, &str, &str, &str, &str); 4] = [
            ("mic_chatbox", "tx.mic", "tx.send", "core.mic", "core.chatbox"),
            ("chat_chatbox", "tx.chat", "tx.send", "core.chat", "core.chatbox"),
            ("speaker_caption", "tx.speaker", "tx.receive", "core.speaker", "core.caption"),
            ("ocr_caption", "tx.ocr", "tx.receive", "core.ocr", "core.caption"),
        ];
        let mut tab: Option<String> = None;
        for (route_id, legacy_tx_id, lane_tx_id, src_kind, sink_kind) in ROUTE_SPECS {
            if let Some(r) = routes.get_mut(route_id) {
                let enabled_sub = self.nodes_between_kinds(&[src_kind], &[sink_kind], true);
                r.on = !enabled_sub.is_empty();
                if let Some(tx_node) = self.nodes.iter().find(|n| n.id == legacy_tx_id)
                    && (!r.on || enabled_sub.contains(legacy_tx_id))
                {
                    r.translate = tx_node
                        .settings
                        .get("translate")
                        .and_then(Value::as_bool)
                        .unwrap_or(r.translate);
                    if tab.is_none() {
                        tab = tx_node.settings.get("tab").and_then(Value::as_str).map(str::to_owned);
                    }
                } else {
                    // Derive `route.translate` from any `core.translate` node on the route's
                    // enabled path (or structural path when off). On a 2-translate canonical graph
                    // (`tx.send`/`tx.receive`), a route with a structural path that bypasses all
                    // translation nodes derives `translate = false`.
                    let path_nodes = if !enabled_sub.is_empty() {
                        enabled_sub
                    } else {
                        self.nodes_between_kinds(&[src_kind], &[sink_kind], false)
                    };
                    let mut saw_tx = false;
                    let mut any_translate = false;
                    for n in &self.nodes {
                        if n.kind == "core.translate"
                            && path_nodes.contains(&n.id)
                            && let Some(val) = n.settings.get("translate").and_then(Value::as_bool)
                        {
                            saw_tx = true;
                            any_translate |= val;
                            if tab.is_none() {
                                tab = n.settings.get("tab").and_then(Value::as_str).map(str::to_owned);
                            }
                        }
                    }
                    if saw_tx {
                        r.translate = any_translate;
                    } else if !path_nodes.is_empty()
                        && self.nodes.iter().any(|n| n.id == lane_tx_id)
                    {
                        r.translate = false;
                    }
                }
            }
        }
        if tab.is_none() {
            tab = self
                .nodes
                .iter()
                .filter(|n| n.kind == "core.translate")
                .find_map(|n| n.settings.get("tab").and_then(Value::as_str).map(str::to_owned));
        }

        let file_bits = self.derive_files();
        (routes, file_bits, tab)
    }

    /// Derives runtime `Project.files` bitmasks (`[mic, chat, speaker, ocr]`) purely from the
    /// graph, covering canonical `out.file.<source>.<fmt>` nodes, standalone explicitly-added
    /// file outputs, and template/custom `core.file.*` nodes (such as `tpl.srt`).
    pub fn derive_files(&self) -> [u8; 4] {
        let mut bits = [0; 4];
        self.visit_recordings(|slot, bit, _| bits[slot] |= bit);
        bits
    }

    /// Only the cards and paths that supply an active recording slot.
    pub fn recording_nodes(&self, files: &[u8; 4]) -> BTreeSet<String> {
        let mut live = BTreeSet::new();
        self.visit_recordings(|slot, bit, nodes| {
            if files[slot] & bit != 0 {
                live.extend(nodes);
            }
        });
        live
    }

    // Only the authorized path to this particular file can use the recording
    // exception. Disabled edges elsewhere, including Chatbox, stay disabled.
    // Every plugin stage along the chain must be enabled and executable so the
    // file worker never falls back to recording untransformed text.
    fn plugin_recording_nodes(&self, target: &str, slot: usize) -> Option<BTreeSet<String>> {
        let leaf = self.plugin_routes().find(|r| {
            files::SOURCES.get(slot) == Some(&r.source())
                && r.recording_nodes_for(target).is_some()
        })?;
        self.assemble_stage_chain(leaf.clone())?;
        leaf.recording_nodes_for(target)
    }

    fn visit_recordings(&self, mut visit: impl FnMut(usize, u8, BTreeSet<String>)) {
        for n in &self.nodes {
            let Some((_, _, bit, port_kind)) = FILE_FORMATS.iter().find(|(_, kind, ..)| *kind == n.kind) else {
                continue;
            };
            if !self.node_is_enabled_in_graph(&n.id) {
                continue;
            }
            let is_audio = *port_kind == PortKind::Audio;
            let input_nodes = |slot| {
                if let Some(nodes) = self.plugin_recording_nodes(&n.id, slot) {
                    return nodes;
                }
                self.nodes_between(
                    |m| Some(m.kind.as_str()) == source_kind_for_index(slot),
                    |m| m.id == n.id,
                    |id| self.node_is_enabled_in_graph(id),
                    GraphEdge::is_enabled,
                )
            };
            if let Some(rest) = n.id.strip_prefix("out.file.")
                && let Some((source, fmt)) = rest.split_once('.')
                && let Some(src_idx) = files::SOURCES.iter().position(|s| *s == source)
                && FILE_FORMATS.iter().any(|(f, k, ..)| *f == fmt && *k == n.kind)
            {
                if is_audio && src_idx >= 2 {
                    continue;
                }
                let legacy_tx = match src_idx {
                    0 => "tx.mic",
                    1 => "tx.chat",
                    2 => "tx.speaker",
                    _ => "tx.ocr",
                };
                let shared_tx = if src_idx < 2 { "tx.send" } else { "tx.receive" };
                let direct_up = match src_idx {
                    0 => "asr.mic",
                    1 => "in.chat",
                    2 => "asr.speaker",
                    _ => "in.ocr",
                };
                let expected_upstream = if is_audio {
                    "tts.self"
                } else if self.nodes.iter().any(|m| m.id == legacy_tx) {
                    legacy_tx
                } else if self.nodes.iter().any(|m| m.id == shared_tx) {
                    if !self.is_reachable(shared_tx, &n.id) && self.is_reachable(direct_up, &n.id) {
                        direct_up
                    } else {
                        shared_tx
                    }
                } else {
                    shared_tx
                };
                let upstream_chain: &[&str] = match (src_idx, is_audio) {
                    (0, false) => &["in.mic", "asr.mic", "tx.send", "tx.mic"],
                    (1, false) => &["in.chat", "tx.send", "tx.chat"],
                    (2, false) => &["in.speaker", "asr.speaker", "tx.receive", "tx.speaker"],
                    (3, false) => &["in.ocr", "tx.receive", "tx.ocr"],
                    (0, true) => &["in.mic", "asr.mic", "tx.send", "tx.mic", "tts.self"],
                    (1, true) => &["in.chat", "tx.send", "tx.chat", "tts.self"],
                    _ => &[],
                };
                let is_standalone =
                    n.settings.get("standalone").and_then(Value::as_bool) == Some(true);
                let nodes = if self.nodes.iter().any(|m| m.id == expected_upstream) {
                    let Some(root) = upstream_chain.first() else { continue };
                    let mut upstream = self.canonical_recording_nodes(root, expected_upstream, upstream_chain);
                    if upstream.is_empty() {
                        continue;
                    }
                    let downstream = self.nodes_between(
                        |m| m.id == expected_upstream,
                        |m| m.id == n.id,
                        |id| self.node_is_enabled_in_graph(id),
                        GraphEdge::is_enabled,
                    );
                    if downstream.is_empty() {
                        continue;
                    }
                    upstream.extend(downstream);
                    upstream
                } else if is_standalone {
                    BTreeSet::from([n.id.clone()])
                } else {
                    input_nodes(src_idx)
                };
                if !nodes.is_empty() {
                    visit(src_idx, *bit, nodes);
                }
            } else {
                for slot in 0..if is_audio { 2 } else { 4 } {
                    let nodes = input_nodes(slot);
                    if !nodes.is_empty() {
                        visit(slot, *bit, nodes);
                    }
                }
            }
        }
    }

    /// Returns true if any non-canonical `core.file.*` node currently supplies `(src_idx, bit)`.
    pub fn has_active_non_canonical_file(&self, src_idx: usize, bit: u8) -> bool {
        let Some((_, target_kind, _, port_kind)) = FILE_FORMATS.iter().find(|(_, _, b, _)| *b == bit) else {
            return false;
        };
        let is_audio = *port_kind == PortKind::Audio;
        if is_audio && src_idx >= 2 {
            return false;
        }
        let Some(src_kind) = source_kind_for_index(src_idx) else {
            return false;
        };
        self.nodes.iter().any(|n| {
            !n.id.starts_with("out.file.")
                && n.kind == *target_kind
                && self.node_is_enabled_in_graph(&n.id)
                && (self.plugin_recording_nodes(&n.id, src_idx).is_some()
                    || self.nodes.iter().any(|m| m.kind == src_kind && self.has_enabled_path_in_graph(&m.id, &n.id)))
        })
    }

    fn bfs_reaches<FEdge, FNode>(&self, start_id: &str, target_id: &str, allow_edge: FEdge, allow_node: FNode) -> bool
    where
        FEdge: Fn(&GraphEdge) -> bool,
        FNode: Fn(&str) -> bool,
    {
        if !allow_node(start_id) || !allow_node(target_id) {
            return false;
        }
        if start_id == target_id {
            return true;
        }
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        visited.insert(start_id);
        queue.push_back(start_id);
        while let Some(cur) = queue.pop_front() {
            for e in &self.edges {
                if e.from[0] == cur && allow_edge(e) {
                    let next = e.to[0].as_str();
                    if !allow_node(next) {
                        continue;
                    }
                    if next == target_id {
                        return true;
                    }
                    if visited.insert(next) {
                        queue.push_back(next);
                    }
                }
            }
        }
        false
    }

    /// Returns true if `target_id` is reachable from `start_id` following enabled directed edges only.
    pub fn is_reachable_enabled(&self, start_id: &str, target_id: &str) -> bool {
        self.bfs_reaches(start_id, target_id, GraphEdge::is_enabled, |_| true)
    }

    /// Returns true if any enabled root/source node (no incoming enabled edges) can reach
    /// `target_id` along enabled edges without passing through `guard_id`.
    fn has_enabled_source_bypass(&self, guard_id: &str, target_id: &str) -> bool {
        if guard_id == target_id {
            return false;
        }
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        visited.insert(target_id);
        queue.push_back(target_id);
        while let Some(cur) = queue.pop_front() {
            let mut has_enabled_in = false;
            for e in &self.edges {
                if e.to[0] == cur && e.is_enabled() {
                    has_enabled_in = true;
                    let prev = e.from[0].as_str();
                    if prev == guard_id {
                        continue;
                    }
                    if visited.insert(prev) {
                        queue.push_back(prev);
                    }
                }
            }
            if !has_enabled_in && cur != guard_id {
                return true;
            }
        }
        false
    }

    /// Returns true if any active `requiredGuard` node feeding a public sink (`core.chatbox` /
    /// `core.output`) along enabled edges is bypassed by another enabled path into that sink.
    pub(crate) fn has_public_sink_guard_bypass(&self) -> bool {
        for sink in &self.nodes {
            if !is_public_sink_kind(&sink.kind) {
                continue;
            }
            for guard in &self.nodes {
                if guard.is_required_guard()
                    && guard.id != sink.id
                    && self.is_reachable_enabled(&guard.id, &sink.id)
                    && self.has_enabled_source_bypass(&guard.id, &sink.id)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Returns true if `target_id` is reachable from `start_id` following directed edges.
    pub fn is_reachable(&self, start_id: &str, target_id: &str) -> bool {
        self.bfs_reaches(start_id, target_id, |_| true, |_| true)
    }

    /// Returns true if `target_id` is reachable from `start_id` following directed edges
    /// without passing through `excluded_id`.
    fn is_reachable_without(&self, start_id: &str, target_id: &str, excluded_id: &str) -> bool {
        self.bfs_reaches(start_id, target_id, |_| true, |id| id != excluded_id)
    }

    /// Detects any directed path from a private/incoming source (`core.speaker`, `core.ocr`, or a
    /// receiver-side `text.input` plugin node) to a public VRChat output (`core.chatbox`,
    /// `core.output`, and speech synthesis `core.tts.*` for plugin inputs; ADR-022 / ADR-034).
    pub fn find_private_to_public_path(&self) -> Option<(String, String)> {
        let by_id: HashMap<&str, &GraphNode> = self.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        for src in self.nodes.iter().filter(|n| is_private_source_node(n)) {
            let blocks_speech = is_plugin_input_node(src);
            let mut visited = BTreeSet::new();
            let mut queue = VecDeque::new();
            visited.insert(src.id.as_str());
            queue.push_back(src.id.as_str());
            while let Some(cur) = queue.pop_front() {
                for e in &self.edges {
                    if e.from[0] == cur {
                        let next = e.to[0].as_str();
                        if let Some(dst) = by_id.get(next)
                            && (is_public_sink_kind(&dst.kind)
                                || (blocks_speech && runtimes::is_speech(&dst.kind)))
                        {
                            return Some((src.kind.clone(), dst.kind.clone()));
                        }
                        if visited.insert(next) {
                            queue.push_back(next);
                        }
                    }
                }
            }
        }
        None
    }

    fn has_any_cycle(&self) -> bool {
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
        for e in &self.edges {
            adjacency.entry(e.from[0].as_str()).or_default().push(e.to[0].as_str());
        }
        let mut color: HashMap<&str, u8> = HashMap::new();
        for n in &self.nodes {
            if has_cycle(n.id.as_str(), &adjacency, &mut color) {
                return true;
            }
        }
        false
    }

    /// Extracts route/file/tab state implied by a canonical graph's nodes and edges so
    /// `matches_canonical_structure` can compare it against `FreeGraph::canonical`
    /// (or `canonical_legacy_four_tx` for saved pre-multi-input plans).
    pub fn implied_state(&self) -> Option<(RouteSwitches, [u8; 4], String)> {
        let (routes, file_bits, tab) = self.derive_runtime_state(&RouteSwitches::default());
        let has_new = self.nodes.iter().any(|n| n.id == "tx.send")
            && self.nodes.iter().any(|n| n.id == "tx.receive");
        let has_legacy = ["tx.mic", "tx.chat", "tx.speaker", "tx.ocr"]
            .iter()
            .all(|tx_id| self.nodes.iter().any(|n| n.id == *tx_id));
        if !has_new && !has_legacy {
            return None;
        }
        Some((routes, file_bits, tab.unwrap_or_else(|| "1".to_owned())))
    }

    /// Returns true if this graph's nodes and edges match the canonical projection of its own
    /// implied route/file/tab state (independent of array order or explicit `enabled: true`).
    pub fn matches_canonical_structure(&self) -> bool {
        let Some((routes, file_bits, tab)) = self.implied_state() else {
            return false;
        };
        let expected = if self.has_legacy_four_tx_nodes() {
            Self::canonical_legacy_four_tx(&routes, &tab, file_bits, &self.coordinates())
        } else {
            Self::canonical(&routes, &tab, file_bits, &self.coordinates())
        };
        if self.nodes.len() != expected.nodes.len() || self.edges.len() != expected.edges.len() {
            return false;
        }
        // The consent record is independent of the wiring.
        let mut nodes = self.nodes.clone();
        for node in &mut nodes {
            if node.consent_confirmed() {
                node.settings.remove("consentConfirmed");
                node.settings.remove("consentVersion");
            }
        }
        // Which runtime a node has is no part of the structure either.
        Self::without_runtimes(&mut nodes);
        let mut actual_nodes: Vec<&GraphNode> = nodes.iter().collect();
        let mut expected_nodes: Vec<&GraphNode> = expected.nodes.iter().collect();
        actual_nodes.sort_by(|a, b| a.id.cmp(&b.id));
        expected_nodes.sort_by(|a, b| a.id.cmp(&b.id));
        if actual_nodes != expected_nodes {
            return false;
        }
        fn normalize_edges(edges: &[GraphEdge]) -> Vec<(&str, &str, &str, &str, bool)> {
            let mut list: Vec<(&str, &str, &str, &str, bool)> = edges
                .iter()
                .map(|e| {
                    // Accept legacy Stage 1 canonical OCR edge (`tx.ocr:text -> out.caption:text`)
                    // alongside Stage 2 (`tx.ocr:text -> out.caption:translated`).
                    let to_port = if e.from[0] == "tx.ocr"
                        && e.from[1] == "text"
                        && e.to[0] == "out.caption"
                        && e.to[1] == "text"
                    {
                        "translated"
                    } else {
                        e.to[1].as_str()
                    };
                    (e.from[0].as_str(), e.from[1].as_str(), e.to[0].as_str(), to_port, e.is_enabled())
                })
                .collect();
            list.sort();
            list
        }
        normalize_edges(&self.edges) == normalize_edges(&expected.edges)
    }

    /// Validates structural integrity and safety invariants: known node kinds, unique node IDs,
    /// valid typed endpoints, bounded coordinates, acyclicity, chatbox guard integrity,
    /// no private-source to public-sink leak, no automatic cloud/model fallback, and valid
    /// optional `templateOrigin` metadata. Returns unknown node kinds separately when present so
    /// the caller can treat third-party declarations as read-only unresolved plans.
    pub fn validate(&self) -> Result<(), GraphValidationError> {
        if let Some(origin) = &self.template_origin {
            if origin.id.trim().is_empty()
                || origin.id.chars().count() > 64
                || origin.id.chars().any(char::is_control)
            {
                return Err(GraphValidationError::Invalid("invalid template origin id".into()));
            }
            if origin.version == 0 {
                return Err(GraphValidationError::Invalid("template origin version must be >= 1".into()));
            }
        }
        let mut unknown = Vec::new();
        let mut seen = BTreeSet::new();
        let mut by_id: HashMap<&str, &GraphNode> = HashMap::new();
        let mut avatar_list = None;
        for node in &self.nodes {
            if !is_known_kind(&node.kind) {
                unknown.push(node.kind.clone());
                continue;
            }
            if node.kind == "core.avatar_link" {
                // Absence is part of the comparison, even when the first node has no list.
                let list = node.settings.get("phrases");
                if *avatar_list.get_or_insert(list) != list
                    || list.is_some_and(|value| !value.as_array().is_some_and(|items| items.len() <= 32 && items.iter().all(Value::is_string)))
                {
                    return Err(GraphValidationError::Invalid("invalid avatar phrases".into()));
                }
            }
            if node.id.is_empty() || !seen.insert(node.id.as_str()) {
                return Err(GraphValidationError::Invalid("duplicate or empty node id".into()));
            }
            if !(-50_000..=50_000).contains(&node.xy[0]) || !(-50_000..=50_000).contains(&node.xy[1]) {
                return Err(GraphValidationError::Invalid("node coordinate out of range".into()));
            }
            if node.kind == "core.chatbox"
                && node.settings.get("guard").and_then(Value::as_str) != Some("confirm_and_filter")
            {
                return Err(GraphValidationError::Invalid("chatbox guard cannot be disabled".into()));
            }
            // Permission for a plugin can never be represented by a plan's consent fields.
            if node.kind == "core.plugin"
                && (node.settings.contains_key("consentConfirmed") || node.settings.contains_key("consentVersion"))
            {
                return Err(GraphValidationError::Invalid("plugin consent must be device-local".into()));
            }
            if node.kind == "core.plugin" && node.explicit_enabled() == Some(true) && !self.programs.contains_key(&node.id) {
                return Err(GraphValidationError::Invalid(
                    "plugin node cannot be enabled without plugin registry and consent store".into(),
                ));
            }
            if node.settings.get("bypassGuard").and_then(Value::as_bool) == Some(true) {
                return Err(GraphValidationError::Invalid("safety guard bypass is forbidden".into()));
            }
            if node.settings.get("autoSwitchCloud").and_then(Value::as_bool) == Some(true)
                || node.settings.get("autoDownloadModel").and_then(Value::as_bool) == Some(true)
            {
                return Err(GraphValidationError::Invalid("automatic cloud or model fallback is forbidden".into()));
            }
            if node.kind == TEXT_REPLACE_KIND
                && node.text_use_regex()
                && !node.text_find().is_empty()
                && let Err(err) = crate::controller::messages::regex_lite::validate_regex_pattern(node.text_find())
            {
                return Err(GraphValidationError::Invalid(format!("invalid regex in {}: {}", node.id, err)));
            }
            if node.kind == FILE_APPEND_KIND
                && let Some(raw) = node.settings.get("appendFile").and_then(Value::as_str)
                && let Err(reason) = crate::controller::messages::local_sinks::validate_append_file_name(raw)
            {
                return Err(GraphValidationError::Invalid(format!("{}: {reason}", node.id)));
            }
            if node.kind == OSC_SEND_KIND {
                if let Some(raw) = node.settings.get("oscHost").and_then(Value::as_str)
                    && let Err(reason) = crate::controller::messages::local_sinks::validate_local_osc_host(raw)
                {
                    return Err(GraphValidationError::Invalid(format!("{}: {reason}", node.id)));
                }
                if let Some(raw) = node.settings.get("oscAddress").and_then(Value::as_str)
                    && let Err(reason) = crate::controller::messages::local_sinks::validate_osc_address(raw)
                {
                    return Err(GraphValidationError::Invalid(format!("{}: {reason}", node.id)));
                }
                if let Some(port) = node.settings.get("oscPort").and_then(Value::as_u64)
                    && !(1..=65535).contains(&port)
                {
                    return Err(GraphValidationError::Invalid(format!("{}: oscPort must be in 1..=65535", node.id)));
                }
            }
            by_id.insert(node.id.as_str(), node);
        }
        if !unknown.is_empty() {
            return Err(GraphValidationError::UnknownKinds(unknown));
        }
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut seen_single_inputs: BTreeSet<(&str, &str)> = BTreeSet::new();
        for edge in &self.edges {
            if edge.from[0] == edge.to[0] {
                return Err(GraphValidationError::Invalid("edge cannot connect a node to itself".into()));
            }
            let from_node = by_id
                .get(edge.from[0].as_str())
                .ok_or_else(|| GraphValidationError::Invalid("edge references missing source node".into()))?;
            let to_node = by_id
                .get(edge.to[0].as_str())
                .ok_or_else(|| GraphValidationError::Invalid("edge references missing target node".into()))?;
            let (_, out_ports) = ports_for_node(from_node);
            let (in_ports, _) = ports_for_node(to_node);
            let from_port = out_ports
                .iter()
                .find(|p| p.id == edge.from[1])
                .ok_or_else(|| GraphValidationError::Invalid("edge references unknown output port".into()))?;
            let to_port = in_ports
                .iter()
                .find(|p| p.id == edge.to[1])
                .ok_or_else(|| GraphValidationError::Invalid("edge references unknown input port".into()))?;
            if from_port.kind != to_port.kind {
                return Err(GraphValidationError::Invalid("edge connects incompatible port types".into()));
            }
            if to_port.cardinality == PortCardinality::Single
                && !seen_single_inputs.insert((to_node.id.as_str(), to_port.id))
            {
                return Err(GraphValidationError::Invalid(format!(
                    "single-input port {}:{} cannot accept multiple incoming edges",
                    to_node.id, to_port.id
                )));
            }
            adjacency.entry(from_node.id.as_str()).or_default().push(to_node.id.as_str());
        }
        // Acyclicity check (3-color DFS).
        let mut color: HashMap<&str, u8> = HashMap::new();
        for id in by_id.keys() {
            if has_cycle(id, &adjacency, &mut color) {
                return Err(GraphValidationError::Invalid("graph contains a cycle".into()));
            }
        }
        // Safety invariant: no private/incoming source may feed a public VRChat output.
        if let Some((src, dst)) = self.find_private_to_public_path() {
            return Err(GraphValidationError::Invalid(format!(
                "private source {src} cannot connect to public output {dst}"
            )));
        }
        // Safety invariant: once a required guard feeds a public sink along enabled edges, no
        // parallel enabled path into that sink may bypass it.
        if self.has_public_sink_guard_bypass() {
            return Err(GraphValidationError::Invalid(
                "required safety guard cannot be bypassed by a parallel public-sink path".into(),
            ));
        }
        Ok(())
    }

    /// Returns node IDs in coordinate-independent logical order (Report C §3):
    /// outgoing inputs (mic, chat), outgoing processing & outputs, then incoming inputs
    /// (speaker, ocr), incoming processing & outputs, then file outputs, then user-added nodes.
    pub fn logical_order(&self) -> Vec<String> {
        let rank = |id: &str| -> (u8, usize) {
            const FIXED: &[&str] = &[
                "in.mic",
                "asr.mic",
                "tx.mic",
                "in.chat",
                "tx.chat",
                "tx.send",
                "out.chatbox",
                "tts.self",
                "rvc.self",
                "out.audio",
                "in.speaker",
                "asr.speaker",
                "tx.speaker",
                "in.ocr",
                "tx.ocr",
                "tx.receive",
                "out.caption",
            ];
            if let Some(pos) = FIXED.iter().position(|known| *known == id) {
                return (0, pos);
            }
            if id.starts_with("out.file.") {
                return (1, 0);
            }
            (2, 0)
        };
        let mut ids: Vec<String> = self.nodes.iter().map(|n| n.id.clone()).collect();
        ids.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
        ids
    }
}

fn has_cycle<'a>(node: &'a str, adj: &HashMap<&'a str, Vec<&'a str>>, color: &mut HashMap<&'a str, u8>) -> bool {
    match color.get(node).copied().unwrap_or(0) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    color.insert(node, 1);
    if let Some(nexts) = adj.get(node) {
        for next in nexts {
            if has_cycle(next, adj, color) {
                return true;
            }
        }
    }
    color.insert(node, 2);
    false
}

/// Failure modes of [`FreeGraph::validate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphValidationError {
    UnknownKinds(Vec<String>),
    Invalid(String),
}

/// Bundled workflow templates (2026-12-19 decision: 5 templates + Empty workflow).
///
/// Templates use the exact same Schema 3 [`FreeGraph`] format as user-created workflows,
/// never embed machine-specific device names, start with every node OFF, and preserve all
/// consent and safety-guard invariants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkflowTemplate {
    CaptionOnly,
    CaptionAndSpeech,
    Listening,
    Streaming,
    TalkAi,
    Empty,
}

/// Current bundled template revision recorded in `templateOrigin.version`.
pub const BUNDLED_TEMPLATE_VERSION: u32 = 1;

impl WorkflowTemplate {
    pub const ALL: [Self; 6] = [
        Self::CaptionOnly,
        Self::CaptionAndSpeech,
        Self::Listening,
        Self::Streaming,
        Self::TalkAi,
        Self::Empty,
    ];

    /// Stable identifier and version recorded in `templateOrigin` for bundled templates.
    /// Returns `None` for [`WorkflowTemplate::Empty`].
    pub fn origin(self) -> Option<TemplateOrigin> {
        let id = match self {
            Self::CaptionOnly => "builtin.caption_only",
            Self::CaptionAndSpeech => "builtin.caption_and_speech",
            Self::Listening => "builtin.listening",
            Self::Streaming => "builtin.streaming",
            Self::TalkAi => "builtin.talk_ai",
            Self::Empty => return None,
        };
        Some(TemplateOrigin {
            id: id.to_owned(),
            version: BUNDLED_TEMPLATE_VERSION,
        })
    }

    /// Builds a fresh Schema 3 [`FreeGraph`] from this template. Every node starts OFF
    /// (`enabled: false`), machine-specific device bindings are omitted (resolving to defaults),
    /// consent-requiring nodes never pre-populate `consentConfirmed`, and bundled templates
    /// record their [`TemplateOrigin`] (`None` for [`WorkflowTemplate::Empty`]).
    pub fn build_graph(self, tab: &str) -> FreeGraph {
        let mut g = FreeGraph {
            template_origin: self.origin(),
            ..FreeGraph::default()
        };
        let make = |id: &str, kind: &str, xy: [i32; 2], extra: &[(&str, Value)]| -> GraphNode {
            let mut settings = BTreeMap::new();
            settings.insert("enabled".into(), json!(false));
            if kind == "core.chatbox" {
                settings.insert("guard".into(), json!("confirm_and_filter"));
            }
            for (k, v) in extra {
                settings.insert((*k).to_owned(), v.clone());
            }
            GraphNode { id: id.to_owned(), kind: kind.to_owned(), version: GraphNode::version_for(kind), xy, settings }
        };
        // Template nodes all start OFF (`enabled: false`), while edges remain structurally enabled
        // so turning template nodes ON activates the existing wiring without having to rewire.
        let off_edge = |from_n: &str, from_p: &str, to_n: &str, to_p: &str| GraphEdge {
            from: [from_n.to_owned(), from_p.to_owned()],
            to: [to_n.to_owned(), to_p.to_owned()],
            enabled: None,
        };

        match self {
            Self::CaptionOnly => {
                g.nodes = vec![
                    make("tpl.mic", "core.mic", [40, 80], &[]),
                    make("tpl.asr", "core.asr", [380, 80], &[]),
                    make("tpl.tx", "core.translate", [720, 80], &[("tab", json!(tab)), ("translate", json!(true))]),
                    make("tpl.caption", "core.caption", [1060, 80], &[]),
                ];
                g.edges = vec![
                    off_edge("tpl.mic", "audio", "tpl.asr", "audio"),
                    off_edge("tpl.asr", "text", "tpl.tx", "text"),
                    off_edge("tpl.asr", "text", "tpl.caption", "text"),
                    off_edge("tpl.tx", "text", "tpl.caption", "translated"),
                ];
            }
            Self::CaptionAndSpeech => {
                g.nodes = vec![
                    make("tpl.mic", "core.mic", [40, 80], &[]),
                    make("tpl.asr", "core.asr", [380, 80], &[]),
                    make("tpl.tx", "core.translate", [720, 80], &[("tab", json!(tab)), ("translate", json!(true))]),
                    make("tpl.caption", "core.caption", [1060, 40], &[]),
                    make("tpl.chatbox", "core.chatbox", [1060, 210], &[]),
                    make("tpl.voicevox", "core.tts.voicevox_core", [1060, 360], &[]),
                    make("tpl.vmic", "core.output", [1400, 360], &[]),
                ];
                g.edges = vec![
                    off_edge("tpl.mic", "audio", "tpl.asr", "audio"),
                    off_edge("tpl.asr", "text", "tpl.tx", "text"),
                    off_edge("tpl.asr", "text", "tpl.caption", "text"),
                    off_edge("tpl.tx", "text", "tpl.caption", "translated"),
                    off_edge("tpl.tx", "text", "tpl.chatbox", "text"),
                    off_edge("tpl.tx", "text", "tpl.voicevox", "text"),
                    off_edge("tpl.voicevox", "audio", "tpl.vmic", "audio"),
                ];
            }
            Self::Listening => {
                g.nodes = vec![
                    make("tpl.speaker", "core.speaker", [40, 80], &[]),
                    make("tpl.asr", "core.asr", [380, 80], &[]),
                    make("tpl.tx", "core.translate", [720, 80], &[("tab", json!(tab)), ("translate", json!(true))]),
                    make("tpl.caption", "core.caption", [1060, 80], &[]),
                ];
                g.edges = vec![
                    off_edge("tpl.speaker", "audio", "tpl.asr", "audio"),
                    off_edge("tpl.asr", "text", "tpl.tx", "text"),
                    off_edge("tpl.asr", "text", "tpl.caption", "text"),
                    off_edge("tpl.tx", "text", "tpl.caption", "translated"),
                ];
            }
            Self::Streaming => {
                g.nodes = vec![
                    make("tpl.mic", "core.mic", [40, 60], &[]),
                    make("tpl.asr", "core.asr", [380, 60], &[]),
                    make("tpl.tx", "core.translate", [720, 60], &[("tab", json!(tab)), ("translate", json!(true))]),
                    make("tpl.caption", "core.caption", [1060, 40], &[]),
                    make("tpl.srt", "core.file.srt", [1060, 210], &[]),
                    make("tpl.chat", "core.chat", [380, 350], &[]),
                    make("tpl.irodori", "core.tts.speechcpp", [720, 350], &[]),
                    make("tpl.speaker_out", "core.speaker_output", [1060, 350], &[]),
                ];
                g.edges = vec![
                    off_edge("tpl.mic", "audio", "tpl.asr", "audio"),
                    off_edge("tpl.asr", "text", "tpl.tx", "text"),
                    off_edge("tpl.asr", "text", "tpl.caption", "text"),
                    off_edge("tpl.tx", "text", "tpl.caption", "translated"),
                    off_edge("tpl.tx", "text", "tpl.srt", "text"),
                    off_edge("tpl.chat", "text", "tpl.irodori", "text"),
                    off_edge("tpl.irodori", "audio", "tpl.speaker_out", "audio"),
                ];
            }
            Self::TalkAi => {
                g.nodes = vec![
                    make("tpl.mic", "core.mic", [40, 100], &[]),
                    make("tpl.talk_ai", "core.talk_ai", [380, 100], &[]),
                    make("tpl.speaker_out", "core.speaker_output", [740, 60], &[]),
                    make("tpl.caption", "core.caption", [740, 220], &[]),
                ];
                g.edges = vec![
                    off_edge("tpl.mic", "audio", "tpl.talk_ai", "audio"),
                    off_edge("tpl.talk_ai", "audio", "tpl.speaker_out", "audio"),
                    off_edge("tpl.talk_ai", "text", "tpl.caption", "text"),
                ];
            }
            Self::Empty => {}
        }
        g
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimasel_input_is_an_input_text_source_starts_off_and_old_output_kind_is_rejected() {
        let mut g = FreeGraph::default();
        let trimasel = g.add_node(TRIMASEL_INPUT_KIND, [0, 0]).unwrap();
        let tx = g.add_node("core.translate", [200, 0]).unwrap();
        let tts = g.add_node("core.tts.speechcpp", [400, 0]).unwrap();
        let chat = g.add_node("core.chat", [0, 120]).unwrap();

        assert_eq!(category_for_kind(TRIMASEL_INPUT_KIND), NodeCategory::Input);
        let (in_ports, out_ports) = ports_for_kind(TRIMASEL_INPUT_KIND);
        assert!(in_ports.is_empty());
        assert_eq!(out_ports.len(), 1);
        assert_eq!(out_ports[0].id, "text");
        assert_eq!(out_ports[0].kind, PortKind::Text);

        // Starts disabled; cannot receive incoming wires.
        assert!(!g.has_enabled_trimasel_input());
        assert!(!g.node_is_enabled_in_graph(&trimasel));
        assert!(g.connect_ports(&chat, "text", &trimasel, "text").is_err());

        // Direct text -> TTS yields original speech once enabled; via translate yields translated.
        g.connect_ports(&trimasel, "text", &tts, "text").unwrap();
        assert_eq!(g.speech_input_for_node(&trimasel, &tts), "off");
        g.set_node_enabled(&trimasel, true).unwrap();
        assert!(g.has_enabled_trimasel_input());
        assert_eq!(g.enabled_trimasel_input_ids(), vec![trimasel.clone()]);
        assert_eq!(g.speech_input_for_node(&trimasel, &tts), "original");

        g.disconnect_edge(&trimasel, "text", &tts, "text").unwrap();
        g.connect_ports(&trimasel, "text", &tx, "text").unwrap();
        g.connect_ports(&tx, "text", &tts, "text").unwrap();
        assert_eq!(g.speech_input_for_node(&trimasel, &tts), "translated");
        assert!(g.validate().is_ok());

        // Legacy abolished output kind `core.trimasel` is rejected as an unknown kind.
        assert!(!is_known_kind("core.trimasel"));
        assert!(!ADDABLE_NODE_KINDS.contains(&"core.trimasel"));
        let mut legacy = FreeGraph::default();
        legacy.nodes.push(GraphNode {
            id: "legacy.trimasel".into(),
            kind: "core.trimasel".into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        });
        assert_eq!(
            legacy.validate(),
            Err(GraphValidationError::UnknownKinds(vec!["core.trimasel".into()]))
        );
    }

    #[test]
    fn avatar_phrase_lists_must_be_present_on_all_nodes_or_none() {
        let mut graph = FreeGraph::default();
        for _ in 0..2 { graph.add_node("core.avatar_link", [0, 0]).unwrap(); }
        assert!(graph.validate().is_ok());
        graph.nodes[0].settings.insert("phrases".into(), json!(["one"]));
        assert!(graph.validate().is_err());
        graph.nodes.reverse();
        assert!(graph.validate().is_err());
        graph.set_avatar_phrase(1, "one".into());
        assert!(graph.validate().is_ok());
        graph.nodes[0].settings.insert("phrases".into(), json!(["other"]));
        assert!(graph.validate().is_err());
    }

    #[test]
    fn avatar_phrases_keep_their_slots_across_nodes_and_are_local_to_a_workflow() {
        let mut graph = FreeGraph::default();
        let first = graph.add_node("core.avatar_link", [0, 0]).unwrap();
        graph.set_avatar_phrase(2, "two".into());
        let other = graph.clone();
        graph.add_node("core.avatar_link", [1, 1]).unwrap();
        graph.set_avatar_phrase(1, "one".into());
        graph.remove_node(&first).unwrap();
        assert_eq!(graph.avatar_phrases(), &[json!("one"), json!("two")]);
        assert_eq!(other.avatar_phrases(), &[json!(""), json!("two")]);
        assert!(graph.validate().is_ok());
        graph.nodes[0].settings.insert("phrases".into(), json!(vec![""; 33]));
        assert!(graph.validate().is_err());
    }

    #[test]
    fn canonical_graph_validates_and_preserves_saved_coordinates() {
        let mut saved = HashMap::new();
        saved.insert("tx.send".to_owned(), [612, 96]);
        let graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [files::TXT, 0, files::SRT, 0], &saved);
        assert!(graph.validate().is_ok());
        assert_eq!(graph.coordinates().get("tx.send"), Some(&[612, 96]));
        assert!(graph.nodes.iter().any(|n| n.id == "out.file.mic.txt"));
        assert!(graph.nodes.iter().any(|n| n.id == "out.file.speaker.srt"));
    }

    #[test]
    fn validation_rejects_type_mismatch_and_cycles_and_reports_unknown_kinds() {
        let mut graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        // Type mismatch: Audio output -> Text input.
        let mut mismatch = graph.clone();
        mismatch.edges.push(edge("in.mic", "audio", "out.chatbox", "text", true));
        assert!(matches!(mismatch.validate(), Err(GraphValidationError::Invalid(_))));

        // Cycle: tx.send -> g1 -> tx.send.
        let mut cyclic = graph.clone();
        let g1 = cyclic.add_node("core.glossary", [500, 300]).unwrap();
        cyclic.edges.push(edge("tx.send", "text", &g1, "text", true));
        cyclic.edges.push(edge(&g1, "text", "tx.send", "text", true));
        assert!(matches!(cyclic.validate(), Err(GraphValidationError::Invalid(_))));

        // Unknown node kind must report UnknownKinds so the plan stays read-only.
        graph.nodes.push(GraphNode {
            id: "ext.1".into(),
            kind: "external.demo".into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        });
        assert_eq!(graph.validate(), Err(GraphValidationError::UnknownKinds(vec!["external.demo".into()])));
    }

    #[test]
    fn logical_order_is_independent_of_canvas_coordinates() {
        let mut moved = HashMap::new();
        moved.insert("in.mic".into(), [1800, 900]);
        moved.insert("out.caption".into(), [10, 10]);
        let a = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        let b = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &moved);
        assert_eq!(a.logical_order(), b.logical_order());
        assert_eq!(a.logical_order().first().map(String::as_str), Some("in.mic"));
    }

    #[test]
    fn add_connect_replace_and_fanout_follow_port_cardinality_rules() {
        let mut graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        let g1 = graph.add_node("core.glossary", [500, 300]).unwrap();
        let g2 = graph.add_node("core.glossary", [820, 300]).unwrap();
        let srt = graph.add_node("core.file.srt", [1140, 300]).unwrap();
        let plugin = graph.add_node("core.plugin", [1140, 460]).unwrap();

        // Output fan-out: tx.send feeds both g1 and g2.
        assert_eq!(graph.connect_ports("tx.send", "text", &g1, "text"), Ok(ConnectOutcome::Added));
        assert_eq!(graph.connect_ports("tx.send", "text", &g2, "text"), Ok(ConnectOutcome::Added));
        assert_eq!(graph.connect_ports(&g1, "text", &srt, "text"), Ok(ConnectOutcome::Added));

        // Multi-input port (`core.file.srt`): connecting g2 -> srt ADDS alongside g1 -> srt.
        assert_eq!(graph.connect_ports(&g2, "text", &srt, "text"), Ok(ConnectOutcome::Added));
        assert_eq!(graph.edges.iter().filter(|e| e.to[0] == srt && e.to[1] == "text").count(), 2);

        // Single-input port (`core.plugin`): connecting g2 -> plugin REPLACES g1 -> plugin.
        assert_eq!(graph.connect_ports(&g1, "text", &plugin, "text"), Ok(ConnectOutcome::Added));
        let replaced = graph.connect_ports(&g2, "text", &plugin, "text").unwrap();
        match replaced {
            ConnectOutcome::Replaced { removed } => {
                assert_eq!(removed.len(), 1);
                assert_eq!(removed[0].from, [g1.clone(), "text".into()]);
            }
            other => panic!("expected Replaced, got {other:?}"),
        }

        // Self-connection is rejected.
        assert_eq!(graph.connect_ports(&g1, "text", &g1, "text"), Err(GraphEditError::SelfConnection));

        // Cycle is rejected (even on multi-input `core.glossary`).
        assert_eq!(graph.connect_ports(&g1, "text", &g2, "text"), Ok(ConnectOutcome::Added));
        assert_eq!(graph.connect_ports(&g2, "text", &g1, "text"), Err(GraphEditError::CycleDetected));

        // Consent-requiring kinds start disabled; plugin cannot be enabled without Proposal A.
        let talk = graph.add_node("core.talk_ai", [100, 100]).unwrap();
        let chatbox = graph.add_node("core.chatbox", [200, 100]).unwrap();
        assert!(!graph.node_is_enabled(&talk, &RouteSwitches::default()));
        assert!(!graph.node_is_enabled(&chatbox, &RouteSwitches::default()));
        assert!(!graph.node_is_enabled(&plugin, &RouteSwitches::default()));
        assert!(matches!(
            graph.set_node_enabled(&plugin, true),
            Err(GraphEditError::SafetyGuardBypass(_))
        ));
    }

    #[test]
    fn safety_boundaries_reject_private_to_public_and_guard_bypass_on_delete_or_rewire() {
        let mut graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());

        // 1. Direct & transitive private source -> public sink wiring is rejected.
        assert!(matches!(
            graph.connect_ports("in.speaker", "audio", "out.audio", "audio"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
        assert!(matches!(
            graph.connect_ports("asr.speaker", "text", "out.chatbox", "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
        assert!(matches!(
            graph.connect_ports("in.ocr", "text", "out.chatbox", "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
        assert!(matches!(
            graph.connect_ports("tx.receive", "text", "tts.self", "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
        assert!(matches!(
            graph.connect_ports("in.ocr", "text", "tx.send", "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));

        // 2. Deleting a required filter/confirmation guard node is rejected, and adding a guard
        //    alongside an unguarded direct wire (or adding a parallel bypass wire later) is rejected.
        let guard_id = graph.add_node("core.glossary", [900, 40]).unwrap();
        graph
            .nodes
            .iter_mut()
            .find(|n| n.id == guard_id)
            .unwrap()
            .settings
            .insert("wordFilterGuard".into(), json!(true));
        graph.connect_ports("tx.send", "text", &guard_id, "text").unwrap();
        // While direct `tx.send -> out.chatbox` is still present, attaching the required guard
        // onto multi-input `out.chatbox` would leave an unguarded parallel path and must fail.
        assert!(matches!(
            graph.connect_ports(&guard_id, "text", "out.chatbox", "text"),
            Err(GraphEditError::SafetyGuardBypass(_))
        ));
        // Removing the direct wire first allows attaching the required guard cleanly.
        graph.disconnect_edge("tx.send", "text", "out.chatbox", "text").unwrap();
        graph.connect_ports(&guard_id, "text", "out.chatbox", "text").unwrap();
        assert!(graph.validate().is_ok());

        // A tampered graph with both a required guard and a parallel direct wire fails validate().
        let mut bypassed = graph.clone();
        bypassed.edges.push(edge("tx.send", "text", "out.chatbox", "text", true));
        assert!(matches!(bypassed.validate(), Err(GraphValidationError::Invalid(_))));

        // Removing the required guard node is refused.
        assert!(matches!(
            graph.remove_node(&guard_id),
            Err(GraphEditError::SafetyGuardBypass(_))
        ));
        // Splice-removing any node feeding a public sink (or the guard itself) is refused.
        assert!(matches!(
            graph.try_splice_remove_node(&guard_id),
            Err(GraphEditError::SafetyGuardBypass(_))
        ));
        assert!(matches!(
            graph.try_splice_remove_node("tx.send"),
            Err(GraphEditError::SafetyGuardBypass(_))
        ));
        // Wiring tx.send or in.chat directly into out.chatbox to bypass the active guard node is refused.
        assert!(matches!(
            graph.connect_ports("tx.send", "text", "out.chatbox", "text"),
            Err(GraphEditError::SafetyGuardBypass(_))
        ));
        assert!(matches!(
            graph.connect_ports("in.chat", "text", "out.chatbox", "text"),
            Err(GraphEditError::SafetyGuardBypass(_))
        ));

        // 3. Tampering with chatbox's confirm_and_filter guard or enabling auto-cloud fails validation.
        let mut tampered = graph.clone();
        tampered
            .nodes
            .iter_mut()
            .find(|n| n.id == "out.chatbox")
            .unwrap()
            .settings
            .insert("guard".into(), json!("none"));
        assert!(matches!(tampered.validate(), Err(GraphValidationError::Invalid(_))));

        let mut auto_cloud = graph.clone();
        auto_cloud
            .nodes
            .iter_mut()
            .find(|n| n.id == "asr.mic")
            .unwrap()
            .settings
            .insert("autoSwitchCloud".into(), json!(true));
        assert!(matches!(auto_cloud.validate(), Err(GraphValidationError::Invalid(_))));
    }

    #[test]
    fn bundled_templates_validate_start_off_embed_no_devices_and_preserve_consent_and_guards() {
        let mut seen_origin_ids = BTreeSet::new();
        for tpl in WorkflowTemplate::ALL {
            let graph = tpl.build_graph("1");
            assert!(graph.validate().is_ok(), "template {tpl:?} failed validation");
            if tpl == WorkflowTemplate::Empty {
                assert_eq!(graph.template_origin, None);
            } else {
                let origin = graph
                    .template_origin
                    .as_ref()
                    .unwrap_or_else(|| panic!("bundled template {tpl:?} must record templateOrigin"));
                assert_eq!(origin.version, BUNDLED_TEMPLATE_VERSION);
                assert!(
                    seen_origin_ids.insert(origin.id.clone()),
                    "duplicate templateOrigin id: {}",
                    origin.id
                );
            }
            // No private->public leaks in any template.
            assert!(graph.find_private_to_public_path().is_none());
            for node in &graph.nodes {
                // Every node starts OFF when created from a template.
                assert_eq!(node.explicit_enabled(), Some(false), "node {} in {tpl:?} must start off", node.id);
                // No machine-specific device name embedded in template nodes.
                assert!(!node.settings.contains_key("deviceName"));
                assert!(!node.settings.contains_key("deviceId"));
                // Consent-requiring nodes must never pre-confirm consent.
                assert!(!node.settings.contains_key("consentConfirmed"));
                if node.kind == "core.chatbox" {
                    assert_eq!(node.settings.get("guard"), Some(&json!("confirm_and_filter")));
                }
            }
        }
        assert_eq!(seen_origin_ids.len(), 5);
        assert!(WorkflowTemplate::Empty.build_graph("1").nodes.is_empty());
        assert!(!WorkflowTemplate::CaptionOnly.build_graph("1").nodes.is_empty());
        assert!(!WorkflowTemplate::TalkAi.build_graph("1").nodes.is_empty());

        // Validation rejects empty/control-char IDs and version 0 in templateOrigin.
        let mut bad_id = FreeGraph::default();
        bad_id.template_origin = Some(TemplateOrigin { id: "   ".into(), version: 1 });
        assert!(matches!(bad_id.validate(), Err(GraphValidationError::Invalid(_))));
        bad_id.template_origin = Some(TemplateOrigin { id: "builtin.bad\n".into(), version: 1 });
        assert!(matches!(bad_id.validate(), Err(GraphValidationError::Invalid(_))));
        bad_id.template_origin = Some(TemplateOrigin { id: "builtin.caption_only".into(), version: 0 });
        assert!(matches!(bad_id.validate(), Err(GraphValidationError::Invalid(_))));
    }

    #[test]
    fn file_output_edge_stays_enabled_when_chatbox_route_is_off() {
        let mut routes = RouteSwitches::default();
        routes.get_mut("chat_chatbox").unwrap().on = false;
        let graph = FreeGraph::canonical(&routes, "1", [0, files::TXT, 0, 0], &HashMap::new());
        let chat_in_edge = graph
            .edges
            .iter()
            .find(|e| e.from[0] == "in.chat" && e.to[0] == "tx.send")
            .unwrap();
        let file_edge = graph
            .edges
            .iter()
            .find(|e| e.from[0] == "tx.send" && e.to[0] == "out.file.chat.txt")
            .unwrap();
        assert!(!chat_in_edge.is_enabled());
        assert!(file_edge.is_enabled());
    }

    #[test]
    fn validation_rejects_i32_min_coordinates_without_panicking() {
        let mut graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        graph.nodes[0].xy = [i32::MIN, 0];
        assert!(matches!(graph.validate(), Err(GraphValidationError::Invalid(_))));
        graph.nodes[0].xy = [0, i32::MIN];
        assert!(matches!(graph.validate(), Err(GraphValidationError::Invalid(_))));
    }

    #[test]
    fn quick_chat_shortcut_reads_open_quick_chat_key_array() {
        let dir = tempfile::tempdir().unwrap();
        let env = crate::config::Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: crate::config::Platform::Linux,
            compute_devices: vec![crate::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let cfg = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        let mut hotkeys = cfg.get("HOTKEYS");
        if let Some(obj) = hotkeys.as_object_mut() {
            obj.insert("open_quick_chat".into(), json!(["Ctrl", "Q"]));
        }
        cfg.set("HOTKEYS", hotkeys).unwrap();
        let summary = NodeConfigSummary::from_config(&cfg);
        assert_eq!(summary.quick_chat_hotkey.as_deref(), Some("Ctrl+Q"));
    }

    #[test]
    fn legacy_ocr_edge_matches_canonical_structure() {
        let mut graph = FreeGraph::canonical_legacy_four_tx(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        let ocr_edge = graph
            .edges
            .iter_mut()
            .find(|e| e.from[0] == "tx.ocr" && e.to[0] == "out.caption")
            .unwrap();
        ocr_edge.to[1] = "text".into();
        assert!(graph.matches_canonical_structure());
    }

    #[test]
    fn splice_remove_rejects_incompatible_upstream_downstream_ports_without_mutating() {
        let mut graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        let asr_id = graph.nodes.iter().find(|n| n.kind == "core.asr").unwrap().id.clone();
        let before = graph.clone();
        let res = graph.try_splice_remove_node(&asr_id);
        assert!(matches!(res, Err(GraphEditError::IncompatiblePortTypes { .. })), "got: {res:?}");
        assert_eq!(graph, before, "failed splice must not mutate graph");
    }

    #[test]
    fn canonical_chatbox_enabled_follows_routes_and_validate_requires_guard() {
        let mut routes = RouteSwitches::default();
        routes.get_mut("mic_chatbox").unwrap().on = false;
        routes.get_mut("chat_chatbox").unwrap().on = false;
        let graph = FreeGraph::canonical(&routes, "1", [0; 4], &HashMap::new());
        assert!(!graph.node_is_enabled("out.chatbox", &routes));

        routes.get_mut("mic_chatbox").unwrap().on = true;
        let mut graph = FreeGraph::canonical(&routes, "1", [0; 4], &HashMap::new());
        assert!(graph.node_is_enabled("out.chatbox", &routes));

        // Removing the `guard` setting entirely must fail validate().
        graph
            .nodes
            .iter_mut()
            .find(|n| n.id == "out.chatbox")
            .unwrap()
            .settings
            .remove("guard");
        assert!(matches!(graph.validate(), Err(GraphValidationError::Invalid(_))));
    }

    #[test]
    fn splice_remove_handles_single_and_multi_input_downstream_ports_and_is_order_independent() {
        fn build_splice_case(
            from_a: &str,
            from_b: &str,
            dst_kind: &str,
            enabled_first: bool,
        ) -> (FreeGraph, String, String) {
            let mut g = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
            let gl = g.add_node("core.glossary", [500, 120]).unwrap();
            let dst = g.add_node(dst_kind, [820, 120]).unwrap();
            g.edges.push(edge(from_a, "text", &gl, "text", enabled_first));
            g.edges.push(edge(from_b, "text", &gl, "text", !enabled_first));
            g.edges.push(edge(&gl, "text", &dst, "text", true));
            (g, gl, dst)
        }

        // 1. Two distinct upstream inputs meeting at an intermediate node CANNOT be spliced
        //    losslessly into a Single-input downstream port (`core.plugin`) in either order.
        for enabled_first in [true, false] {
            let (mut g, gl, _) = build_splice_case("asr.mic", "in.chat", "core.plugin", enabled_first);
            let before = g.clone();
            assert_eq!(
                g.try_splice_remove_node(&gl),
                Err(GraphEditError::SpliceAmbiguousInputs),
                "ambiguous multi-source splice into Single port must be refused (enabled_first={enabled_first})"
            );
            assert_eq!(g, before, "refused splice must leave graph unchanged");
        }

        // 2. Two distinct upstream inputs meeting at an intermediate node CAN be spliced losslessly
        //    into a Multi-input downstream port (`core.file.srt`), preserving each branch's enabled state.
        for enabled_first in [true, false] {
            let (mut g, gl, srt) = build_splice_case("asr.mic", "in.chat", "core.file.srt", enabled_first);
            g.try_splice_remove_node(&gl).unwrap();
            let mic_edge = g.edges.iter().find(|e| e.from[0] == "asr.mic" && e.to[0] == srt).unwrap();
            let chat_edge = g.edges.iter().find(|e| e.from[0] == "in.chat" && e.to[0] == srt).unwrap();
            assert_eq!(mic_edge.is_enabled(), enabled_first);
            assert_eq!(chat_edge.is_enabled(), !enabled_first);
        }

        // 3. Duplicate edges from the SAME upstream `(node, port)` (one enabled, one disabled) keep
        //    the enabled path regardless of edge order.
        for enabled_first in [true, false] {
            let (mut g, gl, srt) = build_splice_case("tx.send", "tx.send", "core.file.srt", enabled_first);
            g.try_splice_remove_node(&gl).unwrap();
            let direct = g
                .edges
                .iter()
                .find(|e| e.from[0] == "tx.send" && e.to[0] == srt)
                .expect("spliced direct edge must exist");
            assert!(direct.is_enabled(), "enabled path from same source must not be lost (enabled_first={enabled_first})");
        }

        // 4. Thread 4 regression: existing enabled direct edge `ASR -> caption:text` must NOT be
        //    overwritten/disabled when splicing a disabled parallel `ASR -> glossary -> caption:text`.
        let mut g_par = WorkflowTemplate::CaptionOnly.build_graph("1");
        let gl = g_par.add_node("core.glossary", [520, 140]).unwrap();
        g_par.edges.push(GraphEdge {
            from: ["tpl.asr".into(), "text".into()],
            to: [gl.clone(), "text".into()],
            enabled: Some(false),
        });
        g_par.edges.push(GraphEdge {
            from: [gl.clone(), "text".into()],
            to: ["tpl.caption".into(), "text".into()],
            enabled: None,
        });
        g_par.try_splice_remove_node(&gl).unwrap();
        let direct = g_par
            .edges
            .iter()
            .find(|e| e.from[0] == "tpl.asr" && e.to[0] == "tpl.caption" && e.to[1] == "text")
            .expect("existing direct edge must remain");
        assert!(direct.is_enabled(), "existing enabled direct edge must stay enabled after splicing disabled branch");

        // 5. Unrelated existing edge from a DIFFERENT source into a Single-input downstream port
        //    (`core.plugin`) must cause splice to refuse without mutating the graph.
        let mut g_diff = WorkflowTemplate::CaptionOnly.build_graph("1");
        let gl2 = g_diff.add_node("core.glossary", [520, 140]).unwrap();
        let chat = g_diff.add_node("core.chat", [200, 200]).unwrap();
        let plugin = g_diff.add_node("core.plugin", [820, 200]).unwrap();
        g_diff.connect_ports("tpl.asr", "text", &plugin, "text").unwrap();
        g_diff.edges.push(GraphEdge {
            from: [chat.clone(), "text".into()],
            to: [gl2.clone(), "text".into()],
            enabled: None,
        });
        g_diff.edges.push(GraphEdge {
            from: [gl2.clone(), "text".into()],
            to: [plugin.clone(), "text".into()],
            enabled: None,
        });
        let before_diff = g_diff.clone();
        assert_eq!(g_diff.try_splice_remove_node(&gl2), Err(GraphEditError::SpliceAmbiguousInputs));
        assert_eq!(g_diff, before_diff, "refused splice into Single port must leave graph intact");

        // 6. On a Multi-input downstream port (`tpl.caption:text`), splicing a second source adds
        //    alongside the existing `tpl.asr -> tpl.caption:text` wire without dropping it.
        let mut g_multi = WorkflowTemplate::CaptionOnly.build_graph("1");
        let gl3 = g_multi.add_node("core.glossary", [520, 140]).unwrap();
        let chat3 = g_multi.add_node("core.chat", [200, 200]).unwrap();
        g_multi.connect_ports(&chat3, "text", &gl3, "text").unwrap();
        g_multi.connect_ports(&gl3, "text", "tpl.caption", "text").unwrap();
        g_multi.try_splice_remove_node(&gl3).unwrap();
        assert!(g_multi.edges.iter().any(|e| e.from[0] == "tpl.asr" && e.to[0] == "tpl.caption" && e.to[1] == "text"));
        assert!(g_multi.edges.iter().any(|e| e.from[0] == chat3 && e.to[0] == "tpl.caption" && e.to[1] == "text"));
    }

    #[test]
    fn duplicate_strips_consent_and_plugin_enabled_is_rejected_and_file_cards_do_not_overlap() {
        // 1. Default file card coordinates for all 16 canonical file nodes have zero pairwise overlap
        //    and stay clear of `out.audio` ([1772, 252], width 284).
        let mut rects = vec![([1772, 252], "out.audio".to_owned())];
        for src in files::SOURCES {
            for (fmt, ..) in FILE_FORMATS {
                let id = format!("out.file.{src}.{fmt}");
                rects.push((default_xy(&id), id));
            }
        }
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let ([x0, y0], ref id0) = rects[i];
                let ([x1, y1], ref id1) = rects[j];
                let overlap_x = x0 < x1 + 284 && x1 < x0 + 284;
                let overlap_y = y0 < y1 + 118 && y1 < y0 + 118;
                assert!(!(overlap_x && overlap_y), "{id0} ({x0},{y0}) overlaps {id1} ({x1},{y1})");
            }
        }

        // 2. Duplicating a confirmed Talk AI / Chatbox node strips `consentConfirmed`.
        let mut g = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        let talk_ai = g.add_node("core.talk_ai", [200, 200]).unwrap();
        g.nodes
            .iter_mut()
            .find(|n| n.id == talk_ai)
            .unwrap()
            .settings
            .insert("consentConfirmed".into(), json!(true));
        let dup = g.duplicate_node(&talk_ai, [40, 40]).unwrap();
        let dup_node = g.nodes.iter().find(|n| n.id == dup).unwrap();
        assert!(!dup_node.settings.contains_key("consentConfirmed"));
        assert_eq!(dup_node.explicit_enabled(), Some(false));

        // 3. Saved `core.plugin` with `enabled: true` fails `validate()` and reads as disabled.
        let plugin = g.add_node("core.plugin", [400, 400]).unwrap();
        g.nodes
            .iter_mut()
            .find(|n| n.id == plugin)
            .unwrap()
            .settings
            .insert("enabled".into(), json!(true));
        assert!(!g.node_is_enabled(&plugin, &RouteSwitches::default()));
        assert!(matches!(g.validate(), Err(GraphValidationError::Invalid(_))));

        // 4. Template edges start structurally enabled so enabling template nodes yields an enabled path,
        //    and splicing disabled edges preserves disabled state.
        let mut tpl = WorkflowTemplate::CaptionOnly.build_graph("1");
        for node in &mut tpl.nodes {
            node.settings.insert("enabled".into(), json!(true));
        }
        assert!(tpl.has_enabled_path("tpl.mic", "tpl.caption", &RouteSwitches::default()));
        // Disable tpl.tx incoming edge and splice tpl.tx out -> resulting direct edge stays disabled.
        tpl.edges
            .iter_mut()
            .find(|e| e.to[0] == "tpl.tx")
            .unwrap()
            .enabled = Some(false);
        tpl.try_splice_remove_node("tpl.tx").unwrap();
        let spliced = tpl
            .edges
            .iter()
            .find(|e| e.from[0] == "tpl.asr" && e.to[0] == "tpl.caption" && e.to[1] == "translated")
            .unwrap();
        assert!(!spliced.is_enabled(), "spliced edge from disabled input must stay disabled");
    }

    #[test]
    fn port_cardinality_matrix_enforces_multi_and_single_across_all_built_in_kinds() {
        let multi_text_kinds = [
            "core.chatbox",
            "core.tts",
            "core.tts.irodori",
            "core.tts.voicevox",
            "core.tts.speechcpp",
            "core.tts.irodori_cpu",
            "core.tts.voicevox_core",
            "core.tts.voicevox_app",
            "core.tts.coeiroink",
            "core.tts.aivis",
            "core.tts.sharevox",
            "core.translate",
            "core.glossary",
            "core.file.txt",
            "core.file.srt",
            "core.file.translated_srt",
        ];
        for kind in multi_text_kinds {
            let (in_ports, _) = ports_for_kind(kind);
            assert_eq!(in_ports.len(), 1, "{kind}");
            assert!(in_ports[0].allows_multiple_inputs(), "{kind} must allow multiple inputs");

            let mut g = FreeGraph::default();
            let s1 = g.add_node("core.chat", [0, 0]).unwrap();
            let s2 = g.add_node("core.chat", [0, 140]).unwrap();
            let dst = g.add_node(kind, [340, 70]).unwrap();
            assert_eq!(g.connect_ports(&s1, "text", &dst, "text"), Ok(ConnectOutcome::Added), "{kind}");
            assert_eq!(g.connect_ports(&s2, "text", &dst, "text"), Ok(ConnectOutcome::Added), "{kind}");
            // Exact duplicate returns Unchanged; re-enabling a disabled duplicate returns Added
            // without removing the sibling wire.
            assert_eq!(g.connect_ports(&s1, "text", &dst, "text"), Ok(ConnectOutcome::Unchanged), "{kind}");
            g.edges.iter_mut().find(|e| e.from[0] == s1 && e.to[0] == dst).unwrap().enabled = Some(false);
            assert_eq!(g.connect_ports(&s1, "text", &dst, "text"), Ok(ConnectOutcome::Added), "{kind}");
            assert_eq!(g.edges.iter().filter(|e| e.to[0] == dst && e.to[1] == "text").count(), 2, "{kind}");
            assert!(g.validate().is_ok(), "{kind} with two incoming wires must validate");
        }

        // `core.caption` accepts multiple wires on BOTH `text` and `translated`.
        let (caption_in, _) = ports_for_kind("core.caption");
        assert_eq!(caption_in.len(), 2);
        assert!(caption_in.iter().all(|p| p.allows_multiple_inputs()));
        let mut cap_g = FreeGraph::default();
        let s1 = cap_g.add_node("core.chat", [0, 0]).unwrap();
        let s2 = cap_g.add_node("core.chat", [0, 140]).unwrap();
        let cap = cap_g.add_node("core.caption", [340, 70]).unwrap();
        for port in ["text", "translated"] {
            assert_eq!(cap_g.connect_ports(&s1, "text", &cap, port), Ok(ConnectOutcome::Added));
            assert_eq!(cap_g.connect_ports(&s2, "text", &cap, port), Ok(ConnectOutcome::Added));
            assert_eq!(cap_g.edges.iter().filter(|e| e.to[0] == cap && e.to[1] == port).count(), 2);
        }
        assert!(cap_g.validate().is_ok());

        // Single-input audio and boundary kinds replace on connect_ports AND fail validate() if
        // two edges target the same input port.
        let single_audio_kinds = [
            "core.asr",
            "core.asr.speechcpp",
            "core.asr.groq",
            "core.asr.openai",
            "core.asr.deepgram",
            "core.asr.custom",
            "core.rvc",
            "core.talk_ai",
            "core.output",
            "core.speaker_output",
            "core.file.wav",
        ];
        for kind in single_audio_kinds {
            let (in_ports, _) = ports_for_kind(kind);
            let expected_inputs = if kind == "core.talk_ai" { 2 } else { 1 };
            assert_eq!(in_ports.len(), expected_inputs, "{kind}");
            let audio_in = in_ports
                .iter()
                .find(|p| p.id == "audio" && p.kind == PortKind::Audio)
                .expect("audio input port");
            assert!(!audio_in.allows_multiple_inputs(), "{kind} audio port must stay single-input");

            let mut g = FreeGraph::default();
            let s1 = g.add_node("core.mic", [0, 0]).unwrap();
            let s2 = g.add_node("core.mic", [0, 140]).unwrap();
            let dst = g.add_node(kind, [340, 70]).unwrap();
            assert_eq!(g.connect_ports(&s1, "audio", &dst, "audio"), Ok(ConnectOutcome::Added), "{kind}");
            assert!(
                matches!(g.connect_ports(&s2, "audio", &dst, "audio"), Ok(ConnectOutcome::Replaced { ref removed }) if removed.len() == 1),
                "{kind} must replace previous wire"
            );
            g.edges.push(edge(&s1, "audio", &dst, "audio", true));
            assert!(
                matches!(g.validate(), Err(GraphValidationError::Invalid(_))),
                "{kind} must fail validate() with two incoming edges"
            );
        }

        // `core.ocr` and `core.talk_ai` accept multiple incoming `image` wires.
        for kind in ["core.ocr", "core.talk_ai"] {
            let (in_ports, _) = ports_for_kind(kind);
            let img_in = in_ports
                .iter()
                .find(|p| p.id == "image" && p.kind == PortKind::Image)
                .expect("image input port");
            assert!(img_in.allows_multiple_inputs(), "{kind} image port must allow multiple inputs");
        }

        // `core.plugin` stays single-input on `text`.
        let (plugin_in, _) = ports_for_kind("core.plugin");
        assert_eq!(plugin_in.len(), 1);
        assert!(!plugin_in[0].allows_multiple_inputs());
        let mut pg = FreeGraph::default();
        let c1 = pg.add_node("core.chat", [0, 0]).unwrap();
        let c2 = pg.add_node("core.chat", [0, 140]).unwrap();
        let plug = pg.add_node("core.plugin", [340, 70]).unwrap();
        assert_eq!(pg.connect_ports(&c1, "text", &plug, "text"), Ok(ConnectOutcome::Added));
        assert!(matches!(pg.connect_ports(&c2, "text", &plug, "text"), Ok(ConnectOutcome::Replaced { .. })));
        pg.edges.push(edge(&c1, "text", &plug, "text", true));
        assert!(matches!(pg.validate(), Err(GraphValidationError::Invalid(_))));
    }

    #[test]
    fn canonical_two_translate_graph_layout_ports_and_asymmetric_routes_round_trip() {
        let graph = FreeGraph::canonical(&RouteSwitches::default(), "1", [0; 4], &HashMap::new());
        assert!(graph.validate().is_ok());
        assert_eq!(graph.nodes.len(), 13);
        let translate_ids: Vec<&str> = graph
            .nodes
            .iter()
            .filter(|n| n.kind == "core.translate")
            .map(|n| n.id.as_str())
            .collect();
        assert_eq!(translate_ids, ["tx.send", "tx.receive"]);

        // Normalized caption ports: original text -> `text`, shared translation -> `translated`.
        assert!(graph.edges.iter().any(|e| e.from == ["asr.speaker", "text"] && e.to == ["out.caption", "text"]));
        assert!(graph.edges.iter().any(|e| e.from == ["in.ocr", "text"] && e.to == ["out.caption", "text"]));
        assert!(graph.edges.iter().any(|e| e.from == ["tx.receive", "text"] && e.to == ["out.caption", "translated"]));
        assert!(graph.edges.iter().any(|e| e.from == ["asr.mic", "text"] && e.to == ["tx.send", "text"]));
        assert!(graph.edges.iter().any(|e| e.from == ["in.chat", "text"] && e.to == ["tx.send", "text"]));

        // Zero pairwise card overlaps among all 13 canonical cards (284 x 144 worst-case card size).
        for i in 0..graph.nodes.len() {
            for j in (i + 1)..graph.nodes.len() {
                let (a, b) = (&graph.nodes[i], &graph.nodes[j]);
                let overlap_x = a.xy[0] < b.xy[0] + 284 && b.xy[0] < a.xy[0] + 284;
                let overlap_y = a.xy[1] < b.xy[1] + 144 && b.xy[1] < a.xy[1] + 144;
                assert!(!(overlap_x && overlap_y), "{} ({:?}) overlaps {} ({:?})", a.id, a.xy, b.id, b.xy);
            }
        }

        // All 16 combinations of (mic.translate, chat.translate, speaker.translate, ocr.translate)
        // round-trip losslessly through `derive_runtime_state`, `implied_state`, and `matches_canonical_structure`.
        for mask in 0u8..16 {
            let mut routes = RouteSwitches::default();
            routes.get_mut("mic_chatbox").unwrap().translate = mask & 1 != 0;
            routes.get_mut("chat_chatbox").unwrap().translate = mask & 2 != 0;
            routes.get_mut("speaker_caption").unwrap().translate = mask & 4 != 0;
            routes.get_mut("ocr_caption").unwrap().translate = mask & 8 != 0;
            let g = FreeGraph::canonical(&routes, "2", [files::TXT, files::SRT, files::TXT, 0], &HashMap::new());
            assert!(g.validate().is_ok(), "mask {mask:#06b}");
            let (derived_routes, derived_files, derived_tab) = g.derive_runtime_state(&RouteSwitches::default());
            assert_eq!(derived_routes, routes, "mask {mask:#06b}");
            assert_eq!(derived_files, [files::TXT, files::SRT, files::TXT, 0], "mask {mask:#06b}");
            assert_eq!(derived_tab.as_deref(), Some("2"), "mask {mask:#06b}");
            assert!(g.matches_canonical_structure(), "mask {mask:#06b}");
        }

        // Bundled templates keep at most 1 `core.translate` and normalized caption ports.
        for tpl in WorkflowTemplate::ALL {
            let g = tpl.build_graph("1");
            assert!(g.nodes.iter().filter(|n| n.kind == "core.translate").count() <= 1, "{tpl:?}");
            for edge in &g.edges {
                if g.nodes.iter().any(|n| n.id == edge.to[0] && n.kind == "core.caption") {
                    let from_is_tx = g.nodes.iter().any(|n| n.id == edge.from[0] && n.kind == "core.translate");
                    let expected_port = if from_is_tx { "translated" } else { "text" };
                    assert_eq!(edge.to[1], expected_port, "{tpl:?} {edge:?}");
                }
            }
        }
    }

    #[test]
    fn stage4_plugin_role_ports_event_wiring_and_input_isolation() {
        let mut g = FreeGraph::default();
        let p_in = g.add_node("core.plugin", [0, 0]).unwrap();
        g.nodes.iter_mut().find(|n| n.id == p_in).unwrap()
            .settings.insert("pluginRole".into(), json!("input"));
        let cap = g.add_node("core.caption", [320, 0]).unwrap();
        let chatbox = g.add_node("core.chatbox", [320, 140]).unwrap();
        let tts = g.add_node("core.tts.speechcpp", [320, 280]).unwrap();
        let tx = g.add_node("core.translate", [160, 140]).unwrap();

        // text.input has only a text output port (no input port).
        let (in_p, out_p) = ports_for_node(g.nodes.iter().find(|n| n.id == p_in).unwrap());
        assert!(in_p.is_empty());
        assert_eq!(out_p.len(), 1);
        assert_eq!(out_p[0].kind, PortKind::Text);

        // Local caption output is allowed.
        assert_eq!(g.connect_ports(&p_in, "text", &cap, "text"), Ok(ConnectOutcome::Added));

        // Direct or translated paths to chatbox or speech synthesis are refused (Decision 9).
        assert!(matches!(
            g.connect_ports(&p_in, "text", &chatbox, "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
        assert!(matches!(
            g.connect_ports(&p_in, "text", &tts, "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
        assert_eq!(g.connect_ports(&p_in, "text", &tx, "text"), Ok(ConnectOutcome::Added));
        assert!(matches!(
            g.connect_ports(&tx, "text", &chatbox, "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
        assert!(matches!(
            g.connect_ports(&tx, "text", &tts, "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));

        // Event ports wire event_source -> event_sink and reject text cross-wiring.
        let ev_src = g.add_node("core.plugin", [0, 420]).unwrap();
        g.nodes.iter_mut().find(|n| n.id == ev_src).unwrap()
            .settings.insert("pluginRole".into(), json!("event_source"));
        let ev_sink = g.add_node("core.plugin", [320, 420]).unwrap();
        g.nodes.iter_mut().find(|n| n.id == ev_sink).unwrap()
            .settings.insert("pluginRole".into(), json!("event_sink"));
        assert_eq!(g.connect_ports(&ev_src, "event", &ev_sink, "event"), Ok(ConnectOutcome::Added));
        assert!(matches!(
            g.connect_ports(&ev_src, "event", &cap, "text"),
            Err(GraphEditError::IncompatiblePortTypes { from: PortKind::Event, to: PortKind::Text })
        ));
        assert!(g.validate().is_ok());
    }

    #[test]
    fn trimasel_chatbox_route_requires_translate_path_to_chatbox_and_keeps_per_node_speech_stages() {
        let mut g = FreeGraph::default();
        let in_a = g.add_node(TRIMASEL_INPUT_KIND, [0, 0]).unwrap();
        let in_b = g.add_node(TRIMASEL_INPUT_KIND, [0, 140]).unwrap();
        g.set_node_enabled(&in_a, true).unwrap();
        g.set_node_enabled(&in_b, true).unwrap();
        let replace = g.add_node("core.text_replace", [140, 0]).unwrap();
        let tx = g.add_node("core.translate", [140, 140]).unwrap();
        let cap = g.add_node("core.caption", [320, 140]).unwrap();
        let chatbox = g.add_node("core.chatbox", [320, 0]).unwrap();
        let tts = g.add_node("core.tts.speechcpp", [320, 280]).unwrap();
        g.nodes.iter_mut().find(|n| n.id == chatbox).unwrap().confirm_consent();
        g.set_node_enabled(&chatbox, true).unwrap();

        // A -> replace -> chatbox (direct, no translation) and A -> tx -> caption (unrelated translation branch).
        g.connect_ports(&in_a, "text", &replace, "text").unwrap();
        g.connect_ports(&replace, "text", &chatbox, "text").unwrap();
        g.connect_ports(&in_a, "text", &tx, "text").unwrap();
        g.connect_ports(&tx, "text", &cap, "translated").unwrap();
        let route_a = g.chatbox_route_for_node(&in_a);
        assert!(route_a.on);
        assert!(!route_a.translate, "tx leading only to caption must not mark chatbox as translated");

        // Distinct TRIMASEL inputs A -> tts (original) and B -> tx -> tts (translated) stay active.
        g.connect_ports(&in_a, "text", &tts, "text").unwrap();
        g.connect_ports(&in_b, "text", &tx, "text").unwrap();
        g.connect_ports(&tx, "text", &tts, "text").unwrap();
        assert_eq!(g.speech_input_for_node(&in_a, &tts), "off", "in_a reaches tts both directly and via tx");
        assert_eq!(g.speech_input_for_node(&in_b, &tts), "translated");
        assert_eq!(g.keyboard_speech_stage(&tts), "translated");

        // Remove A -> tx edge so A is purely original and B is purely translated.
        g.edges.retain(|e| !(e.from[0] == in_a && e.to[0] == tx));
        assert_eq!(g.speech_input_for_node(&in_a, &tts), "original");
        assert_eq!(g.speech_input_for_node(&in_b, &tts), "translated");
        assert_ne!(g.keyboard_speech_stage(&tts), "off");
    }
}
