//! The node catalog, real config status-line formatter, Add Node / Link Release dialog,
//! and first-time confirmation dialog for consent-requiring node kinds.

use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::{
    ADDABLE_NODE_KINDS, GraphEditError, GraphNode, NodeCategory, NodeConfigSummary, PortKind, WorkflowTemplate,
    category_for_kind, is_server_kind, ports_for_kind, ports_for_plugin_role, requires_consent_kind,
};
use astarot_core::controller::messages::plan::runtimes::{self, RECOGNITION, Runtime, SPEECH};
use astarot_core::plugin::{Candidate, Entry, Manifest, NodeCategoryTag, PluginCapability};
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::speech_servers;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Color, Font, FontWeight, Key, Sizing, Ui};
use segal_cpui::{ItemMark, ReadoutTone, SegalTheme, status_readout};

use super::card_frame::{
    CardIconGlyph, PORT_AUDIO_COLOR, PORT_IMAGE_COLOR, PORT_TEXT_COLOR, PortDirection,
    fit_text_width,
};
use super::search::{alias_words, normalize_search};
use super::workflow_name;
use crate::language_settings::engine_label;
use crate::tab_stops::TabStops;
use crate::{transcription_page, tts_page};

/// Resolved runtime state for a node card's Tier 2 status row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeCardState {
    Running,
    /// On its way to run.
    Starting,
    /// It was started and does not run. The reason is the node's `attention`.
    Failed,
    StoppedBySafeMode,
    ConsentRequired,
    InputDisconnected,
    StoppedByWorkflow,
    EmergencyStopped,
    SelfOff,
}

impl NodeCardState {
    pub fn mark(self) -> ItemMark {
        match self {
            Self::Running => ItemMark::Running,
            Self::Starting => ItemMark::Starting,
            Self::Failed => ItemMark::Failed,
            Self::ConsentRequired | Self::StoppedBySafeMode | Self::InputDisconnected => ItemMark::Attention,
            Self::StoppedByWorkflow | Self::EmergencyStopped | Self::SelfOff => ItemMark::Off,
        }
    }
}

/// Returns titles of sibling nodes in `project` that share the same backend server or subsystem
/// with `node_id` (without consuming extra memory).
///
/// - Bundled ASR (`core.asr.speechcpp`) nodes share `Profile::Asr` unless Listening is configured
///   with a separate model (`asr_listening_apart`), or when both sit on the same capture side.
/// - `core.translate` nodes share the single `Translators` subsystem.
/// - Same-kind speech (`core.tts.*`) nodes share their speech server / `VoiceEventBus`.
pub(super) fn shared_server_peers(
    project: &Project,
    catalog: &[super::search::NodeMeta],
    node_id: &str,
) -> Vec<String> {
    let Some(node) = project.graph.nodes.iter().find(|n| n.id == node_id) else {
        return Vec::new();
    };
    let shares_with = |other: &GraphNode| -> bool {
        if other.id == node.id {
            return false;
        }
        if node.kind == "core.translate" {
            return other.kind == "core.translate";
        }
        if runtimes::is_recognition(&node.kind) {
            if other.kind != node.kind {
                return false;
            }
            if node.kind == "core.asr.speechcpp" && project.config_summary.asr_listening_apart {
                let a = super::node_models::is_listening(node, &project.graph);
                let b = super::node_models::is_listening(other, &project.graph);
                return a == b;
            }
            return true;
        }
        if runtimes::is_speech(&node.kind) {
            return other.kind == node.kind;
        }
        false
    };
    catalog
        .iter()
        .filter(|meta| {
            project
                .graph
                .nodes
                .iter()
                .find(|n| n.id == meta.id)
                .is_some_and(shares_with)
        })
        .map(|meta| {
            if meta.title != meta.kind_name {
                return meta.title.clone();
            }
            match meta.id.as_str() {
                "tx.send" => ng::multi_input::SEND_TRANSLATION.to_string(),
                "tx.receive" => ng::multi_input::RECEIVE_TRANSLATION.to_string(),
                _ => {
                    let mut destinations = project.graph.edges.iter()
                        .filter(|edge| edge.from[0] == meta.id)
                        .filter_map(|edge| catalog.iter().find(|m| m.id == edge.to[0]))
                        .map(|m| m.title.as_str())
                        .collect::<Vec<_>>();
                    destinations.sort_unstable();
                    destinations.dedup();
                    if destinations.is_empty() {
                        meta.title.clone()
                    } else {
                        format!("{} → {}", meta.title, destinations.join(&astarot_i18n::keys::io_flow::LIST_SEPARATOR.to_string()))
                    }
                }
            }
        })
        .collect()
}

/// Short localized arbitration rule describing how a multi-input node handles concurrent inputs.
pub(super) fn multi_input_rule(kind: &str) -> Option<astarot_i18n::Key> {
    match runtimes::feature_of(kind) {
        SPEECH => Some(ng::multi_input::RULE_TTS_PRIORITY),
        "core.chatbox" => Some(ng::multi_input::RULE_CHATBOX_ORDER),
        "core.caption" => Some(ng::multi_input::RULE_CAPTION_APPEND),
        "core.translate"
        | "core.glossary"
        | "core.rate_limit"
        | "core.debounce"
        | "core.text_replace"
        | "core.text_template"
        | "core.text_split"
        | "core.sleep"
        | "core.counter"
        | "core.toggle_gate"
        | "core.switch"
        | "core.language_detect"
        | "core.random_choice"
        | "core.caption_delay"
        | "core.audio_mixer" => Some(ng::multi_input::RULE_INDEPENDENT),
        _ => None,
    }
}

/// The icon of what a node does. Nodes with the same role share it, whichever engine or runtime
/// they have: their names tell those apart. The settings pages and the log take theirs from here
/// too, through [`crate::role_icon::RoleIcon`].
pub fn kind_glyph(kind: &str) -> CardIconGlyph {
    match kind {
        "core.mic" => CardIconGlyph::Mic,
        "core.speaker" => CardIconGlyph::SpeakerListen,
        "core.chat" => CardIconGlyph::TextInput,
        "core.focused_text_input" => CardIconGlyph::FocusedTextInput,
        "core.ocr" => CardIconGlyph::Ocr,
        _ if runtimes::is_recognition(kind) => CardIconGlyph::Asr,
        "core.translate" => CardIconGlyph::Translate,
        "core.glossary" => CardIconGlyph::Glossary,
        "core.rate_limit" => CardIconGlyph::RateLimit,
        "core.debounce" => CardIconGlyph::Debounce,
        "core.text_replace" => CardIconGlyph::TextReplace,
        "core.text_template" => CardIconGlyph::TextTemplate,
        "core.text_split" => CardIconGlyph::TextSplit,
        "core.phrase_source" => CardIconGlyph::PhraseSource,
        "core.sleep" => CardIconGlyph::Sleep,
        "core.counter" => CardIconGlyph::Counter,
        "core.toggle_gate" => CardIconGlyph::ToggleGate,
        "core.switch" => CardIconGlyph::Switch,
        "core.language_detect" => CardIconGlyph::LanguageDetect,
        "core.random_choice" => CardIconGlyph::RandomChoice,
        "core.trigger.hotkey" => CardIconGlyph::TriggerHotkey,
        "core.trigger.interval" => CardIconGlyph::TriggerInterval,
        "core.trigger.audio_level" => CardIconGlyph::TriggerAudioLevel,
        "core.caption_delay" => CardIconGlyph::CaptionDelay,
        "core.audio_gain" => CardIconGlyph::AudioGain,
        "core.audio_delay" => CardIconGlyph::AudioDelay,
        "core.audio_mixer" => CardIconGlyph::AudioMixer,
        "core.screen_region" => CardIconGlyph::ScreenRegion,
        "core.trimasel_input" => CardIconGlyph::Trimasel,
        "core.rvc" => CardIconGlyph::VoiceChanger,
        "core.talk_ai" => CardIconGlyph::TalkAi,
        _ if runtimes::is_speech(kind) => CardIconGlyph::Speech,
        "core.caption" => CardIconGlyph::Caption,
        "core.avatar_link" => CardIconGlyph::AvatarLink,
        "core.chatbox" => CardIconGlyph::Chatbox,
        "core.output" => CardIconGlyph::VirtualMic,
        "core.speaker_output" => CardIconGlyph::SpeakerOut,
        "core.file.srt" | "core.file.txt" | "core.file.translated_srt" | "core.file.wav" => CardIconGlyph::File,
        "core.file_append" => CardIconGlyph::FileAppend,
        "core.osc_send" => CardIconGlyph::OscSend,
        _ => CardIconGlyph::Plugin,
    }
}

/// The icon of a kind and its color on the canvas. The color follows the role as the icon does.
/// Functions that hold memory at the same time need different ones: the bars on the resources
/// page tell their parts apart by it.
pub fn kind_visual(kind: &str, theme: &SegalTheme) -> (CardIconGlyph, Color) {
    let glyph = kind_glyph(kind);
    let color = match glyph {
        CardIconGlyph::Mic
        | CardIconGlyph::SpeakerListen
        | CardIconGlyph::VirtualMic
        | CardIconGlyph::SpeakerOut
        | CardIconGlyph::AudioGain
        | CardIconGlyph::AudioDelay
        | CardIconGlyph::AudioMixer => port_kind_color(PortKind::Audio, theme),
        CardIconGlyph::Trimasel
        | CardIconGlyph::TextInput
        | CardIconGlyph::FocusedTextInput
        | CardIconGlyph::Ocr
        | CardIconGlyph::ScreenRegion
        | CardIconGlyph::Translate
        | CardIconGlyph::RateLimit
        | CardIconGlyph::Debounce
        | CardIconGlyph::TextReplace
        | CardIconGlyph::TextTemplate
        | CardIconGlyph::TextSplit
        | CardIconGlyph::PhraseSource
        | CardIconGlyph::Sleep
        | CardIconGlyph::Counter
        | CardIconGlyph::ToggleGate
        | CardIconGlyph::Switch
        | CardIconGlyph::LanguageDetect
        | CardIconGlyph::RandomChoice
        | CardIconGlyph::File
        | CardIconGlyph::FileAppend => port_kind_color(PortKind::Text, theme),
        CardIconGlyph::TriggerHotkey | CardIconGlyph::TriggerInterval | CardIconGlyph::TriggerAudioLevel => theme.palette.speaker_c,
        CardIconGlyph::Asr | CardIconGlyph::Caption | CardIconGlyph::CaptionDelay => if theme.palette.is_light() { Color::hex(0x2259a0) } else { Color::hex(0x60a5fa) },
        CardIconGlyph::Speech | CardIconGlyph::Glossary => if theme.palette.is_light() { Color::hex(0x106745) } else { Color::hex(0x34d399) },
        CardIconGlyph::VoiceChanger => if theme.palette.is_light() { Color::hex(0x9b2663) } else { Color::hex(0xf472b6) },
        CardIconGlyph::TalkAi
        | CardIconGlyph::AvatarLink
        | CardIconGlyph::Chatbox
        | CardIconGlyph::OscSend
        | CardIconGlyph::Plugin => theme.palette.state_warning,
    };
    (glyph, color)
}

/// Port color fixed strictly by [`PortKind`] (Audio = teal, Text = purple, Image = sky blue).
pub fn port_kind_color(kind: PortKind, theme: &SegalTheme) -> Color {
    match kind {
        PortKind::Audio => if theme.palette.is_light() { Color::hex(0x08635c) } else { PORT_AUDIO_COLOR },
        PortKind::Text => if theme.palette.is_light() { Color::hex(0x6338aa) } else { PORT_TEXT_COLOR },
        PortKind::Event => theme.palette.speaker_c,
        PortKind::Image => if theme.palette.is_light() { Color::hex(0x075c86) } else { PORT_IMAGE_COLOR },
    }
}

/// The name of what runs a node, as the settings call it. speech.cpp has no other words there.
fn runtime_name(runtime: &Runtime) -> String {
    const SPEECHCPP: &str = "speech.cpp"; // i18n-exempt: the name of the program
    const IRODORI_CPU: &str = "irodori-cpu"; // i18n-exempt: the name of the program
    match runtime.engine {
        transcription_page::LOCAL_ENGINE | tts_page::SPEECHCPP => SPEECHCPP.to_owned(),
        tts_page::IRODORI_CPU => IRODORI_CPU.to_owned(),
        // The one in the app has the plain name, as the engine the app recommends of the two.
        tts_page::VOICEVOX_CORE => installed_name("voicevox"),
        "voicevox" => ng::runtime::VOICEVOX.to_string(),
        engine if runtime.feature == RECOGNITION => transcription_page::engine_name(engine),
        engine => installed_name(engine),
    }
}

/// The name of a speech engine that the user installs.
fn installed_name(engine: &str) -> String {
    tts_page::installed_engine(engine).map_or(engine, |engine| engine.name).to_owned()
}

/// The name of a node of `feature` that `runtime` runs.
fn named_for(feature: &str, runtime: &str) -> String {
    if feature == RECOGNITION { tr!(ng::runtime::ASR, runtime = runtime) } else { tr!(ng::runtime::TTS, runtime = runtime) }.to_string()
}

fn runtime_description(runtime: &Runtime) -> String {
    use ng::runtime as words;
    // Where the audio goes: the company, not its model.
    let service = |name: &str| tr!(words::DESC_ASR_SERVICE, service = name).to_string();
    match runtime.engine {
        transcription_page::LOCAL_ENGINE => words::DESC_ASR_SPEECHCPP.to_string(),
        "Groq_Whisper" => service("Groq"), // i18n-exempt: the name of a company
        "OpenAI_Whisper" => service("OpenAI"), // i18n-exempt: the name of a company
        "Custom_Whisper" => words::DESC_ASR_CUSTOM.to_string(),
        engine if runtime.feature == RECOGNITION => service(&transcription_page::engine_name(engine)),
        tts_page::SPEECHCPP => words::DESC_TTS_SPEECHCPP.to_string(),
        tts_page::IRODORI_CPU => words::DESC_TTS_IRODORI_CPU.to_string(),
        tts_page::VOICEVOX_CORE => words::DESC_TTS_VOICEVOX.to_string(),
        _ => words::DESC_TTS_INSTALLED.to_string(),
    }
}

/// Localized display name for a node kind (used as default card title and in Add Node dialog).
pub fn display_kind_name(kind: &str) -> String {
    if let Some(runtime) = runtimes::runtime_of(kind) {
        return named_for(runtime.feature, &runtime_name(runtime));
    }
    match kind {
        "core.mic" => ng::node_kind::MIC.to_string(),
        "core.speaker" => ng::stage2::KIND_SPEAKER_LISTEN.to_string(),
        "core.chat" => ng::stage2::KIND_TEXT_INPUT.to_string(),
        "core.ocr" => ng::stage2::KIND_OCR_SHORT.to_string(),
        "core.asr" => ng::stage2::KIND_ASR_SHORT.to_string(),
        "core.translate" => ng::node_kind::TRANSLATE.to_string(),
        "core.glossary" => ng::stage2::KIND_GLOSSARY.to_string(),
        "core.rate_limit" => ng::stage2::KIND_RATE_LIMIT.to_string(),
        "core.debounce" => ng::stage2::KIND_DEBOUNCE.to_string(),
        "core.text_replace" => ng::stage2::KIND_TEXT_REPLACE.to_string(),
        "core.text_template" => ng::stage2::KIND_TEXT_TEMPLATE.to_string(),
        "core.text_split" => ng::stage2::KIND_TEXT_SPLIT.to_string(),
        "core.phrase_source" => ng::stage2::KIND_PHRASE_SOURCE.to_string(),
        "core.sleep" => ng::stage2::KIND_SLEEP.to_string(),
        "core.counter" => ng::stage2::KIND_COUNTER.to_string(),
        "core.toggle_gate" => ng::stage2::KIND_TOGGLE_GATE.to_string(),
        "core.switch" => ng::stage2::KIND_SWITCH.to_string(),
        "core.language_detect" => ng::stage2::KIND_LANGUAGE_DETECT.to_string(),
        "core.random_choice" => ng::stage2::KIND_RANDOM_CHOICE.to_string(),
        "core.trigger.hotkey" => ng::stage2::KIND_TRIGGER_HOTKEY.to_string(),
        "core.trigger.interval" => ng::stage2::KIND_TRIGGER_INTERVAL.to_string(),
        "core.trigger.audio_level" => ng::stage2::KIND_TRIGGER_AUDIO_LEVEL.to_string(),
        "core.caption_delay" => ng::stage2::KIND_CAPTION_DELAY.to_string(),
        "core.audio_gain" => ng::stage2::KIND_AUDIO_GAIN.to_string(),
        "core.audio_delay" => ng::stage2::KIND_AUDIO_DELAY.to_string(),
        "core.audio_mixer" => ng::stage2::KIND_AUDIO_MIXER.to_string(),
        "core.screen_region" => ng::stage2::KIND_SCREEN_REGION.to_string(),
        "core.focused_text_input" => ng::stage2::KIND_FOCUSED_TEXT_INPUT.to_string(),
        "core.trimasel_input" => ng::stage2::KIND_TRIMASEL_INPUT.to_string(),
        "core.rvc" => ng::stage2::KIND_RVC_SHORT.to_string(),
        "core.talk_ai" => ng::stage2::KIND_TALK_AI.to_string(),
        "core.tts" => ng::node_kind::TTS.to_string(),
        "core.caption" => ng::stage2::KIND_CAPTION_OVERLAY.to_string(),
        "core.avatar_link" => ng::stage2::KIND_AVATAR_LINK.to_string(),
        "core.chatbox" => ng::stage2::KIND_VRCHAT_CHAT.to_string(),
        "core.output" => ng::stage2::KIND_VIRTUAL_MIC.to_string(),
        "core.speaker_output" => ng::stage2::KIND_SPEAKER_OUTPUT.to_string(),
        "core.file.srt" => ng::stage2::KIND_SRT_FILE.to_string(),
        "core.file.txt" => ng::node_kind::FILE_TXT.to_string(),
        "core.file.translated_srt" => ng::node_kind::FILE_TRANSLATED_SRT.to_string(),
        "core.file.wav" => ng::node_kind::FILE_WAV.to_string(),
        "core.file_append" => ng::stage2::KIND_FILE_APPEND.to_string(),
        "core.osc_send" => ng::stage2::KIND_OSC_SEND.to_string(),
        "core.plugin" => ng::stage2::KIND_PLUGIN.to_string(),
        _ => ng::node_kind::UNKNOWN.to_string(),
    }
}


/// The names for a card without room for the full one, the longest first. The last one of a node with a
/// runtime is what sets it apart from its like: the runtime, beside the icon of the feature.
pub(super) fn shorter_card_names(kind: &str) -> Vec<String> {
    let runtime = runtimes::runtime_of(kind).map(|runtime| match runtime.engine {
        "Custom_Whisper" => ng::runtime::CUSTOM.to_string(),
        _ => runtime_name(runtime),
    });
    short_card_name(kind).into_iter().chain(runtime).collect()
}

/// Only the painted card may use this label. Search and assistive technology
/// use the full title, including any name chosen by the user.
pub(super) fn short_card_name(kind: &str) -> Option<String> {
    use ng::card_name as short;
    let key = match kind {
        "core.asr.custom" => return Some(named_for(RECOGNITION, &ng::runtime::CUSTOM.to_string())),
        "core.speaker" => short::SPEAKER,
        "core.chat" => short::CHAT,
        "core.ocr" => short::OCR,
        "core.asr" => short::ASR,
        "core.translate" => short::TRANSLATE,
        "core.glossary" => short::GLOSSARY,
        "core.rate_limit" => short::RATE_LIMIT,
        "core.debounce" => short::DEBOUNCE,
        "core.text_replace" => short::TEXT_REPLACE,
        "core.text_template" => short::TEXT_TEMPLATE,
        "core.text_split" => short::TEXT_SPLIT,
        "core.phrase_source" => short::PHRASE_SOURCE,
        "core.sleep" => short::SLEEP,
        "core.counter" => short::COUNTER,
        "core.toggle_gate" => short::TOGGLE_GATE,
        "core.switch" => short::SWITCH,
        "core.language_detect" => short::LANGUAGE_DETECT,
        "core.random_choice" => short::RANDOM_CHOICE,
        "core.trigger.hotkey" => short::TRIGGER_HOTKEY,
        "core.trigger.interval" => short::TRIGGER_INTERVAL,
        "core.trigger.audio_level" => short::TRIGGER_AUDIO_LEVEL,
        "core.caption_delay" => short::CAPTION_DELAY,
        "core.audio_gain" => short::AUDIO_GAIN,
        "core.audio_delay" => short::AUDIO_DELAY,
        "core.audio_mixer" => short::AUDIO_MIXER,
        "core.screen_region" => short::SCREEN_REGION,
        "core.rvc" => short::RVC,
        "core.talk_ai" => short::TALK_AI,
        "core.tts" => short::TTS,
        "core.caption" => short::CAPTION,
        "core.avatar_link" => ng::stage2::KIND_AVATAR_LINK,
        "core.chatbox" => short::CHATBOX,
        "core.output" => short::OUTPUT,
        "core.speaker_output" => short::SPEAKER_OUTPUT,
        "core.file.srt" => short::FILE_SRT,
        "core.file.translated_srt" => short::FILE_TRANSLATED_SRT,
        "core.file.txt" => short::FILE_TXT,
        "core.file.wav" => short::FILE_WAV,
        "core.file_append" => short::FILE_APPEND,
        "core.osc_send" => short::OSC_SEND,
        _ => return None,
    };
    Some(key.to_string())
}

/// One-line description of a node kind for the Add Node dialog and detail panel.
pub fn kind_description(kind: &str) -> String {
    if let Some(runtime) = runtimes::runtime_of(kind) {
        return runtime_description(runtime);
    }
    match kind {
        "core.mic" => ng::stage2::DESC_MIC.to_string(),
        "core.speaker" => ng::stage2::DESC_SPEAKER.to_string(),
        "core.chat" => ng::stage2::DESC_CHAT.to_string(),
        "core.ocr" => ng::stage2::DESC_OCR.to_string(),
        "core.asr" => ng::stage2::DESC_ASR.to_string(),
        "core.translate" => ng::stage2::DESC_TRANSLATE.to_string(),
        "core.glossary" => ng::stage2::DESC_GLOSSARY.to_string(),
        "core.rate_limit" => ng::stage2::DESC_RATE_LIMIT.to_string(),
        "core.debounce" => ng::stage2::DESC_DEBOUNCE.to_string(),
        "core.text_replace" => ng::stage2::DESC_TEXT_REPLACE.to_string(),
        "core.text_template" => ng::stage2::DESC_TEXT_TEMPLATE.to_string(),
        "core.text_split" => ng::stage2::DESC_TEXT_SPLIT.to_string(),
        "core.phrase_source" => ng::stage2::DESC_PHRASE_SOURCE.to_string(),
        "core.sleep" => ng::stage2::DESC_SLEEP.to_string(),
        "core.counter" => ng::stage2::DESC_COUNTER.to_string(),
        "core.toggle_gate" => ng::stage2::DESC_TOGGLE_GATE.to_string(),
        "core.switch" => ng::stage2::DESC_SWITCH.to_string(),
        "core.language_detect" => ng::stage2::DESC_LANGUAGE_DETECT.to_string(),
        "core.random_choice" => ng::stage2::DESC_RANDOM_CHOICE.to_string(),
        "core.trigger.hotkey" => ng::stage2::DESC_TRIGGER_HOTKEY.to_string(),
        "core.trigger.interval" => ng::stage2::DESC_TRIGGER_INTERVAL.to_string(),
        "core.trigger.audio_level" => ng::stage2::DESC_TRIGGER_AUDIO_LEVEL.to_string(),
        "core.caption_delay" => ng::stage2::DESC_CAPTION_DELAY.to_string(),
        "core.audio_gain" => ng::stage2::DESC_AUDIO_GAIN.to_string(),
        "core.audio_delay" => ng::stage2::DESC_AUDIO_DELAY.to_string(),
        "core.audio_mixer" => ng::stage2::DESC_AUDIO_MIXER.to_string(),
        "core.screen_region" => ng::stage2::DESC_SCREEN_REGION.to_string(),
        "core.focused_text_input" => ng::stage2::DESC_FOCUSED_TEXT_INPUT.to_string(),
        "core.trimasel_input" => ng::stage2::DESC_TRIMASEL_INPUT.to_string(),
        "core.rvc" => ng::stage2::DESC_RVC.to_string(),
        "core.talk_ai" => ng::stage2::DESC_TALK_AI.to_string(),
        "core.tts" => ng::stage2::DESC_TTS.to_string(),
        "core.caption" => ng::stage2::DESC_CAPTION.to_string(),
        "core.avatar_link" => ng::stage2::DESC_AVATAR_LINK.to_string(),
        "core.chatbox" => ng::stage2::DESC_CHATBOX.to_string(),
        "core.output" => ng::stage2::DESC_VIRTUAL_MIC.to_string(),
        "core.speaker_output" => ng::stage2::DESC_SPEAKER_OUTPUT.to_string(),
        "core.file.srt" => ng::stage2::DESC_SRT.to_string(),
        "core.file.txt" => ng::stage2::DESC_TXT.to_string(),
        "core.file.translated_srt" => ng::stage2::DESC_TRANSLATED_SRT.to_string(),
        "core.file.wav" => ng::stage2::DESC_WAV.to_string(),
        "core.file_append" => ng::stage2::DESC_FILE_APPEND.to_string(),
        "core.osc_send" => ng::stage2::DESC_OSC_SEND.to_string(),
        _ => ng::stage2::DESC_PLUGIN.to_string(),
    }
}

/// Category heading label for the Add Node dialog.
pub fn category_label(cat: NodeCategory) -> String {
    match cat {
        NodeCategory::Input => ng::stage2::CAT_INPUT.to_string(),
        NodeCategory::RecognizeTransform => ng::stage2::CAT_RECOGNIZE.to_string(),
        NodeCategory::Speech => ng::stage2::CAT_SPEECH.to_string(),
        NodeCategory::Output => ng::stage2::CAT_OUTPUT.to_string(),
        NodeCategory::Utility => ng::stage2::CAT_UTILITY.to_string(),
        NodeCategory::Extension => ng::stage2::CAT_EXTENSION.to_string(),
    }
}

/// The name of a port: the type of what goes through it, in the same word on every node. Two ports
/// of one type on the same side add after it what each of them takes.
pub fn port_display_label(kind: &str, dir: PortDirection, port_id: &str, port_kind: PortKind) -> String {
    match (kind, dir, port_id) {
        ("core.caption", PortDirection::In, "text") => ng::PORT_TEXT_ORIGINAL,
        ("core.caption", PortDirection::In, "translated") => ng::PORT_TEXT_TRANSLATED,
        ("core.switch", PortDirection::Out, "match") => ng::settings::PORT_TEXT_MATCH,
        ("core.switch", PortDirection::Out, "else") => ng::settings::PORT_TEXT_ELSE,
        _ => super::search::port_label(port_kind),
    }
    .to_string()
}

/// What a node still has to be given before it can run.
pub(super) fn missing_setup(kind: &str, cfg: &NodeConfigSummary) -> Option<astarot_i18n::Key> {
    if !cfg.populated {
        return None;
    }
    if let Some(runtime) = runtimes::runtime_of(kind) {
        return missing_in_runtime(runtime, cfg);
    }
    let unset = |device: &str| device.trim().is_empty() || device == "NoDevice";
    let (missing, words) = match kind {
        "core.avatar_link" => (!cfg.avatar_link, ng::stage2::AVATAR_LINK_OFF),
        "core.mic" => (!cfg.auto_mic_select && unset(&cfg.mic_device), ng::stage2::SUMMARY_DEVICE_UNSET),
        "core.speaker" => (!cfg.auto_speaker_select && unset(&cfg.speaker_device), ng::stage2::SUMMARY_DEVICE_UNSET),
        _ => return None,
    };
    missing.then_some(words)
}

fn missing_in_runtime(runtime: &Runtime, cfg: &NodeConfigSummary) -> Option<astarot_i18n::Key> {
    use ng::stage2 as words;
    let (missing, words) = match (runtime.feature, runtime.engine) {
        (RECOGNITION, transcription_page::LOCAL_ENGINE) => (cfg.asr_external.is_none() && short_model_label(&cfg.asr_model).is_empty(), words::SUMMARY_MODEL_UNSET),
        (RECOGNITION, _) if !cfg.services_run => (true, words::SUMMARY_WINDOWS_ONLY),
        (RECOGNITION, engine) => (!cfg.recognition_services.contains_key(engine), words::SUMMARY_KEY_UNSET),
        (_, tts_page::SPEECHCPP) => (!cfg.tts_external && short_model_label(&cfg.tts_model).is_empty(), words::SUMMARY_MODEL_UNSET),
        (_, tts_page::IRODORI_CPU) if !cfg.irodori_cpu_runs => (true, words::SUMMARY_LINUX_ONLY),
        (_, tts_page::IRODORI_CPU) => (short_model_label(&cfg.tts_model).is_empty(), words::SUMMARY_MODEL_UNSET),
        (_, engine) => (speaker_of(cfg, engine).is_empty(), words::SUMMARY_VOICE_UNSET),
    };
    missing.then_some(words)
}

/// The voice chosen for a speech engine, or nothing.
fn speaker_of<'a>(cfg: &'a NodeConfigSummary, engine: &str) -> &'a str {
    cfg.voices.get(engine).map_or("", |voice| voice.speaker.trim())
}

/// Shortens a model path or catalog filename for display.
fn short_model_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let file = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    file.trim_end_matches(".gguf")
        .trim_end_matches(".onnx")
        .trim_end_matches(".pth")
        .to_owned()
}

fn format_compute_device(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => "GPU/Auto".to_owned(),
        "cpu" => "CPU".to_owned(),
        "gpu" | "cuda" | "dml" | "directml" | "vulkan" => "GPU".to_owned(),
        other if other.starts_with("vulkan") => format!("GPU ({})", raw.trim()),
        _ => raw.trim().to_owned(),
    }
}

pub(super) fn translation_enabled(node: &GraphNode, project: &Project) -> bool {
    node
        .settings
        .get("route")
        .and_then(serde_json::Value::as_str)
        .map(|rid| project.routes.get(rid).translate)
        .or_else(|| node.settings.get("translate").and_then(serde_json::Value::as_bool))
        .unwrap_or(true)
}

/// What is chosen for a node that has no field of its own on the card, each with its name. The card
/// shows them under its settings.
pub(super) fn node_values(node: &GraphNode, project: &Project, cfg: &NodeConfigSummary) -> Vec<(astarot_i18n::Key, String)> {
    use ng::{settings::value, stage2};
    let or = |text: &str, otherwise: astarot_i18n::Key| if text.trim().is_empty() { otherwise.to_string() } else { text.to_owned() };
    if let Some(runtime) = runtimes::runtime_of(&node.kind) {
        let model = |model: &str| (value::MODEL, or(&short_model_label(model), stage2::SUMMARY_MODEL_UNSET));
        let external = |model: &str| vec![(value::MODEL, or(model, speech_servers::EXTERNAL))];
        return match (runtime.feature, runtime.engine) {
            (RECOGNITION, transcription_page::LOCAL_ENGINE) => match &cfg.asr_external {
                Some(model) => external(model),
                None => vec![model(&cfg.asr_model), (value::PROCESSOR, format_compute_device(&cfg.asr_device))],
            },
            (RECOGNITION, engine) => cfg.recognition_services.get(engine).map(|name| (value::MODEL, or(name, stage2::SUMMARY_MODEL_UNSET))).into_iter().collect(),
            (SPEECH, tts_page::SPEECHCPP) if cfg.tts_external => external(""),
            (SPEECH, tts_page::SPEECHCPP) => vec![model(&cfg.tts_model), (value::PROCESSOR, format_compute_device(&cfg.tts_device))],
            (SPEECH, tts_page::IRODORI_CPU) => vec![model(&cfg.tts_model), (value::PROCESSOR, "CPU".to_owned())],
            (_, engine) => {
                let speaker = (value::SPEAKER, or(speaker_of(cfg, engine), stage2::SUMMARY_VOICE_UNSET));
                // The engines that the user starts choose their own.
                let device = (engine == tts_page::VOICEVOX_CORE).then(|| (value::PROCESSOR, if cfg.voicevox_device.is_empty() { "CPU".to_owned() } else { cfg.voicevox_device.clone() }));
                [Some(speaker), device].into_iter().flatten().collect()
            }
        };
    }
    match node.kind.as_str() {
        "core.chat" => vec![(value::HOTKEY, cfg.quick_chat_hotkey.clone().unwrap_or_else(|| stage2::SUMMARY_HOTKEY_UNSET.to_string()))],
        "core.translate" => vec![(value::TRANSLATOR, engine_label(project.engine_of(project.preset_of_node(node))))],
        "core.glossary" => {
            let counts = tr!(stage2::SUMMARY_GLOSSARY_COUNTS, builtin = cfg.vocabulary_builtin_count, user = cfg.vocabulary_user_count);
            vec![(value::TERMS, counts.to_string())]
        }
        "core.rvc" => vec![(value::PROCESSOR, format_compute_device(&cfg.rvc_device))],
        "core.talk_ai" => {
            let partner = match cfg.talk_ai_provider.as_str() {
                "gemini" => stage2::SUMMARY_TALK_AI_GEMINI,
                "vllm_omni" => stage2::SUMMARY_TALK_AI_LOCAL,
                "codex" => stage2::SUMMARY_TALK_AI_CODEX,
                "chatgpt_plan" => stage2::SUMMARY_TALK_AI_CHATGPT_PLAN,
                _ => stage2::SUMMARY_TALK_AI_OPENAI,
            };
            let avatar = cfg.talk_ai_avatar_model.rsplit(['/', '\\']).next().map(str::trim).filter(|name| !name.is_empty());
            let avatar = avatar.map(|name| (value::AVATAR, name.to_owned()));
            [(value::PARTNER, partner.to_string())].into_iter().chain(avatar).collect()
        }
        "core.caption" => {
            let place = match (cfg.caption_vr, cfg.caption_desktop) {
                (true, true) => stage2::SUMMARY_CAPTION_VR_DESKTOP,
                (true, false) => stage2::SUMMARY_CAPTION_VR_ONLY,
                (false, true) => stage2::SUMMARY_CAPTION_DESKTOP_ONLY,
                (false, false) => stage2::SUMMARY_CAPTION_OFF,
            };
            let lines = if cfg.caption_multiline { stage2::SUMMARY_CAPTION_MULTILINE } else { stage2::SUMMARY_CAPTION_SINGLE };
            vec![(value::SHOWN_ON, place.to_string()), (value::LINES, lines.to_string())]
        }
        "core.avatar_link" => vec![(value::SENT_BY, stage2::AVATAR_LINK_OSC.to_string())],
        "core.chatbox" => vec![(value::SENT_BY, stage2::SUMMARY_CHATBOX_OSC.to_string())],
        "core.speaker_output" => vec![(value::OUTPUT, or(&cfg.speaker_output_device, stage2::SUMMARY_SYSTEM_DEFAULT))],
        "core.file.srt" | "core.file.txt" | "core.file.translated_srt" | "core.file.wav" => {
            let folder = cfg.srt_log_dir.as_deref().map(str::trim).filter(|dir| !dir.is_empty()).map(|dir| dir.rsplit(['/', '\\']).next().unwrap_or(dir));
            vec![(value::FOLDER, folder.map_or_else(|| stage2::SUMMARY_DEFAULT_FOLDER.to_string(), str::to_owned))]
        }
        "core.plugin" => {
            let command = node.settings.get("command").and_then(|command| command.as_str()).map(str::trim);
            vec![(value::COMMAND, or(command.unwrap_or_default(), stage2::SUMMARY_PLUGIN_UNSET))]
        }
        _ => Vec::new(),
    }
}

/// What is chosen for one node, in one line without any made-up value: for the details, the search
/// and assistive technology.
pub fn real_status_summary(node: &GraphNode, project: &Project, cfg: &NodeConfigSummary) -> String {
    let capture = |device: &str, auto: bool| {
        if !device.trim().is_empty() && device != "NoDevice" {
            device.to_owned()
        } else if auto {
            ng::stage2::SUMMARY_AUTO_DEVICE.to_string()
        } else if cfg.populated {
            ng::stage2::SUMMARY_DEVICE_UNSET.to_string()
        } else {
            ng::summary::DEVICE_DEFAULT.to_string()
        }
    };
    match node.kind.as_str() {
        "core.mic" => capture(&cfg.mic_device, cfg.auto_mic_select),
        "core.speaker" => capture(&cfg.speaker_device, cfg.auto_speaker_select),
        "core.chat" => match &cfg.quick_chat_hotkey {
            Some(keys) => tr!(ng::stage2::SUMMARY_HOTKEY_OPEN, keys = keys.as_str()).to_string(),
            None => ng::stage2::SUMMARY_HOTKEY_UNSET.to_string(),
        },
        "core.ocr" => ng::node_kind::OCR.to_string(),
        "core.translate" => {
            let tab = project.preset_of_node(node);
            if !translation_enabled(node, project) {
                return tr!(ng::summary::TRANSLATE_OFF, tab = tab).to_string();
            }
            let langs = project.languages_at(node, tab);
            let engine = project.engine_of(tab);
            if langs.trim().is_empty() {
                engine.to_owned()
            } else {
                format!("{langs} ・ {engine}")
            }
        }
        "core.rvc" => {
            let pitch = if cfg.rvc_pitch >= 0 {
                format!("+{}", cfg.rvc_pitch)
            } else {
                cfg.rvc_pitch.to_string()
            };
            let dev = format_compute_device(&cfg.rvc_device);
            tr!(ng::stage2::SUMMARY_RVC_PITCH, pitch = pitch, device = dev).to_string()
        }
        "core.rate_limit" => {
            let secs = node.rate_limit_interval_ms() as f64 / 1000.0;
            let overflow = if node.rate_limit_overflow() == "queue" {
                ng::settings::RATE_LIMIT_QUEUE.to_string()
            } else {
                ng::settings::RATE_LIMIT_DROP.to_string()
            };
            format!("{secs:.1}s ・ {overflow}")
        }
        "core.debounce" => {
            let secs = node.debounce_window_ms() as f64 / 1000.0;
            let mode = if node.debounce_mode() == "any" {
                ng::settings::DEBOUNCE_ANY.to_string()
            } else {
                ng::settings::DEBOUNCE_DUPLICATE.to_string()
            };
            format!("{secs:.1}s ・ {mode}")
        }
        "core.text_replace" => {
            let max_chars = node.text_max_chars();
            if max_chars > 0 {
                format!("≤{max_chars}")
            } else {
                ng::stage2::KIND_TEXT_REPLACE.to_string()
            }
        }
        "core.text_template" => node.text_template().to_owned(),
        "core.text_split" => {
            let max_chars = node.split_max_chars();
            let interval_ms = node.split_interval_ms();
            if interval_ms > 0 {
                format!("{max_chars} ・ {:.1}s", interval_ms as f64 / 1000.0)
            } else {
                format!("{max_chars}")
            }
        }
        "core.phrase_source" => {
            let phrase = node.phrase_text().trim();
            if phrase.is_empty() {
                ng::stage2::KIND_PHRASE_SOURCE.to_string()
            } else {
                phrase.to_owned()
            }
        }
        "core.sleep" => format!("{:.1}s", node.sleep_delay_ms() as f64 / 1000.0),
        "core.counter" => format!("1/{}", node.counter_every()),
        "core.toggle_gate" => {
            if node.gate_open() {
                ng::settings::GATE_OPEN_STATE.to_string()
            } else {
                ng::settings::GATE_CLOSED_STATE.to_string()
            }
        }
        "core.switch" => {
            let by = match node.switch_match_by() {
                "language" => ng::settings::SWITCH_BY_LANGUAGE.to_string(),
                "speaker" => ng::settings::SWITCH_BY_SPEAKER.to_string(),
                _ => ng::settings::SWITCH_BY_KEYWORD.to_string(),
            };
            let pat = node.switch_pattern().trim();
            if pat.is_empty() { by } else { format!("{by} ・ {pat}") }
        }
        "core.language_detect" => ng::stage2::KIND_LANGUAGE_DETECT.to_string(),
        "core.random_choice" => {
            let count = node
                .random_candidates()
                .split(['\n', '|'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .count();
            if count > 0 {
                format!("{count}")
            } else {
                ng::stage2::KIND_RANDOM_CHOICE.to_string()
            }
        }
        "core.trigger.hotkey" => {
            let keys = node.trigger_hotkey().trim();
            if keys.is_empty() {
                ng::stage2::SUMMARY_HOTKEY_UNSET.to_string()
            } else {
                keys.to_owned()
            }
        }
        "core.trigger.interval" => format!("{:.0}s", node.trigger_interval_ms() as f64 / 1000.0),
        "core.trigger.audio_level" => format!("{} dBFS", node.audio_threshold_db()),
        "core.caption_delay" => format!("{:.1}s", node.caption_delay_ms() as f64 / 1000.0),
        "core.audio_gain" => {
            let db = node.audio_gain_db();
            if db >= 0 { format!("+{db} dB") } else { format!("{db} dB") }
        }
        "core.audio_delay" => format!("{} ms", node.audio_delay_ms()),
        "core.audio_mixer" => ng::stage2::KIND_AUDIO_MIXER.to_string(),
        "core.screen_region" => {
            let (x, y, w, h) = node.screen_region_permille();
            let src = match node.screen_region_source() {
                "monitor" => ng::settings::REGION_SOURCE_MONITOR,
                "vr" => ng::settings::REGION_SOURCE_VR,
                _ => ng::settings::REGION_SOURCE_WINDOW,
            };
            format!("{src} · {}%,{}% {}×{}%", x / 10, y / 10, w / 10, h / 10)
        }
        "core.file_append" => format!("{} ({})", node.append_file(), node.append_format()),
        "core.osc_send" => format!("{}:{} {}", node.osc_host(), node.osc_port(), node.osc_address()),
        "core.output" => {
            if !cfg.virtual_mic_device.trim().is_empty() {
                cfg.virtual_mic_device.clone()
            } else if cfg.voice_routing == "managed" {
                ng::stage2::SUMMARY_MANAGED_ROUTE.to_string()
            } else {
                ng::stage2::SUMMARY_SYSTEM_DEFAULT.to_string()
            }
        }
        _ => {
            let values: Vec<String> = node_values(node, project, cfg).into_iter().map(|(_, value)| value).collect();
            if values.is_empty() { ng::STATUS_ON.to_string() } else { values.join(" ・ ") }
        }
    }
}

/// Who gets what an output node of this kind sends: other people in VRChat, only the user, or a
/// file. The graph has no other place that says it.
pub(super) fn outlet_words(kind: &str) -> Option<astarot_i18n::Key> {
    Some(match kind {
        "core.chatbox" => ng::sidebar::CHAT,
        "core.output" => ng::sidebar::VOICE,
        "core.caption" => ng::sidebar::CAPTIONS,
        "core.speaker_output" => ng::sidebar::SPEAKER,
        _ if kind.starts_with("core.file.") || kind == "core.file_append" => ng::LIVE_AUDIENCE_RECORDING,
        "core.osc_send" => ng::stage2::AVATAR_LINK_OSC,
        _ => return None,
    })
}

/// The state of a node and what is chosen for it, in one line for assistive technology, the tooltip
/// of the card and the list of a narrow window:
/// - Running: summary only
/// - StoppedBySafeMode: `安全モードで制限中 ・ <summary>`
/// - InputDisconnected: `入力が未接続 ・ <summary>`
/// - StoppedByWorkflow / EmergencyStopped: `停止中 ・ <summary>`
/// - SelfOff: `停止中 ・ <summary>` for server kinds, `オフ ・ <summary>` otherwise
pub fn format_card_status_line(kind: &str, state: NodeCardState, summary: &str) -> String {
    match state {
        NodeCardState::Running => summary.to_owned(),
        NodeCardState::Starting => format!("{} ・ {summary}", ng::stage2::STATUS_PREFIX_STARTING),
        NodeCardState::Failed => format!("{} ・ {summary}", ng::stage2::STATUS_PREFIX_FAILED),
        NodeCardState::ConsentRequired => ng::RESTORE_CARD.to_string(),
        NodeCardState::StoppedBySafeMode => {
            format!("{} ・ {summary}", ng::stage2::STATUS_PREFIX_SAFE_MODE)
        }
        NodeCardState::InputDisconnected => {
            format!("{} ・ {summary}", ng::stage2::STATUS_PREFIX_DISCONNECTED)
        }
        NodeCardState::StoppedByWorkflow | NodeCardState::EmergencyStopped => {
            format!("{} ・ {summary}", ng::stage2::STATUS_PREFIX_STOPPED)
        }
        NodeCardState::SelfOff => {
            let prefix = if is_server_kind(kind) {
                ng::stage2::STATUS_PREFIX_STOPPED
            } else {
                ng::stage2::STATUS_PREFIX_OFF
            };
            format!("{prefix} ・ {summary}")
        }
    }
}

/// Filter criteria when the Add Node dialog is opened via Link Release.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkReleaseFilter {
    pub from_node: String,
    pub from_port: String,
    /// Direction of the port the user dragged FROM (the new node must provide the opposite direction).
    pub dragged_from: PortDirection,
    pub port_kind: PortKind,
    pub drop_graph_xy: [i32; 2],
}

/// Mode in which the Add Node dialog was opened.
#[derive(Clone, Debug, PartialEq)]
pub enum AddDialogMode {
    /// Opened from `＋ ノードを追加` -> picking a kind enters Placement Mode.
    Palette,
    /// Opened by double-clicking empty canvas -> picking a kind places directly at `xy`.
    DirectPlace([i32; 2]),
    /// Opened by dropping a wire on empty canvas -> shows only matching kinds & connects on pick.
    LinkRelease(LinkReleaseFilter),
}

/// A registered plugin node chosen from the "Add a node" catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginNodeChoice {
    pub entry: Entry,
    pub declared_node: Option<String>,
}

/// One selectable tile in [`AddNodeDialog`]: either a built-in node kind or a registered plugin node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    pub kind: String,
    pub title: String,
    pub description: String,
    pub category: NodeCategory,
    pub plugin: Option<PluginNodeChoice>,
}

/// ADR-028-style display name for a registered plugin node (e.g. `文の変換（接頭辞を付ける見本）` /
/// `Text transform (Prefix)`).
pub fn plugin_node_display_name(manifest: &Manifest, declared_node: Option<&str>) -> String {
    let name = if manifest.id == "org.astarot.prefix"
        && matches!(declared_node, None | Some("prefix"))
    {
        ng::stage2::PLUGIN_EXAMPLE.to_string()
    } else if let Some(node) = declared_node.and_then(|id| manifest.declared_node(id)) {
        node.name.clone()
    } else {
        manifest.id.clone()
    };
    let role = declared_node
        .and_then(|id| manifest.declared_node(id))
        .and_then(|node| node.plugin_role());
    match role {
        Some("sink") => tr!(ng::runtime::PLUGIN_TEXT_SINK, name = name.as_str()).to_string(),
        Some("input") => tr!(ng::runtime::PLUGIN_TEXT_INPUT, name = name.as_str()).to_string(),
        Some("event_source") => tr!(ng::runtime::PLUGIN_EVENT_SOURCE, name = name.as_str()).to_string(),
        Some("event_sink") => tr!(ng::runtime::PLUGIN_EVENT_SINK, name = name.as_str()).to_string(),
        _ => tr!(ng::runtime::PLUGIN_TEXT_TRANSFORM, name = name.as_str()).to_string(),
    }
}

/// Catalog category for a registered plugin node.
pub fn plugin_node_category(manifest: &Manifest, declared_node: Option<&str>) -> NodeCategory {
    match declared_node
        .and_then(|id| manifest.declared_node(id))
        .map(|node| node.category)
    {
        Some(NodeCategoryTag::Input) => NodeCategory::Input,
        Some(NodeCategoryTag::Transform) => NodeCategory::RecognizeTransform,
        Some(NodeCategoryTag::Sink) => NodeCategory::Output,
        Some(NodeCategoryTag::Extension) | None => NodeCategory::Extension,
    }
}

/// One-line description for a registered plugin node tile.
pub fn plugin_node_description(manifest: &Manifest, declared_node: Option<&str>) -> String {
    if let Some(node) = declared_node.and_then(|id| manifest.declared_node(id)) {
        let trimmed = node.description.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    format!("{} · {}", manifest.id, kind_description("core.plugin"))
}

/// Action emitted by [`AddNodeDialog`].
#[derive(Clone, Debug, PartialEq)]
pub enum AddDialogAction {
    ChooseKind { kind: String, mode: AddDialogMode },
    ChoosePlugin { choice: PluginNodeChoice, mode: AddDialogMode },
    Close,
}

mod palette;

/// Searchable Add Node / Link Release dialog.
#[derive(Debug, Default)]
pub struct AddNodeDialog {
    pub mode: Option<AddDialogMode>,
    pub query: String,
    /// Whether the recognition services run on this system. The list has their nodes only then.
    pub services_run: bool,
    /// Whether `irodori-cpu` runs on this system (Linux only, ADR-031).
    pub irodori_cpu_runs: bool,
    /// Registered plugins whose declared nodes appear directly in the catalog (ADR-028 style).
    pub plugins: Vec<Entry>,
    focus_search: bool,
    browser: palette::Browser,
}

impl AddNodeDialog {
    pub fn is_open(&self) -> bool {
        self.mode.is_some()
    }

    pub fn open(&mut self, mode: AddDialogMode) {
        self.browser.reset();
        self.mode = Some(mode);
        self.query.clear();
        self.focus_search = true;
    }

    pub fn close(&mut self) {
        self.mode = None;
        self.query.clear();
    }

    /// Returns the matching built-in node kinds for the current dialog mode and search query.
    pub fn filtered_kinds(&self) -> Vec<&'static str> {
        let Some(mode) = &self.mode else {
            return Vec::new();
        };
        let tokens: Vec<String> = self
            .query
            .trim()
            .split_whitespace()
            .map(normalize_search)
            .collect();

        ADDABLE_NODE_KINDS
            .iter()
            .copied()
            .filter(|kind| self.services_run || !runtimes::is_recognition(kind) || *kind == "core.asr.speechcpp")
            .filter(|kind| self.irodori_cpu_runs || *kind != "core.tts.irodori_cpu")
            .filter(|kind| {
                // Link Release mode filters strictly to kinds having a compatible port in the required direction.
                if let AddDialogMode::LinkRelease(filter) = mode {
                    let (in_ports, out_ports) = ports_for_kind(kind);
                    let target_ports = match filter.dragged_from {
                        PortDirection::Out => in_ports,
                        PortDirection::In => out_ports,
                    };
                    if !target_ports.iter().any(|p| p.kind == filter.port_kind) {
                        return false;
                    }
                }
                if tokens.is_empty() {
                    return true;
                }
                let blob = normalize_search(&format!(
                    "{} {} {} {} {}",
                    kind,
                    display_kind_name(kind),
                    kind_description(kind),
                    category_label(category_for_kind(kind)),
                    alias_words(kind),
                ));
                tokens.iter().all(|tok| blob.contains(tok.as_str()))
            })
            .collect()
    }

    /// Returns the matching catalog entries (built-in kinds plus registered plugin nodes)
    /// for the current dialog mode and search query.
    pub fn filtered_entries(&self) -> Vec<CatalogEntry> {
        let Some(mode) = &self.mode else {
            return Vec::new();
        };
        let tokens: Vec<String> = self
            .query
            .trim()
            .split_whitespace()
            .map(normalize_search)
            .collect();

        let plugin_tiles_exist = self.plugins.iter().any(|entry| {
            entry.manifest.protocol == 1 || ((entry.manifest.protocol >= 2 || entry.manifest.kind == "media") && !entry.manifest.nodes.is_empty())
        });

        let mut entries: Vec<CatalogEntry> = self
            .filtered_kinds()
            .into_iter()
            .filter(|kind| !(*kind == "core.plugin" && plugin_tiles_exist))
            .map(|kind| CatalogEntry {
                kind: kind.to_owned(),
                title: display_kind_name(kind),
                description: kind_description(kind),
                category: category_for_kind(kind),
                plugin: None,
            })
            .collect();

        let plugin_aliases = alias_words("core.plugin");
        let plugin_kind_name = display_kind_name("core.plugin");
        let mut push_plugin = |entry: &Entry, declared_node: Option<String>, role: Option<&str>| {
            if let AddDialogMode::LinkRelease(filter) = mode {
                let (in_ports, out_ports) = ports_for_plugin_role(role);
                let target_ports = match filter.dragged_from {
                    PortDirection::Out => in_ports,
                    PortDirection::In => out_ports,
                };
                if !target_ports.iter().any(|p| p.kind == filter.port_kind) {
                    return;
                }
            }
            let title = plugin_node_display_name(&entry.manifest, declared_node.as_deref());
            let description = plugin_node_description(&entry.manifest, declared_node.as_deref());
            let category = plugin_node_category(&entry.manifest, declared_node.as_deref());
            if !tokens.is_empty() {
                let blob = normalize_search(&format!(
                    "core.plugin {} {} {} {} {} {} {}",
                    entry.manifest.id,
                    declared_node.as_deref().unwrap_or(""),
                    title,
                    description,
                    category_label(category),
                    plugin_kind_name,
                    plugin_aliases,
                ));
                if !tokens.iter().all(|tok| blob.contains(tok.as_str())) {
                    return;
                }
            }
            entries.push(CatalogEntry {
                kind: "core.plugin".to_owned(),
                title,
                description,
                category,
                plugin: Some(PluginNodeChoice {
                    entry: entry.clone(),
                    declared_node,
                }),
            });
        };

        for entry in &self.plugins {
            if (entry.manifest.protocol >= 2 || entry.manifest.kind == "media") && !entry.manifest.nodes.is_empty() {
                for node in &entry.manifest.nodes {
                    push_plugin(entry, Some(node.id.clone()), node.plugin_role());
                }
            } else if entry.manifest.protocol == 1 {
                push_plugin(entry, None, None);
            }
        }

        entries
    }

    /// Draws the dialog and adds its controls to `stops`.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut TabStops, area: (f32, f32)) -> Option<AddDialogAction> {
        let mode = self.mode.clone()?;
        let heading = match &mode {
            AddDialogMode::Palette | AddDialogMode::DirectPlace(_) => {
                ng::stage2::ADD_NODE_TITLE.to_string()
            }
            AddDialogMode::LinkRelease(f) => match (f.dragged_from, f.port_kind) {
                (PortDirection::Out, PortKind::Audio) => ng::stage2::LINK_RELEASE_AUDIO_IN.to_string(),
                (PortDirection::In, PortKind::Audio) => ng::stage2::LINK_RELEASE_AUDIO_OUT.to_string(),
                (PortDirection::Out, PortKind::Event) => ng::stage2::LINK_RELEASE_EVENT_IN.to_string(),
                (PortDirection::In, PortKind::Event) => ng::stage2::LINK_RELEASE_EVENT_OUT.to_string(),
                (PortDirection::Out, PortKind::Image) => ng::stage2::LINK_RELEASE_IMAGE_IN.to_string(),
                (PortDirection::In, PortKind::Image) => ng::stage2::LINK_RELEASE_IMAGE_OUT.to_string(),
                (PortDirection::Out, PortKind::Text) => ng::stage2::LINK_RELEASE_TEXT_IN.to_string(),
                (PortDirection::In, PortKind::Text) => ng::stage2::LINK_RELEASE_TEXT_OUT.to_string(),
            },
        };
        self.show_browser(ui, theme, stops, &heading, mode, area)
    }
}

/// The program a plugin's confirmation asks about. This is the only time the user is asked for it:
/// what they allow is the copy, at every node and with every destination (ADR-023).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginConsent {
    /// Nothing is copied before the user agrees.
    Register { program: Candidate, replace: Option<Entry> },
    /// A copy whose permission is missing or out of date. `turn_on` is whether the question
    /// came up at the node's switch. `declared_node` keeps the chosen protocol-2 node across
    /// re-consent when `turn_on` is false.
    Allow {
        entry: Entry,
        turn_on: bool,
        declared_node: Option<String>,
    },
    /// A remote catalog or official registry package download. Nothing is downloaded before the
    /// user explicitly checks every required risk and license acknowledgement (stage 6b/6c).
    Download {
        offer: Box<astarot_core::plugin::PluginOffer>,
        replace: Option<Entry>,
    },
}

impl PluginConsent {
    pub fn program(&self) -> Option<(&Manifest, &str)> {
        match self {
            Self::Register { program, .. } => Some((&program.manifest, &program.sha256)),
            Self::Allow { entry, .. } => Some((&entry.manifest, &entry.sha256)),
            Self::Download { .. } => None,
        }
    }
}

/// Short localized label for one Stage 4 capability (ADR-034, Decision 10).
fn plugin_capability_name(cap: PluginCapability) -> String {
    match cap {
        PluginCapability::Resident => ng::stage2::PLUGIN_CAP_RESIDENT_NAME,
        PluginCapability::Input => ng::stage2::PLUGIN_CAP_INPUT_NAME,
        PluginCapability::Event => ng::stage2::PLUGIN_CAP_EVENT_NAME,
        PluginCapability::Actions => ng::stage2::PLUGIN_CAP_ACTIONS_NAME,
        PluginCapability::Network => ng::stage2::PLUGIN_CAP_NETWORK_NAME,
        other => return other.as_str().to_owned(),
    }.to_string()
}

/// Consent checkbox text for one Stage 4 capability (ADR-034, Decision 10).
pub fn plugin_capability_check(cap: PluginCapability) -> astarot_i18n::Key {
    match cap {
        PluginCapability::Resident => ng::stage2::PLUGIN_CAP_RESIDENT_CHECK,
        PluginCapability::Input => ng::stage2::PLUGIN_CAP_INPUT_CHECK,
        PluginCapability::Event => ng::stage2::PLUGIN_CAP_EVENT_CHECK,
        PluginCapability::Actions => ng::stage2::PLUGIN_CAP_ACTIONS_CHECK,
        PluginCapability::Network => ng::stage2::PLUGIN_CAP_NETWORK_CHECK,
        PluginCapability::Gpu => ng::stage2::PLUGIN_GRANT_GPU,
        PluginCapability::Synthesis => ng::stage2::PLUGIN_GRANT_SYNTHESIS,
        PluginCapability::PostSpeech => ng::stage2::PLUGIN_GRANT_POST_SPEECH,
        PluginCapability::LiveVoice => ng::stage2::PLUGIN_GRANT_LIVE_VOICE,
        PluginCapability::WindowRegion => ng::stage2::PLUGIN_GRANT_WINDOW_REGION,
        PluginCapability::AudioAi => ng::stage2::PLUGIN_GRANT_AUDIO_AI,
    }
}

/// Comma-separated localized capability summary for a plugin manifest, or `None` if empty.
pub fn plugin_declared_capabilities_line(manifest: &Manifest) -> Option<String> {
    let caps = manifest.required_capabilities();
    if manifest.kind == "media" || caps.is_empty() {
        return None;
    }
    let labels: Vec<String> = caps
        .iter()
        .map(|cap| format!("{} ({})", plugin_capability_name(*cap), cap.as_str()))
        .collect();
    Some(labels.join(" · "))
}

/// Formatted lines for declared Stage 4 actions (including VR menu badge and description).
pub fn plugin_declared_action_lines(manifest: &Manifest) -> Vec<String> {
    if manifest.actions.is_empty() {
        return Vec::new();
    }
    let vr_badge = ng::stage2::PLUGIN_VR_MENU_BADGE.to_string();
    manifest
        .actions
        .iter()
        .map(|act| {
            let desc = act.description.trim();
            match (act.vr_menu, desc.is_empty()) {
                (true, true) => format!("{} [{}]", act.label, vr_badge),
                (true, false) => format!("{} [{}] — {desc}", act.label, vr_badge),
                (false, true) => act.label.clone(),
                (false, false) => format!("{} — {desc}", act.label),
            }
        })
        .collect()
}

fn consent_info_card(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    heading: astarot_i18n::Key,
    key_prefix: &'static str,
    lines: &[String],
    mono: bool,
) {
    if lines.is_empty() {
        return;
    }
    ui.column()
        .w_fill()
        .bg(theme.palette.surface)
        .rounded(theme.radii.control)
        .border(1.0, theme.palette.border)
        .p(theme.spacing.small)
        .gap(theme.spacing.xsmall)
        .children(|ui| {
            ui.text(heading)
                .w_fill()
                .text_size(theme.typography.description)
                .font_weight(FontWeight::SEMIBOLD);
            for (idx, line) in lines.iter().enumerate() {
                ui.key((key_prefix, idx), |ui| {
                    let mut text = ui
                        .text(line)
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                    if mono {
                        text = text.mono();
                    }
                    let _ = text;
                });
            }
        });
}

/// The node names and functional types that a plugin declares, for the registration consent modal
/// (Decision 3) and the Plugins settings page.
pub fn plugin_declared_node_lines(manifest: &Manifest) -> Vec<(String, String)> {
    let transform_label = ng::stage2::PLUGIN_KIND_TEXT_FINAL.to_string();
    let sink_label = ng::stage2::PLUGIN_KIND_TEXT_SINK.to_string();
    if manifest.kind == "media" {
        return manifest.nodes.iter().map(|n| (n.name.clone(), n.kind.clone())).collect();
    }
    let input_label = ng::stage2::PLUGIN_KIND_TEXT_INPUT.to_string();
    let event_source_label = ng::stage2::PLUGIN_KIND_EVENT_SOURCE.to_string();
    let event_sink_label = ng::stage2::PLUGIN_KIND_EVENT_SINK.to_string();
    if manifest.protocol >= 2 && !manifest.nodes.is_empty() {
        manifest
            .nodes
            .iter()
            .map(|node| {
                let name = if manifest.id == "org.astarot.prefix" && node.id == "prefix" {
                    ng::stage2::PLUGIN_EXAMPLE.to_string()
                } else {
                    node.name.clone()
                };
                let label = match node.plugin_role() {
                    Some("sink") => sink_label.clone(),
                    Some("input") => input_label.clone(),
                    Some("event_source") => event_source_label.clone(),
                    Some("event_sink") => event_sink_label.clone(),
                    _ => transform_label.clone(),
                };
                (name, label)
            })
            .collect()
    } else {
        let name = if manifest.id == "org.astarot.prefix" {
            ng::stage2::PLUGIN_EXAMPLE.to_string()
        } else {
            manifest.id.clone()
        };
        vec![(name, transform_label)]
    }
}

/// Renders the body of the plugin permission dialog: program metadata, declared nodes,
/// declared capabilities/actions, base + capability checkboxes, trust warning and
/// Don't allow / Allow buttons.
/// Returns `Some(true)` on Allow, `Some(false)` on Don't allow, or `None` while open.
pub fn show_plugin_consent_body(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    mut stops: Option<&mut TabStops>,
    plugin: &PluginConsent,
    checks: &mut Vec<bool>,
) -> Option<bool> {
    if let PluginConsent::Download { offer, replace } = plugin {
        return show_plugin_download_consent_body(ui, theme, stops, offer, replace.as_ref(), checks);
    }
    let mut decision = None;
    let (info, sha256) = plugin.program().expect("local plugin consent has manifest");
    if matches!(plugin, PluginConsent::Register { replace: Some(_), .. }) {
        status_readout(
            ui,
            theme,
            ReadoutTone::Info,
            &ng::stage2::PLUGIN_UPDATE_RECONSENT.to_string(),
        );
    }
    let capabilities = info.required_capabilities();
    let mut items = vec![
        ng::stage2::PLUGIN_DATA.to_string(),
        ng::stage2::PLUGIN_RIGHTS.to_string(),
        ng::stage2::PLUGIN_BOTH_SIDES.to_string(),
        ng::stage2::PLUGIN_ONCE.to_string(),
    ];
    if info.kind == "media" {
        items.clear();
        items.push(ng::stage2::PLUGIN_RIGHTS.to_string());
        for grant in &info.capabilities {
            items.push(match grant.as_str() {
            "network" => ng::stage2::PLUGIN_GRANT_NETWORK.to_string(),
            "gpu" => ng::stage2::PLUGIN_GRANT_GPU.to_string(),
            "synthesis" => ng::stage2::PLUGIN_GRANT_SYNTHESIS.to_string(),
            "post_speech" => ng::stage2::PLUGIN_GRANT_POST_SPEECH.to_string(),
            "live_voice" => ng::stage2::PLUGIN_GRANT_LIVE_VOICE.to_string(),
            "window_region" => ng::stage2::PLUGIN_GRANT_WINDOW_REGION.to_string(),
            "audio_ai" => ng::stage2::PLUGIN_GRANT_AUDIO_AI.to_string(),
            _ => continue,
            });
        }
    } else {
        items.extend(capabilities.iter().map(|cap| plugin_capability_check(*cap).to_string()));
    }
    checks.resize(items.len(), false);

    // Keep Allow / Don't allow buttons pinned below the scrollable details so
    // capability-rich protocol v3 manifests never push the action buttons off-screen.
    let body_max_h = (ui.window_size().1 - 180.0 * theme.ui_scaling_percent as f32 / 100.).max(160.0);
    ui.scroll().w_fill().max_h(body_max_h).children(|ui| {
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-sm">
                {
                    use cpui::IconName;
                    let p = theme.palette;
                    let small = theme.typography.description;
                    // Declared nodes, capabilities, actions and bundled files (Decision 3 & Decision 10).
                    let node_lines: Vec<String> = plugin_declared_node_lines(info)
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (name, kind))| {
                            let count = info.nodes.get(idx).map_or(0, |node| node.params.len());
                            if count > 0 {
                                format!("{name} · {kind} · {}", tr!(ng::stage2::PLUGIN_DECLARED_PARAMS_COUNT, count = count))
                            } else {
                                format!("{name} · {kind}")
                            }
                        })
                        .collect();
                    ui.column().w_fill().p(theme.spacing.small).gap(3).rounded(theme.radii.control).bg(p.surface).children(|ui| {
                        ui.flow().w_fill().items_center().gap(5).children(|ui| {
                            ui.icon(IconName::Layers).size(theme.typography.body).text_color(p.primary);
                            segal_cpui::view!(ui, theme, {
                                <text class="font-semibold">{format!("{} {}", info.id, info.version)}</text>
                            });
                            ui.row().rounded(small).px(5).border(1., p.border).children(|ui| {
                                ui.text(format!("{} · {}", info.license, tr!(ng::stage2::PLUGIN_PROTOCOL_LABEL, version = info.protocol))).text_size(small);
                            });
                        });
                        let mut program = info.program.clone();
                        if !node_lines.is_empty() {
                            program.push_str(&format!(" · {} · {}", ng::stage2::PLUGIN_DECLARED_NODES, node_lines.join(" · ")));
                        }
                        ui.text(program).w_fill().text_size(small);
                        ui.column().w_fill().p(4).rounded(theme.radii.small).bg(p.canvas).children(|ui| {
                            ui.text(tr!(ng::stage2::PROGRAM_DIGEST, digest = sha256).to_string()).w_fill().mono().selectable().text_size(small * 0.82);
                            if let PluginConsent::Register { program, .. } = plugin && let Some(archive_sha) = &program.archive_sha256 {
                                ui.text(format!("{}   {archive_sha}", ng::stage2::PLUGIN_ARCHIVE_SHA_LABEL)).w_fill().mono().selectable().text_size(small);
                            }
                        });
                    });
                    let warn = p.state_warning;
                    ui.row().w_fill().gap(5).p(theme.spacing.small).rounded(theme.radii.control).border(1., warn.alpha(0.45))
                        .bg(segal_cpui::tint_over(warn.alpha(0.1), p.surface)).children(|ui| {
                            ui.icon(IconName::Warning).size(small).text_color(warn);
                            ui.text(ng::stage2::PLUGIN_TRUST.to_string()).w_fill().text_size(small).text_color(warn);
                        });

                    if let Some(cap_line) = plugin_declared_capabilities_line(info) {
                        consent_info_card(ui, theme, ng::stage2::PLUGIN_DECLARED_CAPABILITIES, "plugin-consent-cap", &[cap_line], false);
                    }

                    let action_lines = plugin_declared_action_lines(info);
                    consent_info_card(ui, theme, ng::stage2::PLUGIN_DECLARED_ACTIONS, "plugin-consent-action", &action_lines, false);

                    let file_lines: Vec<String> = info
                        .files
                        .iter()
                        .map(|file| {
                            let short = &file.sha256[..file.sha256.len().min(12)];
                            format!("{} · {short}…", file.path)
                        })
                        .collect();
                    consent_info_card(ui, theme, ng::stage2::PLUGIN_BUNDLED_FILES, "plugin-consent-file", &file_lines, true);

                    ui.column()
                        .w_fill()
                        .bg(theme.palette.surface)
                        .rounded(theme.radii.control)
                        .border(1.0, theme.palette.border)
                        .p(theme.spacing.small)
                        .gap(theme.spacing.xsmall)
                        .children(|ui| {
                            for (i, label) in items.iter().enumerate() {
                                if i > 0 { segal_cpui::separator(ui, theme); }
                                ui.key(("ng-consent-check", i), |ui| {
                                    use ng::stage2 as words;
                                    let headings = [
                                        (IconName::List, words::CONSENT_DATA), (IconName::ShieldCheck, words::CONSENT_RIGHTS),
                                        (IconName::Send, words::CONSENT_SCOPE), (IconName::Refresh, words::CONSENT_AGAIN),
                                    ];
                                    if info.kind != "media" && let Some((icon, title)) = headings.get(i) {
                                        segal_cpui::view!(ui, theme, {
                                            <row class="w-full items-center gap-[4]">
                                                {
                                                    ui.icon(*icon).size(small).text_color(p.secondary_text);
                                                    ui.text(title.to_string()).w_fill().text_size(small).font_weight(FontWeight::SEMIBOLD);
                                                }
                                            </row>
                                        });
                                    }
                                    let resp = ui.with_theme(cpui::Theme { font_size: small, ..ui.theme() }, |ui| {
                                        crate::first_run::wrapped_checkbox(ui, theme, &mut checks[i], label, false)
                                    });
                                    if let Some(stops) = stops.as_deref_mut() {
                                        stops.add(&resp);
                                    }
                                });
                            }
                        });
                }
            </col>
        });
    });


    let all_checked = checks.iter().all(|c| *c);
    let buttons = if ui.window_size().0 < 360.0 { ui.column() } else { ui.row() };
    buttons.w_fill().justify_end().gap(theme.spacing.small).children(|ui| {
        let cancel = ui
            .button(ng::stage2::PLUGIN_DENY.to_string())
            .small()
            .outline()
            .response();
        if let Some(stops) = stops.as_deref_mut() {
            stops.add(&cancel);
        }
        if cancel.clicked() {
            decision = Some(false);
        }
        let confirm = ui
            .button(ng::stage2::PLUGIN_ALLOW.to_string())
            .small()
            .when(all_checked, |b| b.primary())
            .when(!all_checked, |b| b.outline())
            .disabled(!all_checked)
            .response();
        if all_checked && let Some(stops) = stops.as_deref_mut() {
            stops.add(&confirm);
        }
        if confirm.clicked() && all_checked {
            decision = Some(true);
        }
    });
    decision
}

fn show_plugin_download_consent_body(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    mut stops: Option<&mut TabStops>,
    offer: &astarot_core::plugin::PluginOffer,
    replace: Option<&Entry>,
    checks: &mut Vec<bool>,
) -> Option<bool> {
    let mut decision = None;

    let body_max_h = (ui.window_size().1 - 180.0).max(240.0);
    ui.scroll()
        .w_fill()
        .max_h(body_max_h)
        .gap(theme.spacing.small)
        .children(|ui| {
            let (source_tone, source_label) =
                if offer.source_kind == astarot_core::plugin::OfferSourceKind::OfficialRegistry {
                    (
                        ReadoutTone::Info,
                        ng::stage2::PLUGIN_CONSENT_SOURCE_OFFICIAL.to_string(),
                    )
                } else {
                    (
                        ReadoutTone::Warning,
                        ng::stage2::PLUGIN_CONSENT_SOURCE_EXTERNAL.to_string(),
                    )
                };
            let warning = matches!(source_tone, ReadoutTone::Warning) || offer.different_package_host;
            let background = if warning { segal_cpui::tint_over(theme.palette.warning_tint, theme.palette.surface) } else { theme.palette.surface };
            ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(background).rounded(theme.radii.control).children(|ui| {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={source_tone} message={&source_label} />
                });
                if offer.different_package_host {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{ng::stage2::PLUGIN_CONSENT_DIFFERENT_HOST.to_string()}</text>
                    });
                }
            });

            if let Some(old) = replace {
                status_readout(
                    ui,
                    theme,
                    ReadoutTone::Info,
                    &ng::stage2::PLUGIN_UPDATE_RECONSENT.to_string(),
                );
                ui.text(&tr!(
                    ng::stage2::PLUGIN_CONSENT_VERSION_CHANGE,
                    old = old.manifest.version.as_str(),
                    new = offer.version.as_str()
                ))
                .w_fill()
                .text_size(theme.typography.description)
                .font_weight(FontWeight::SEMIBOLD);
            }

            let size = |bytes: u64| format!("{:.2} MB", bytes as f64 / 1_000_000.);
            segal_cpui::view!(ui, theme, {
                <row class="w-full gap-sm">
                    {
                        for (label, value) in [
                            (ng::stage2::ARCHIVE_SIZE, size(offer.archive_bytes)),
                            (ng::stage2::EXPANDED_SIZE, size(offer.unpacked_bytes)),
                            (ng::stage2::OFFER_LICENSE, offer.license.clone()),
                        ] {
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full p-sm gap-xs bg-surface rounded-control">
                                    <text class="text-description text-secondary">{label.to_string()}</text>
                                    <text class="w-full font-semibold">{value}</text>
                                </col>
                            });
                        }
                    }
                </row>
            });
            let mut lines = vec![
                format!("{} {}", offer.plugin_id, offer.version),
                tr!(ng::stage2::PLUGIN_CONSENT_CATALOG_HOST, host = offer.catalog_host.as_str()).to_string(),
                tr!(ng::stage2::PLUGIN_CONSENT_PACKAGE_HOST, host = offer.package_host.as_str()).to_string(),
            ];
            if !offer.publisher.is_empty() {
                lines.insert(1, offer.publisher.clone());
            }
            if !offer.repository.is_empty() {
                lines.push(offer.repository.clone());
            }
            for line in lines {
                segal_cpui::view!(ui, theme, {
                    <text class="w-full text-description">{&line}</text>
                });
            }

            if !offer.capabilities.is_empty() {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description">{ng::stage2::OFFER_CAPS.to_string()}</text>
                });
                ui.flow().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                    for capability in &offer.capabilities {
                        let label = match capability.as_str() {
                            "resident" => plugin_capability_name(PluginCapability::Resident),
                            "input" => plugin_capability_name(PluginCapability::Input),
                            "event" => plugin_capability_name(PluginCapability::Event),
                            "actions" => plugin_capability_name(PluginCapability::Actions),
                            "network" => plugin_capability_name(PluginCapability::Network),
                            "gpu" => ng::stage2::PLUGIN_GRANT_GPU.to_string(),
                            "synthesis" => ng::stage2::PLUGIN_GRANT_SYNTHESIS.to_string(),
                            "post_speech" => ng::stage2::PLUGIN_GRANT_POST_SPEECH.to_string(),
                            "live_voice" => ng::stage2::PLUGIN_GRANT_LIVE_VOICE.to_string(),
                            "window_region" => ng::stage2::PLUGIN_GRANT_WINDOW_REGION.to_string(),
                            "audio_ai" => ng::stage2::PLUGIN_GRANT_AUDIO_AI.to_string(),
                            other => other.to_owned(),
                        };
                        ui.row().bg(theme.palette.selected).rounded(theme.radii.group).px(theme.spacing.small).children(|ui| {
                            segal_cpui::view!(ui, theme, {
                                <text class="text-description">{label}</text>
                            });
                        });
                    }
                });
            }

            for tag in &offer.restrictions {
                status_readout(
                    ui,
                    theme,
                    ReadoutTone::Warning,
                    &tr!(ng::stage2::PLUGIN_CONSENT_RESTRICTION_WARNING, tag = tag.as_str()).to_string(),
                );
            }

            ui.column()
                .w_fill()
                .bg(theme.palette.surface)
                .rounded(theme.radii.control)
                .border(1.0, theme.palette.border)
                .p(theme.spacing.small)
                .gap(theme.spacing.xsmall)
                .children(|ui| {
                    ui.text(ng::stage2::PLUGIN_DECLARED_NODES)
                        .w_fill()
                        .text_size(theme.typography.description)
                        .font_weight(FontWeight::SEMIBOLD);
                    let transform_label = ng::stage2::PLUGIN_KIND_TEXT_FINAL.to_string();
                    let sink_label = ng::stage2::PLUGIN_KIND_TEXT_SINK.to_string();
                    for (idx, node) in offer.nodes.iter().enumerate() {
                        ui.key(("plugin-download-consent-node", idx), |ui| {
                            let kind_label = if node.kind == "text.sink" {
                                &sink_label
                            } else {
                                &transform_label
                            };
                            ui.text(&format!("{} · {kind_label}", node.name))
                                .w_fill()
                                .text_size(theme.typography.description)
                                .text_color(theme.palette.secondary_text);
                        });
                    }
                });

            if !offer.files.is_empty() {
                ui.column()
                    .w_fill()
                    .bg(theme.palette.surface)
                    .rounded(theme.radii.control)
                    .border(1.0, theme.palette.border)
                    .p(theme.spacing.small)
                    .gap(theme.spacing.xsmall)
                    .children(|ui| {
                        ui.text(ng::stage2::PLUGIN_BUNDLED_FILES)
                            .w_fill()
                            .text_size(theme.typography.description)
                            .font_weight(FontWeight::SEMIBOLD);
                        for (idx, file) in offer.files.iter().enumerate() {
                            ui.key(("plugin-download-consent-file", idx), |ui| {
                                let short = &file.sha256[..file.sha256.len().min(12)];
                                ui.text(&format!("{} · {short}…", file.path))
                                    .w_fill()
                                    .mono()
                                    .text_size(theme.typography.description)
                                    .text_color(theme.palette.secondary_text);
                            });
                        }
                    });
            }

            let mut items = vec![
                ng::stage2::PLUGIN_DATA.to_string(),
                ng::stage2::PLUGIN_RIGHTS.to_string(),
                ng::stage2::PLUGIN_BOTH_SIDES.to_string(),
                ng::stage2::PLUGIN_ONCE.to_string(),
                ng::stage2::PLUGIN_CONSENT_CHECK_DOWNLOAD.to_string(),
            ];
            if offer.source_kind == astarot_core::plugin::OfferSourceKind::ExternalCatalog {
                items.push(ng::stage2::PLUGIN_CONSENT_CHECK_EXTERNAL.to_string());
            }
            for tag in &offer.restrictions {
                items.push(tr!(ng::stage2::PLUGIN_CONSENT_CHECK_RESTRICTION, tag = tag.as_str()).to_string());
            }

            checks.resize(items.len(), false);
            ui.column()
                .w_fill()
                .bg(theme.palette.surface)
                .rounded(theme.radii.control)
                .border(1.0, theme.palette.border)
                .p(theme.spacing.small)
                .gap(theme.spacing.small)
                .children(|ui| {
                    for (label, hash) in [(ng::stage2::PLUGIN_ARCHIVE_SHA_LABEL.to_string(), &offer.archive_sha256), ("SHA-256".to_owned(), &offer.program_sha256)] {
                        segal_cpui::view!(ui, theme, {
                            <text class="text-description">{label}</text>
                            <text class="font-mono select-text w-full text-description">{hash}</text>
                        });
                    }
                    let groups: [(&str, std::ops::Range<usize>); 3] = [
                        (&ng::stage2::PLUGIN_CONSENT_GROUP_DATA.to_string(), 0..2),
                        (&ng::stage2::PLUGIN_CONSENT_GROUP_SCOPE.to_string(), 2..5),
                        (&ng::stage2::PLUGIN_CONSENT_GROUP_EXTERNAL.to_string(), 5..items.len()),
                    ];
                    for (heading, range) in groups {
                        if range.is_empty() {
                            continue;
                        }
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description font-semibold text-secondary">{heading}</text>
                        });
                        for i in range {
                            ui.key(("ng-download-consent-check", i), |ui| {
                                let resp = crate::first_run::wrapped_checkbox(ui, theme, &mut checks[i], &items[i], false);
                                if let Some(stops) = stops.as_deref_mut() {
                                    stops.add(&resp);
                                }
                            });
                        }
                    }
                });

            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&ng::stage2::PLUGIN_TRUST.to_string()} />
            });
        });

    let all_checked = !checks.is_empty() && checks.iter().all(|c| *c);
    let buttons = if ui.window_size().0 < 360.0 { ui.column() } else { ui.row() };
    buttons.w_fill().gap(theme.spacing.small).children(|ui| {
        let cancel = ui
            .button(ng::stage2::PLUGIN_DENY.to_string())
            .small()
            .outline()
            .response();
        if let Some(stops) = stops.as_deref_mut() {
            stops.add(&cancel);
        }
        if cancel.clicked() {
            decision = Some(false);
        }
        let confirm = ui
            .button(ng::stage2::PLUGIN_CONSENT_DOWNLOAD_ALLOW.to_string())
            .small()
            .when(all_checked, |b| b.primary())
            .when(!all_checked, |b| b.outline())
            .disabled(!all_checked)
            .response();
        if all_checked && let Some(stops) = stops.as_deref_mut() {
            stops.add(&confirm);
        }
        if confirm.clicked() && all_checked {
            decision = Some(true);
        }
    });
    decision
}

/// Active first-time confirmation dialog state for a consent-requiring node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingConsent {
    pub plugin: Option<PluginConsent>,
    /// Inspector route to enable atomically with approval, if requested.
    pub route: Option<&'static str>,
    pub node_id: String,
    pub node_kind: String,
    pub node_name: String,
    pub plan_name: String,
    /// The user's answer to each line of the dialog, which fills in the ones it has not shown yet.
    pub checks: Vec<bool>,
}

impl PendingConsent {
    /// Apply approval to a candidate so a failed edit cannot grant permission.
    pub(crate) fn approve(&self, candidate: &mut Project) -> Result<bool, GraphEditError> {
        let node = candidate.graph.nodes.iter_mut().find(|n| n.id == self.node_id)
            .ok_or_else(|| GraphEditError::MissingNode(self.node_id.clone()))?;
        node.confirm_consent();
        match self.route {
            Some(route) => candidate.set_route_enabled(route, true),
            None => candidate.graph.set_node_enabled(&self.node_id, true),
        }
    }
}

/// Outcome of rendering the first-time confirmation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsentAction {
    Approved { node_id: String },
    Cancelled,
}

/// Renders the screen-rules confirmation modal ("見出し＋ノード名とワークフロー名＋チェック付き3行＋注記、「やめておく」と「分かった、オンにする」")
/// and adds its controls to `stops`.
pub fn show_consent_dialog(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    stops: &mut TabStops,
    pending: &mut PendingConsent,
) -> Option<ConsentAction> {
    let mut action = None;
    let is_plugin = pending.node_kind == "core.plugin";
    if is_plugin && pending.plugin.is_none() { return Some(ConsentAction::Cancelled); }
    let (title, cancel, confirm) = if is_plugin {
        (ng::stage2::PLUGIN_ALLOW_TITLE, ng::stage2::PLUGIN_DENY, ng::stage2::PLUGIN_ALLOW)
    } else {
        (ng::stage2::CONSENT_TITLE, ng::stage2::CONSENT_CANCEL, ng::stage2::CONSENT_CONFIRM)
    };

    ui.column()
        .fill()
        .bg(super::graph_ground(theme).alpha(0.68))
        .children(|ui| {
            ui.scroll()
                .fill()
                .items_center()
                .p(theme.spacing.large)
                .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(480.0)
                .bg(theme.palette.rail)
                .rounded(theme.radii.control + 4.0)
                .border(1.0, theme.palette.border)
                .p(theme.spacing.medium)
                .gap(theme.spacing.small)
                .children(|ui| {
                    ui.text(title).w_fill()
                        .text_size(theme.typography.subheading)
                        .font_weight(FontWeight::SEMIBOLD);
                    if !is_plugin {
                        ui.flow().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                            ui.row().rounded(theme.radii.group).bg(theme.palette.selected).px(theme.spacing.small).items_center().gap(4.).children(|ui| {
                                ui.icon(cpui::IconName::Code).size(theme.typography.body);
                                segal_cpui::view!(ui, theme, {
                                    <text>{&pending.node_name}</text>
                                });
                            });
                            ui.text(tr!(ng::stage2::CONSENT_WORKFLOW, name = pending.plan_name.as_str()))
                                .text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                        });
                    }

                    if let Some(plugin) = pending.plugin.as_ref().filter(|_| is_plugin) {
                        match show_plugin_consent_body(ui, theme, Some(stops), plugin, &mut pending.checks) {
                            Some(true) => {
                                action = Some(ConsentAction::Approved {
                                    node_id: pending.node_id.clone(),
                                });
                            }
                            Some(false) => {
                                action = Some(ConsentAction::Cancelled);
                            }
                            None => {}
                        }
                    } else {
                        let (items, note) = if pending.node_kind == "core.avatar_link" {
                            (
                                vec![
                                    ng::stage2::CONSENT_AVATAR_SEND.to_string(),
                                    ng::stage2::CONSENT_AVATAR_CONTROL.to_string(),
                                ],
                                ng::stage2::DESC_AVATAR_LINK.to_string(),
                            )
                        } else if pending.node_kind == "core.file_append" {
                            (
                                vec![
                                    ng::stage2::CONSENT_FILE_APPEND_C1.to_string(),
                                    ng::stage2::CONSENT_FILE_APPEND_C2.to_string(),
                                ],
                                ng::stage2::DESC_FILE_APPEND.to_string(),
                            )
                        } else if pending.node_kind == "core.osc_send" {
                            (
                                vec![
                                    ng::stage2::CONSENT_OSC_SEND_C1.to_string(),
                                    ng::stage2::CONSENT_OSC_SEND_C2.to_string(),
                                ],
                                ng::stage2::DESC_OSC_SEND.to_string(),
                            )
                        } else if pending.node_kind == "core.talk_ai" {
                            (
                                vec![
                                    ng::stage2::CONSENT_TALK_AI_C1.to_string(),
                                    ng::stage2::CONSENT_TALK_AI_C2.to_string(),
                                    ng::stage2::CONSENT_TALK_AI_C3.to_string(),
                                ],
                                ng::stage2::CONSENT_TALK_AI_NOTE.to_string(),
                            )
                        } else if pending.node_kind == "core.screen_region" {
                            (
                                vec![
                                    ng::stage2::CONSENT_SCREEN_REGION_C1.to_string(),
                                    ng::stage2::CONSENT_SCREEN_REGION_C2.to_string(),
                                    ng::stage2::CONSENT_SCREEN_REGION_C3.to_string(),
                                ],
                                ng::stage2::CONSENT_SCREEN_REGION_NOTE.to_string(),
                            )
                        } else {
                            (
                                vec![
                                    ng::stage2::CONSENT_CHATBOX_C1.to_string(),
                                    ng::stage2::CONSENT_CHATBOX_C2.to_string(),
                                    ng::stage2::CONSENT_CHATBOX_C3.to_string(),
                                ],
                                ng::stage2::CONSENT_CHATBOX_NOTE.to_string(),
                            )
                        };

                        pending.checks.resize(items.len(), false);
                        ui.column()
                            .w_fill()
                            .bg(theme.palette.surface)
                            .rounded(theme.radii.control)
                            .border(1.0, theme.palette.border)
                            .p(theme.spacing.small)
                            .gap(theme.spacing.small)
                            .children(|ui| {
                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full items-center">
                                        {
                                            segal_cpui::view!(ui, theme, {
                                                <text class="w-full">{ng::stage2::REVIEW_ALL.to_string()}</text>
                                            });
                                            let checked = pending.checks.iter().filter(|c| **c).count();
                                            let count = tr!(ng::stage2::CHECKS_DONE, checked = checked, total = items.len()).to_string();
                                            segal_cpui::components::state_chip(ui, theme, &count, ReadoutTone::Info);
                                        }
                                    </row>
                                });
                                for (i, label) in items.iter().enumerate() {
                                    ui.key(("ng-consent-check", i), |ui| {
                                        stops.add(&crate::first_run::wrapped_checkbox(ui, theme, &mut pending.checks[i], label, false));
                                    });
                                }
                            });

                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&note} />
                        });

                        let all_checked = pending.checks.iter().all(|c| *c);
                        crate::confirm::answers(ui, theme, |ui| {
                            let cancel = ui
                                .button(cancel.to_string())
                                .small()
                                .outline()
                                .response();
                            stops.add(&cancel);
                            if cancel.clicked() {
                                action = Some(ConsentAction::Cancelled);
                            }
                            let label = confirm.to_string();
                            let confirm = segal_cpui::widgets::named_primary(ui, &label, &label, !all_checked, true);
                            if all_checked {
                                stops.add(&confirm);
                            }
                            if confirm.clicked() && all_checked {
                                action = Some(ConsentAction::Approved {
                                    node_id: pending.node_id.clone(),
                                });
                            }
                        });
                        if !all_checked {
                            segal_cpui::view!(ui, theme, {
                                <row class="w-full justify-end">
                                    <text class="text-description text-secondary">{tr!(ng::stage2::CHECK_TO_ENABLE, total = items.len())}</text>
                                </row>
                            });
                        }
                    }
                });
            });
        });

    action
}

/// Outcome of the New Workflow from Template modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateDialogAction {
    Create { name: String, template: WorkflowTemplate },
    Close,
}

/// Modal dialog for creating a new workflow from one of the 5 bundled templates or an empty canvas.
#[derive(Debug)]
pub struct TemplateDialog {
    pub open: bool,
    pub name: String,
    pub selected: WorkflowTemplate,
    /// The last name the dialog filled in itself. While `name` is still this one, it follows the template.
    suggested: String,
    focus_name: bool,
}

impl Default for TemplateDialog {
    fn default() -> Self {
        Self {
            open: false,
            name: String::new(),
            selected: WorkflowTemplate::CaptionOnly,
            suggested: String::new(),
            focus_name: false,
        }
    }
}

// Reserve a full line box for each font, including Japanese ascenders and descenders.
fn template_layout(title: f32, flow: f32) -> (f32, f32) {
    let flow_y = 8.0 + (title * 1.5).ceil();
    (flow_y, (flow_y + (flow * 1.5).ceil() + 5.0).max(52.0))
}

/// Connector painted before a template preview chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChipLink {
    /// First chip in a row (no connector).
    Start,
    /// Directed edge (`→`) from the preceding chip.
    Serial,
    /// Parallel output branch (`+`) sharing the same upstream node.
    Parallel,
}

/// Visual pipeline stages (up to two rows) matching each template's real graph in `free_graph.rs`.
fn template_chains(tpl: WorkflowTemplate) -> &'static [&'static [(ChipLink, &'static str)]] {
    use ChipLink::{Parallel, Serial, Start};
    match tpl {
        WorkflowTemplate::CaptionOnly => &[&[
            (Start, "core.mic"),
            (Serial, "core.asr"),
            (Serial, "core.translate"),
            (Serial, "core.caption"),
        ]],
        WorkflowTemplate::CaptionAndSpeech => &[
            &[
                (Start, "core.mic"),
                (Serial, "core.asr"),
                (Serial, "core.translate"),
                (Serial, "core.caption"),
                (Parallel, "core.chatbox"),
            ],
            &[
                (Start, "core.translate"),
                (Serial, "core.tts"),
                (Serial, "core.output"),
            ],
        ],
        WorkflowTemplate::Listening => &[&[
            (Start, "core.speaker"),
            (Serial, "core.asr"),
            (Serial, "core.translate"),
            (Serial, "core.caption"),
        ]],
        WorkflowTemplate::Streaming => &[
            &[
                (Start, "core.mic"),
                (Serial, "core.asr"),
                (Serial, "core.translate"),
                (Serial, "core.caption"),
                (Parallel, "core.file.srt"),
            ],
            &[
                (Start, "core.chat"),
                (Serial, "core.tts"),
                (Serial, "core.speaker_output"),
            ],
        ],
        WorkflowTemplate::TalkAi => &[&[
            (Start, "core.mic"),
            (Serial, "core.talk_ai"),
            (Serial, "core.speaker_output"),
            (Parallel, "core.caption"),
        ]],
        WorkflowTemplate::Empty => &[],
    }
}

/// Whether the template includes nodes that require explicit user consent before running.
fn template_needs_consent(tpl: WorkflowTemplate) -> bool {
    tpl.build_graph("1").nodes.iter().any(|node| {
        astarot_core::controller::messages::plan::free_graph::requires_consent_kind(&node.kind)
    })
}

impl TemplateDialog {
    pub fn open_dialog(&mut self) {
        self.open = true;
        self.selected = WorkflowTemplate::CaptionOnly;
        self.name.clear();
        self.suggested.clear();
        self.focus_name = true;
    }

    /// Names the workflow after the template, unless the user has written a name.
    fn suggest(&mut self, taken: impl Fn(&str) -> bool) {
        if self.name == self.suggested {
            self.suggested = workflow_name::first_free(&template_name(self.selected), taken);
            self.name.clone_from(&self.suggested);
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Draws the dialog and adds its controls to `stops`.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut TabStops, taken: impl Fn(&str) -> bool) -> Option<TemplateDialogAction> {
        if !self.open {
            return None;
        }
        self.suggest(&taken);
        let mut action = None;

        ui.column()
            .absolute()
            .left(0.0)
            .top(0.0)
            .fill()
            .bg(super::graph_ground(theme).alpha(0.66))
            .items_center()
            .p(theme.spacing.large)
            .children(|ui| {
                ui.column()
                    .w_fill()
                    .max_w(560.0 * (theme.ui_scaling_percent as f32 / 100.0).max(1.0))
                    .h_fill().max_h(540.0 * (theme.ui_scaling_percent as f32 / 100.0).max(1.0))
                    .bg(theme.palette.surface_elevated)
                    .rounded(theme.radii.control + 4.0)
                    .p(theme.spacing.medium)
                    .gap(theme.spacing.small)
                    .children(segal_cpui::on_raised(theme, |ui| {
                        let close = segal_cpui::compact_controls::list_header(ui, theme, &ng::stage2::TEMPLATE_DIALOG_TITLE.to_string(),
                            &tr!(ng::LIST_COUNT, count = WorkflowTemplate::ALL.len()).to_string(), &ng::INSPECTOR_CLOSE.to_string());
                        stops.add(&close);
                        if close.clicked() {
                            action = Some(TemplateDialogAction::Close);
                        }
                        ui.text(tr!(ng::stage2::TEMPLATE_NAME_LABEL))
                            .text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                        let field = segal_cpui::compact_controls::list_input(ui, &mut self.name,
                            &ng::stage2::TEMPLATE_NAME_LABEL.to_string(), &ng::stage2::TEMPLATE_NAME_PLACEHOLDER.to_string());
                        stops.add(&field);
                        if std::mem::take(&mut self.focus_name) {
                            ui.focus(&field);
                        }
                        if field.focused() && ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
                            action = Some(TemplateDialogAction::Close);
                        }

                        segal_cpui::view!(ui, theme, {
                            <scroll class="size-full">
                                <col class="w-full gap-xs">
                                    {
                                        for (tpl_idx, tpl) in WorkflowTemplate::ALL.into_iter().enumerate() {
                                            let is_sel = self.selected == tpl;
                                            let title = template_name(tpl);
                                            let flow = template_flow(tpl);
                                            let palette = theme.palette;
                                            let radius = theme.radii.control;
                                            const TPL_ROW_KEYS: [Key; 2] = [Key::Enter, Key::Space];
                                            let title_sz = theme.typography.body;
                                            let flow_sz = theme.typography.description;
                                            let chains = template_chains(tpl);
                                            let needs_consent = template_needs_consent(tpl);
                                            let consent_badge = ng::stage2::TEMPLATE_CONSENT_BADGE.to_string();
                                            let chip_rows: Vec<Vec<(ChipLink, String, Color)>> = chains
                                                .iter()
                                                .map(|chain| {
                                                    chain
                                                        .iter()
                                                        .map(|&(link, kind)| {
                                                            let label = short_card_name(kind).unwrap_or_else(|| display_kind_name(kind));
                                                            let color = kind_visual(kind, theme).1;
                                                            (link, label, color)
                                                        })
                                                        .collect()
                                                })
                                                .collect();
                                            let (flow_y, base_height) = template_layout(title_sz, flow_sz);
                                            let chip_h = (flow_sz + 8.0).round();
                                            let chip_row_step = chip_h + 4.0;
                                            let row_height = if chip_rows.is_empty() {
                                                base_height
                                            } else {
                                                (flow_y + chip_rows.len() as f32 * chip_row_step + 6.0).max(base_height)
                                            };
                                            let aria_desc = if needs_consent {
                                                format!("{flow} ({consent_badge})")
                                            } else {
                                                flow.clone()
                                            };
                                            let hint = format!("{title}\n{aria_desc}");
                                            let resp = ui.key(("ng-tpl-row", tpl_idx), |ui| {
                                                ui.canvas(Sizing::FILL, row_height)
                                                    .keys(&TPL_ROW_KEYS)
                                                    .aria_role(Role::Button)
                                                    .aria_label(&title)
                                                    .aria_description(&aria_desc)
                                                    .rounded(radius)
                                                    .paint(move |p| {
                                                        let (w, h) = p.size();
                                                        let hovered = p.response().hovered();
                                                        let focused = p.response().focused();
                                                        if focused {
                                                            p.rounded(cpui::Rect::new(0., 0., w, h), radius, palette.focus);
                                                        }
                                                        let bg = if p.response().pressed() { palette.primary_active }
                                                            else if hovered { palette.secondary_hover }
                                                            else if is_sel { palette.selected } else { palette.surface_elevated };
                                                        let border = if is_sel { palette.primary.alpha(0.75) } else { palette.border.alpha(0.45) };
                                                        p.rounded(cpui::Rect::new(1., 1., w - 2., h - 2.), radius - 1., border);
                                                        p.rounded(cpui::Rect::new(2., 2., w - 4., h - 4.), radius - 2., bg);
                                                        let tf = Font::ui(title_sz).weight(FontWeight::SEMIBOLD);
                                                        let ff = Font::ui(flow_sz);
                                                        let badge_reserve = if needs_consent {
                                                            let bw = p.measure(ff, &consent_badge).ceil() + 14.0;
                                                            let bh = (flow_sz + 6.0).round();
                                                            let bx = (w - 12.0 - bw).max(12.0);
                                                            let by = 7.0;
                                                            p.rounded(cpui::Rect::new(bx, by, bw, bh), bh * 0.5, palette.state_warning.alpha(0.18));
                                                            p.text(ff, (bx + 7.0, by + 2.5), &consent_badge, palette.state_warning);
                                                            bw + 8.0
                                                        } else {
                                                            0.0
                                                        };
                                                        let t_fit = segal_cpui::node_card::fit_identifier(p, tf, &title, (w - 24.0 - badge_reserve).max(40.0));
                                                        p.text(tf, (12.0, 8.0), &t_fit, palette.text);
                                                        if chip_rows.is_empty() {
                                                            let f_fit = fit_text_width(p, ff, &flow, (w - 24.0).max(40.0));
                                                            p.text(ff, (12.0, flow_y), &f_fit, palette.secondary_text);
                                                        } else {
                                                            for (row_i, row) in chip_rows.iter().enumerate() {
                                                                let mut x = 12.0_f32;
                                                                let y = flow_y + row_i as f32 * chip_row_step;
                                                                for (link, label, color) in row {
                                                                    let conn = match link {
                                                                        ChipLink::Start => None,
                                                                        ChipLink::Serial => Some("→"),
                                                                        ChipLink::Parallel => Some("+"),
                                                                    };
                                                                    if let Some(glyph) = conn {
                                                                        let conn_w = p.measure(ff, glyph).ceil() + 6.0;
                                                                        if x + conn_w > w - 16.0 {
                                                                            break;
                                                                        }
                                                                        p.text(ff, (x + 2.0, y + 3.0), glyph, palette.secondary_text.alpha(0.75));
                                                                        x += conn_w;
                                                                    }
                                                                    let tw = p.measure(ff, label).ceil();
                                                                    let cw = (tw + 18.0).min((w - 12.0 - x).max(0.0));
                                                                    if cw < 24.0 {
                                                                        break;
                                                                    }
                                                                    p.rounded(cpui::Rect::new(x, y, cw, chip_h), 4.0, color.alpha(0.16));
                                                                    p.rounded(cpui::Rect::new(x + 5.0, y + (chip_h - 6.0) * 0.5, 6.0, 6.0), 3.0, *color);
                                                                    let fit = fit_text_width(p, ff, label, (cw - 16.0).max(8.0));
                                                                    p.text(ff, (x + 14.0, y + 3.0), &fit, palette.text);
                                                                    x += cw + 3.0;
                                                                }
                                                            }
                                                        }
                                                    })
                                            });
                                            stops.add(&resp);
                                            ui.tooltip(&resp, &hint);
                                            let activated = resp.clicked()
                                                || (resp.focused()
                                                    && ui.input().preedit.is_empty()
                                                    && (ui.take_key(Key::Enter) || ui.take_key(Key::Space)));
                                            if activated {
                                                self.selected = tpl;
                                                if self.name.trim().is_empty() {
                                                    self.name.clone_from(&self.suggested);
                                                }
                                            }
                                        }
                                    }
                                </col>
                            </scroll>
                        });

                        let trimmed_name = self.name.trim();
                        let name_error = workflow_name::refusal(trimmed_name, taken(trimmed_name));
                        if let Some(err) = name_error {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={&err.to_string()} />
                            });
                        }
                        let can_create = name_error.is_none() && ui.input().preedit.is_empty();
                        // Keep a second press away from the setup and workflow switches underneath.
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full justify-center gap-sm">
                                {
                                    let create = ui
                                        .button(tr!(ng::stage2::TEMPLATE_CREATE_BUTTON))
                                        .small()
                                        .when(can_create, |b| b.primary())
                                        .when(!can_create, |b| b.ghost())
                                        .disabled(!can_create)
                                        .response();
                                    if can_create {
                                        stops.add(&create);
                                    }
                                    if (create.clicked() || (field.submitted() && can_create)) && can_create {
                                        action = Some(TemplateDialogAction::Create {
                                            name: trimmed_name.to_owned(),
                                            template: self.selected,
                                        });
                                    }
                                }
                            </row>
                        });
                    }));
            });

        action
    }
}

pub fn template_name(tpl: WorkflowTemplate) -> String {
    match tpl {
        WorkflowTemplate::CaptionOnly => ng::stage2::TEMPLATE_CAPTION_ONLY_NAME.to_string(),
        WorkflowTemplate::CaptionAndSpeech => ng::stage2::TEMPLATE_CAPTION_TTS_NAME.to_string(),
        WorkflowTemplate::Listening => ng::stage2::TEMPLATE_LISTENING_NAME.to_string(),
        WorkflowTemplate::Streaming => ng::stage2::TEMPLATE_STREAMING_NAME.to_string(),
        WorkflowTemplate::TalkAi => ng::stage2::TEMPLATE_TALK_AI_NAME.to_string(),
        WorkflowTemplate::Empty => ng::stage2::TEMPLATE_EMPTY_NAME.to_string(),
    }
}

pub fn template_flow(tpl: WorkflowTemplate) -> String {
    match tpl {
        WorkflowTemplate::CaptionOnly => ng::stage2::TEMPLATE_CAPTION_ONLY_FLOW.to_string(),
        WorkflowTemplate::CaptionAndSpeech => ng::stage2::TEMPLATE_CAPTION_TTS_FLOW.to_string(),
        WorkflowTemplate::Listening => ng::stage2::TEMPLATE_LISTENING_FLOW.to_string(),
        WorkflowTemplate::Streaming => ng::stage2::TEMPLATE_STREAMING_FLOW.to_string(),
        WorkflowTemplate::TalkAi => ng::stage2::TEMPLATE_TALK_AI_FLOW.to_string(),
        WorkflowTemplate::Empty => ng::stage2::TEMPLATE_EMPTY_FLOW.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Config, EngineVoices, Environment, Platform as CorePlatform, SettingValue as _};
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn enlarged_template_keeps_both_lines_inside_the_row() {
        let (second, height) = template_layout(28., 24.);
        assert!(second >= 8. + 42.);
        assert!(height >= second + 36.);
        assert_eq!(template_layout(14., 12.), (29., 52.));
    }

    #[test]
    fn template_dialog_renders_visual_flow_chips() {
        use cpui::{App, Context, Offscreen};
        let _lang = astarot_i18n::testing::use_language("ja");
        let theme = SegalTheme::default();
        let mut dialog = TemplateDialog::default();
        dialog.open_dialog();
        struct Host(TemplateDialog, SegalTheme, TabStops);
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.2.begin();
                ui.column().fill().bg(self.1.palette.canvas).children(|ui| {
                    let _ = self.0.show(ui, &self.1, &mut self.2, |_| false);
                });
            }
        }
        let mut host = Host(dialog, theme, TabStops::new());
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut target = Offscreen::new(660., 680., 1.).unwrap();
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let tree = ctx.accessibility();
        let badge = ng::stage2::TEMPLATE_CONSENT_BADGE.to_string();
        assert!(!template_needs_consent(WorkflowTemplate::CaptionOnly));
        assert!(template_needs_consent(WorkflowTemplate::CaptionAndSpeech));
        assert!(!template_needs_consent(WorkflowTemplate::Listening));
        assert!(!template_needs_consent(WorkflowTemplate::Streaming));
        assert!(template_needs_consent(WorkflowTemplate::TalkAi));
        assert!(!template_needs_consent(WorkflowTemplate::Empty));
        let find_desc = |tpl: WorkflowTemplate| -> String {
            let name = template_name(tpl);
            tree.nodes
                .iter()
                .find(|(_, n)| n.label() == Some(&name))
                .and_then(|(_, n)| n.description())
                .unwrap_or_default()
                .to_string()
        };
        assert!(find_desc(WorkflowTemplate::CaptionAndSpeech).contains(&badge));
        assert!(find_desc(WorkflowTemplate::TalkAi).contains(&badge));
        assert!(!find_desc(WorkflowTemplate::Streaming).contains(&badge));
        // Parallel output branches use Parallel, never Serial.
        assert!(template_chains(WorkflowTemplate::CaptionAndSpeech)[0].contains(&(ChipLink::Parallel, "core.chatbox")));
        assert!(template_chains(WorkflowTemplate::Streaming)[0].contains(&(ChipLink::Parallel, "core.file.srt")));
        assert!(template_chains(WorkflowTemplate::TalkAi)[0].contains(&(ChipLink::Parallel, "core.caption")));
    }

    #[test]
    fn an_icon_and_its_color_follow_what_a_node_does_and_not_what_runs_it() {
        use astarot_core::controller::messages::plan::free_graph::KNOWN_NODE_KINDS;
        // The kinds that do the same, in one word each.
        let role = |kind: &'static str| match kind {
            _ if runtimes::is_recognition(kind) => RECOGNITION,
            _ if runtimes::is_speech(kind) => SPEECH,
            _ if kind.starts_with("core.file.") => "core.file",
            kind => kind,
        };
        let theme = SegalTheme::lilac();
        let mut icons = BTreeMap::new();
        for &kind in KNOWN_NODE_KINDS.iter().chain(runtimes::RECOGNITION_KINDS).chain(runtimes::SPEECH_KINDS) {
            let visual = kind_visual(kind, &theme);
            assert_eq!(visual.0 == CardIconGlyph::Plugin, kind == "core.plugin", "{kind}");
            assert_eq!(*icons.entry(role(kind)).or_insert(visual), visual, "{kind} has another icon than its role");
        }
        let glyphs: std::collections::BTreeSet<_> = icons.values().map(|(glyph, _)| format!("{glyph:?}")).collect();
        assert_eq!(glyphs.len(), icons.len(), "two roles share an icon: {icons:?}");
        // What the bars of the resources page tell apart.
        assert_ne!(icons[SPEECH].1, icons["core.rvc"].1);
        assert_ne!(icons[SPEECH].1, icons[RECOGNITION].1);
    }

    #[test]
    fn a_port_has_the_name_of_its_type_and_adds_what_it_takes_only_beside_another_of_that_type() {
        use astarot_core::controller::messages::plan::free_graph::{KNOWN_NODE_KINDS, ports_for_kind};
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            let mut drawn = Vec::new();
            for kind in KNOWN_NODE_KINDS {
                let (ins, outs) = ports_for_kind(kind);
                for (dir, ports, others) in [(PortDirection::In, ins, outs), (PortDirection::Out, outs, ins)] {
                    let mut names = std::collections::BTreeSet::new();
                    for (row, port) in ports.iter().enumerate() {
                        let name = port_display_label(kind, dir, port.id, port.kind);
                        let of_type = super::super::search::port_label(port.kind).to_string();
                        let alone = ports.iter().filter(|other| other.kind == port.kind).count() == 1;
                        assert!(name.starts_with(&of_type) && (name == of_type) == alone, "{language} {kind}: {name}");
                        drawn.push((name.clone(), segal_cpui::node_card::port_label_room(segal_cpui::node_card::CARD_WIDTH, row < others.len())));
                        assert!(names.insert(name), "{language} {kind}: two ports of one name");
                    }
                }
            }
            Names(drawn).fit();
        }
    }

    /// The names of ports, each with the room it has.
    struct Names(Vec<(String, f32)>);

    impl Names {
        /// Also at the largest size they are drawn in, in a small view of the graph.
        fn fit(mut self) {
            let mut context = cpui::Context::new(SegalTheme::lilac().to_cpui_theme());
            let mut screen = cpui::Offscreen::new(400., 300., 1.).unwrap();
            let _ = context.frame(&mut screen, &mut self);
        }
    }

    impl cpui::App for Names {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            for (name, room) in &self.0 {
                let width = ui.font_system().measure(cpui::Font::ui(18.2), name);
                assert!(width <= *room, "{name}: {width} in {room}");
            }
        }
    }

    fn sample_project_with_config() -> Project {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, MemoryStore::new());
        Project::from_config(&config)
    }

    fn voice(engine: &str) -> EngineVoices {
        EngineVoices::from_stored(&json!({ engine: { "id": "1", "speaker": "ずんだもん", "style": "ノーマル" } }))
    }

    #[test]
    fn each_kind_says_what_it_still_has_to_be_given() {
        use ng::stage2::{SUMMARY_DEVICE_UNSET as DEVICE, SUMMARY_KEY_UNSET as KEY, SUMMARY_MODEL_UNSET as MODEL, SUMMARY_VOICE_UNSET as VOICE, SUMMARY_WINDOWS_ONLY as WINDOWS};
        let cfg = |change: fn(&mut NodeConfigSummary)| {
            let mut cfg = NodeConfigSummary { populated: true, ..Default::default() };
            change(&mut cfg);
            cfg
        };
        for (kind, words, given) in [
            ("core.mic", DEVICE, cfg(|cfg| cfg.mic_device = "Mic".into())),
            ("core.mic", DEVICE, cfg(|cfg| cfg.auto_mic_select = true)),
            ("core.speaker", DEVICE, cfg(|cfg| cfg.speaker_device = "Speaker".into())),
            ("core.speaker", DEVICE, cfg(|cfg| cfg.auto_speaker_select = true)),
            ("core.asr.speechcpp", MODEL, cfg(|cfg| cfg.asr_model = "a.gguf".into())),
            ("core.asr.speechcpp", MODEL, cfg(|cfg| cfg.asr_external = Some(String::new()))),
            ("core.tts.speechcpp", MODEL, cfg(|cfg| cfg.tts_model = "a.gguf".into())),
            ("core.tts.speechcpp", MODEL, cfg(|cfg| cfg.tts_external = true)),
            ("core.tts.voicevox_core", VOICE, cfg(|cfg| cfg.voices = voice("voicevox_core"))),
            ("core.tts.voicevox_app", VOICE, cfg(|cfg| cfg.voices = voice("voicevox"))),
            ("core.tts.aivis", VOICE, cfg(|cfg| cfg.voices = voice("aivis"))),
        ] {
            assert_eq!(missing_setup(kind, &cfg(|_| ())), Some(words), "{kind}");
            assert_eq!(missing_setup(kind, &given), None, "{kind}");
            assert_eq!(missing_setup(kind, &NodeConfigSummary::default()), None, "{kind}: nothing is read yet");
        }
        // Each engine has a voice of its own.
        assert_eq!(missing_setup("core.tts.voicevox_app", &cfg(|cfg| cfg.voices = voice("voicevox_core"))), Some(VOICE));
        // A service needs its key, and Windows.
        let mut services = cfg(|cfg| cfg.recognition_services = [("Groq_Whisper".to_owned(), String::new())].into());
        for (runs, groq, deepgram) in [(false, Some(WINDOWS), Some(WINDOWS)), (true, None, Some(KEY))] {
            services.services_run = runs;
            assert_eq!([missing_setup("core.asr.groq", &services), missing_setup("core.asr.deepgram", &services)], [groq, deepgram]);
        }
        assert_eq!(missing_setup("core.mic", &cfg(|cfg| cfg.mic_device = "NoDevice".into())), Some(DEVICE));
        assert_eq!(missing_setup("core.chatbox", &cfg(|_| ())), None);
    }

    #[test]
    fn each_kind_shows_what_is_chosen_for_it_with_its_name() {
        use ng::settings::value;
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut project = sample_project_with_config();
        *project.config_summary = NodeConfigSummary {
            populated: true,
            quick_chat_hotkey: Some("Ctrl+Q".into()),
            asr_model: "models/hear.gguf".into(),
            asr_device: "cpu".into(),
            vocabulary_builtin_count: 12,
            vocabulary_user_count: 3,
            rvc_device: "cuda".into(),
            talk_ai_provider: "gemini".into(),
            talk_ai_avatar_model: "avatars/friend.vrm".into(),
            voices: voice("voicevox_core"),
            recognition_services: [("Groq_Whisper".to_owned(), "whisper-large-v3".to_owned())].into(),
            voicevox_device: "GPU".into(),
            tts_model: "models/read.gguf".into(),
            tts_device: "auto".into(),
            caption_vr: true,
            caption_multiline: true,
            speaker_output_device: "Headphones".into(),
            srt_log_dir: Some("/home/me/captions".into()),
            ..Default::default()
        };
        let shown = |kind: &str, project: &Project| -> Vec<String> {
            let settings = [("command".to_owned(), "run.sh".into())].into_iter().collect();
            let node = GraphNode { id: "a".into(), kind: kind.into(), version: 1, xy: [0, 0], settings };
            node_values(&node, project, &project.config_summary).into_iter().map(|(name, value)| format!("{name}: {value}")).collect()
        };
        let named = |name: astarot_i18n::Key, value: &str| format!("{name}: {value}");
        let voicevox = [named(value::SPEAKER, "ずんだもん"), named(value::PROCESSOR, "GPU")];
        let speechcpp = [named(value::MODEL, "read"), named(value::PROCESSOR, "GPU/Auto")];
        let folder = [named(value::FOLDER, "captions")];
        let words = |key: astarot_i18n::Key| key.to_string();
        for (kind, want) in [
            ("core.mic", &[][..]),
            ("core.chat", &[named(value::HOTKEY, "Ctrl+Q")]),
            ("core.asr.speechcpp", &[named(value::MODEL, "hear"), named(value::PROCESSOR, "CPU")]),
            ("core.asr.groq", &[named(value::MODEL, "whisper-large-v3")]),
            ("core.asr.deepgram", &[]),
            ("core.translate", &[named(value::TRANSLATOR, &engine_label(project.engine_of("1")))]),
            ("core.glossary", &[named(value::TERMS, &tr!(ng::stage2::SUMMARY_GLOSSARY_COUNTS, builtin = 12, user = 3).to_string())]),
            ("core.rvc", &[named(value::PROCESSOR, "GPU")]),
            ("core.talk_ai", &[named(value::PARTNER, &words(ng::stage2::SUMMARY_TALK_AI_GEMINI)), named(value::AVATAR, "friend.vrm")]),
            ("core.tts.speechcpp", &speechcpp),
            ("core.tts.voicevox_core", &voicevox),
            ("core.tts.voicevox_app", &[named(value::SPEAKER, &words(ng::stage2::SUMMARY_VOICE_UNSET))]),
            ("core.caption", &[named(value::SHOWN_ON, &words(ng::stage2::SUMMARY_CAPTION_VR_ONLY)), named(value::LINES, &words(ng::stage2::SUMMARY_CAPTION_MULTILINE))]),
            ("core.chatbox", &[named(value::SENT_BY, &words(ng::stage2::SUMMARY_CHATBOX_OSC))]),
            ("core.speaker_output", &[named(value::OUTPUT, "Headphones")]),
            ("core.file.srt", &folder),
            ("core.file.wav", &folder),
            ("core.plugin", &[named(value::COMMAND, "run.sh")]),
        ] {
            assert_eq!(shown(kind, &project), want, "{kind}");
        }
        // A server that the user runs has a model and a device of its own.
        (project.config_summary.asr_external, project.config_summary.tts_external) = (Some("own".into()), true);
        assert_eq!(shown("core.asr.speechcpp", &project), [named(value::MODEL, "own")]);
        assert_eq!(shown("core.tts.speechcpp", &project), [named(value::MODEL, &speech_servers::EXTERNAL.to_string())]);
        project.config_summary.talk_ai_provider = "vllm_omni".into();
        project.config_summary.talk_ai_avatar_model.clear();
        assert_eq!(shown("core.talk_ai", &project), [named(value::PARTNER, &words(ng::stage2::SUMMARY_TALK_AI_LOCAL))]);
        project.config_summary.srt_log_dir = Some(" ".into());
        assert_eq!(shown("core.file.txt", &project), [named(value::FOLDER, &words(ng::stage2::SUMMARY_DEFAULT_FOLDER))]);
    }

    #[test]
    fn every_kind_produces_non_empty_real_status_lines_and_stop_reason_prefixes() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let project = sample_project_with_config();
        for &kind in ADDABLE_NODE_KINDS {
            let node = GraphNode {
                id: format!("test.{kind}"),
                kind: kind.to_owned(),
                version: 1,
                xy: [0, 0],
                settings: BTreeMap::new(),
            };
            let summary = real_status_summary(&node, &project, &project.config_summary);
            assert!(!summary.is_empty(), "empty summary for {kind}");

            // Running shows summary only.
            assert_eq!(format_card_status_line(kind, NodeCardState::Running, &summary), summary);
            // Safe mode stop shows amber reason prefix.
            assert!(
                format_card_status_line(kind, NodeCardState::StoppedBySafeMode, &summary)
                    .starts_with("安全モードで制限中")
            );
            // Input disconnected shows amber reason prefix.
            assert!(
                format_card_status_line(kind, NodeCardState::InputDisconnected, &summary)
                    .starts_with("入力が未接続")
            );
            // Server kinds show 停止中 when self-off; non-server kinds show オフ.
            let self_off = format_card_status_line(kind, NodeCardState::SelfOff, &summary);
            if is_server_kind(kind) {
                assert!(self_off.starts_with("停止中"), "expected 停止中 for {kind}: {self_off}");
            } else {
                assert!(self_off.starts_with("オフ"), "expected オフ for {kind}: {self_off}");
            }
        }
    }

    #[test]
    fn focused_text_input_has_its_own_name_and_search_result() {
        for (lang, common, name, old_name) in [
            ("en", "VR Keyboard", "VR Keyboard (Generic)", "Keyboard input"),
            ("ja", "VRキーボード", "VRキーボード（汎用）", "キーボード入力"),
        ] {
            let _language = astarot_i18n::testing::use_language(lang);
            let mut dialog = AddNodeDialog::default();
            dialog.open(AddDialogMode::Palette);
            dialog.query = common.into();
            let keyboards = dialog.filtered_kinds();
            assert!(keyboards.contains(&"core.focused_text_input"));
            assert!(keyboards.contains(&"core.trimasel_input"));
            dialog.query = old_name.into();
            assert!(dialog.filtered_kinds().contains(&"core.focused_text_input"), "{old_name}");
            dialog.query = name.into();
            assert_eq!(dialog.filtered_kinds(), ["core.focused_text_input"]);
            assert_eq!(display_kind_name("core.focused_text_input"), name);
            assert_eq!(category_for_kind("core.focused_text_input"), NodeCategory::Input);
            assert!(kind_description("core.focused_text_input").contains("Linux"));
        }
    }

    #[test]
    fn trimasel_input_is_searchable_in_inputs_and_outputs_text_only() {
        for (lang, name, purpose) in [
            ("en", "VR Keyboard (TRIMASEL)", "Japanese input"),
            ("ja", "VRキーボード（TRIMASEL）", "日本語入力"),
        ] {
            let _language = astarot_i18n::testing::use_language(lang);
            let mut dialog = AddNodeDialog::default();
            dialog.open(AddDialogMode::Palette);
            for query in [name, "trimasel"] {
                dialog.query = query.into();
                assert_eq!(dialog.filtered_kinds(), ["core.trimasel_input"], "{query}");
            }
            assert_eq!(category_for_kind("core.trimasel_input"), NodeCategory::Input);
            assert_eq!(display_kind_name("core.trimasel_input"), name);
            let description = kind_description("core.trimasel_input");
            assert!(description.contains("TRIMASEL") && description.contains(purpose), "{description}");
            assert!(!dialog.filtered_kinds().contains(&"core.trimasel"));
        }
    }

    #[test]
    fn link_release_dialog_filters_to_matching_port_direction_and_type() {
        let mut dialog = AddNodeDialog::default();
        dialog.open(AddDialogMode::LinkRelease(LinkReleaseFilter {
            from_node: "in.mic".into(),
            from_port: "audio".into(),
            dragged_from: PortDirection::Out,
            port_kind: PortKind::Audio,
            drop_graph_xy: [400, 200],
        }));
        let kinds = dialog.filtered_kinds();
        // The services recognize on Windows alone.
        assert!(kinds.contains(&"core.asr.speechcpp"));
        assert!(!kinds.contains(&"core.asr.groq"));
        assert!(kinds.contains(&"core.rvc"));
        assert!(kinds.contains(&"core.talk_ai"));
        assert!(kinds.contains(&"core.output"));
        assert!(kinds.contains(&"core.speaker_output"));
        // Text-only nodes must NOT appear for Audio input Link Release.
        assert!(!kinds.contains(&"core.translate"));
        assert!(!kinds.contains(&"core.chatbox"));
        assert!(!kinds.contains(&"core.trimasel_input"));
        assert!(!kinds.contains(&"core.mic"));
    }

    #[test]
    fn a_node_is_named_and_described_for_what_runs_it() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let named = runtimes::RUNTIMES.map(|runtime| display_kind_name(runtime.kind));
        assert_eq!(named, [
            "ASR（speech.cpp）", "ASR（Groq Whisper）", "ASR（OpenAI Whisper）", "ASR（Deepgram）", "ASR（カスタムWhisperサーバー）",
            "TTS（speech.cpp）", "TTS（irodori-cpu）", "TTS（VOICEVOX）", "TTS（外部のVOICEVOX）", "TTS（COEIROINK）", "TTS（AivisSpeech）", "TTS（SHAREVOX）",
        ]);
        // The engines that the user starts are told apart by their names alone.
        for runtime in runtimes::RUNTIMES.iter().filter(|runtime| runtime.feature == runtimes::SPEECH) {
            assert_eq!(kind_description(runtime.kind).starts_with("自分で起動して"), !runtime.in_app(), "{}", runtime.kind);
        }
        // Audio that leaves this PC is said, with the name of who gets it.
        for (kind, service) in [("core.asr.groq", "Groq"), ("core.asr.openai", "OpenAI"), ("core.asr.deepgram", "Deepgram")] {
            assert!(kind_description(kind).contains(&format!("{service}へ送って")), "{kind}");
        }
        // The names of the features stay for the lines that speak of no node.
        assert_eq!(display_kind_name("core.tts"), ng::node_kind::TTS.to_string());
        assert_eq!(kind_description("core.ocr"), ng::stage2::DESC_OCR.to_string());
        assert_ne!(kind_description("core.ocr"), kind_description("core.plugin"));
    }

    #[test]
    fn add_node_dialog_lists_registered_v1_and_v2_plugin_nodes_with_adr028_names() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let dir = tempfile::tempdir().unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().into(),
            data_dir: dir.path().into(),
            app_dir: dir.path().into(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        let link = crate::core_link::CoreLink::start(options, crate::core_link::Hooks::default());
        let core = link.backend().core();

        // With no registered plugins, the generic core.plugin tile is present.
        let mut dialog = AddNodeDialog::default();
        dialog.open(AddDialogMode::Palette);
        assert!(dialog.filtered_entries().iter().any(|e| e.kind == "core.plugin" && e.plugin.is_none()));

        // Register v1 example + v2 multi-node plugin.
        let v1 = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "multi.exe" } else { "multi" };
        let manifest = json!({
            "id": "org.example.tools",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [
                {"id": "trim", "name": "空白整理", "description": "前後の空白を削る", "category": "transform", "kind": "text.final"},
                {"id": "tag", "name": "タグ付け", "description": "タグを添える", "category": "extension", "kind": "text.final"}
            ]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let v2 = core.install_plugin(&Candidate::read(src.path()).unwrap(), None).unwrap().entry;

        dialog.plugins = vec![v1.clone(), v2.clone()];
        let entries = dialog.filtered_entries();
        assert!(!entries.iter().any(|e| e.kind == "core.plugin" && e.plugin.is_none()));
        let plugin_entries: Vec<_> = entries.iter().filter(|e| e.plugin.is_some()).collect();
        assert_eq!(plugin_entries.len(), 3);
        assert_eq!(plugin_entries[0].title, "文の変換（接頭辞を付ける見本）");
        assert_eq!(plugin_entries[0].category, NodeCategory::Extension);
        assert_eq!(plugin_entries[1].title, "文の変換（空白整理）");
        assert_eq!(plugin_entries[1].description, "前後の空白を削る");
        assert_eq!(plugin_entries[1].category, NodeCategory::RecognizeTransform);
        assert_eq!(plugin_entries[2].title, "文の変換（タグ付け）");
        assert_eq!(plugin_entries[2].category, NodeCategory::Extension);

        // Search finds a specific v2 declared node by its name.
        dialog.query = "空白整理".into();
        let found = dialog.filtered_entries();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].plugin.as_ref().unwrap().declared_node.as_deref(), Some("trim"));

        // Searching the localized kind name ("プラグイン") still finds registered plugin tiles.
        dialog.query = "プラグイン".into();
        let by_kind = dialog.filtered_entries();
        assert_eq!(by_kind.iter().filter(|e| e.plugin.is_some()).count(), 3);

        // Audio Link Release excludes plugin nodes; Text Link Release includes all 3.
        dialog.open(AddDialogMode::LinkRelease(LinkReleaseFilter {
            from_node: "in.mic".into(),
            from_port: "audio".into(),
            dragged_from: PortDirection::Out,
            port_kind: PortKind::Audio,
            drop_graph_xy: [400, 200],
        }));
        assert!(dialog.filtered_entries().iter().all(|e| e.plugin.is_none()));
        dialog.open(AddDialogMode::LinkRelease(LinkReleaseFilter {
            from_node: "in.chat".into(),
            from_port: "text".into(),
            dragged_from: PortDirection::Out,
            port_kind: PortKind::Text,
            drop_graph_xy: [400, 200],
        }));
        assert_eq!(dialog.filtered_entries().iter().filter(|e| e.plugin.is_some()).count(), 3);

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn irodori_cpu_node_is_linux_only_and_shows_cpu_processor_and_model() {
        let mut dialog = AddNodeDialog::default();
        dialog.open(AddDialogMode::Palette);
        assert!(!dialog.filtered_kinds().contains(&"core.tts.irodori_cpu"), "hidden when irodori_cpu_runs is false (Windows)");
        dialog.irodori_cpu_runs = true;
        assert!(dialog.filtered_kinds().contains(&"core.tts.irodori_cpu"), "offered on Linux");

        let mut cfg = NodeConfigSummary { populated: true, irodori_cpu_runs: false, ..NodeConfigSummary::default() };
        assert_eq!(missing_setup("core.tts.irodori_cpu", &cfg), Some(ng::stage2::SUMMARY_LINUX_ONLY));
        cfg.irodori_cpu_runs = true;
        assert_eq!(missing_setup("core.tts.irodori_cpu", &cfg), Some(ng::stage2::SUMMARY_MODEL_UNSET));
        cfg.tts_model = "/models/Irodori-TTS-v5-Small-PDD-4step-Q8_0.gguf".into();
        assert_eq!(missing_setup("core.tts.irodori_cpu", &cfg), None);

        let (_dir, config) = crate::model_downloads::choices::tests::memory_config();
        let project = Project::from_config(&config);
        let node = GraphNode { id: "tts.cpu".into(), kind: "core.tts.irodori_cpu".into(), version: 2, xy: [0, 0], settings: Default::default() };
        let values = node_values(&node, &project, &cfg);
        assert_eq!(values, vec![
            (ng::settings::value::MODEL, "Irodori-TTS-v5-Small-PDD-4step-Q8_0".into()),
            (ng::settings::value::PROCESSOR, "CPU".into()),
        ]);
    }

    #[test]
    fn add_node_dialog_filters_v3_plugin_roles_for_text_and_event_link_release() {
        let _lang = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "0.11.0-test".into(),
            state_dir: dir.path().into(),
            data_dir: dir.path().into(),
            app_dir: dir.path().into(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        let link = crate::core_link::CoreLink::start(options, crate::core_link::Hooks::default());
        let core = link.backend().core();

        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "s4.exe" } else { "s4" };
        let manifest = json!({
            "id": "org.example.stage4roles",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 3,
            "kind": "text.input",
            "capabilities": ["resident", "input", "event"],
            "nodes": [
                {"id": "inp", "name": "Feed In", "category": "input", "kind": "text.input"},
                {"id": "snk", "name": "Log Out", "category": "sink", "kind": "text.sink"},
                {"id": "esrc", "name": "Emit Ev", "category": "extension", "kind": "event.source"},
                {"id": "esnk", "name": "Recv Ev", "category": "extension", "kind": "event.sink", "events": ["speech.start"]}
            ]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\nexit 0\n").unwrap();
        let candidate = Candidate::read(src.path()).unwrap();
        let caps = candidate.manifest.required_capabilities();
        let v3 = core.install_plugin_with_consent(&candidate, None, &caps).unwrap().entry;

        let mut dialog = AddNodeDialog {
            plugins: vec![v3],
            ..AddNodeDialog::default()
        };
        dialog.open(AddDialogMode::Palette);
        let all: Vec<_> = dialog.filtered_entries().into_iter().filter(|e| e.plugin.is_some()).collect();
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].category, NodeCategory::Input);
        assert_eq!(all[0].title, "Text input (Feed In)");
        assert_eq!(all[1].category, NodeCategory::Output);
        assert_eq!(all[1].title, "Output sink (Log Out)");
        assert_eq!(all[2].title, "Event source (Emit Ev)");
        assert_eq!(all[3].title, "Event receiver (Recv Ev)");
        // The palette filter and port glyphs must use the same declared role as Link Release.
        for (entry, role) in all.iter().zip(["input", "sink", "event_source", "event_sink"]) {
            assert_eq!(entry.ports(), ports_for_plugin_role(Some(role)));
        }

        // Dragging from a Text output should match text.sink (has Text in), NOT text.input.
        dialog.open(AddDialogMode::LinkRelease(LinkReleaseFilter {
            from_node: "in.chat".into(),
            from_port: "text".into(),
            dragged_from: PortDirection::Out,
            port_kind: PortKind::Text,
            drop_graph_xy: [200, 200],
        }));
        let ids: Vec<_> = dialog
            .filtered_entries()
            .into_iter()
            .filter_map(|e| e.plugin.and_then(|p| p.declared_node))
            .collect();
        assert_eq!(ids, vec!["snk".to_owned()]);

        // Dragging from a Text input should match text.input (has Text out), NOT text.sink.
        dialog.open(AddDialogMode::LinkRelease(LinkReleaseFilter {
            from_node: "out.caption".into(),
            from_port: "text".into(),
            dragged_from: PortDirection::In,
            port_kind: PortKind::Text,
            drop_graph_xy: [200, 200],
        }));
        let ids: Vec<_> = dialog
            .filtered_entries()
            .into_iter()
            .filter_map(|e| e.plugin.and_then(|p| p.declared_node))
            .collect();
        assert_eq!(ids, vec!["inp".to_owned()]);

        // Dragging from an Event output should match event.sink only.
        dialog.open(AddDialogMode::LinkRelease(LinkReleaseFilter {
            from_node: "p.src".into(),
            from_port: "event".into(),
            dragged_from: PortDirection::Out,
            port_kind: PortKind::Event,
            drop_graph_xy: [200, 200],
        }));
        let ids: Vec<_> = dialog
            .filtered_entries()
            .into_iter()
            .filter_map(|e| e.plugin.and_then(|p| p.declared_node))
            .collect();
        assert_eq!(ids, vec!["esnk".to_owned()]);

        // Dragging from an Event input should match event.source only.
        dialog.open(AddDialogMode::LinkRelease(LinkReleaseFilter {
            from_node: "p.snk".into(),
            from_port: "event".into(),
            dragged_from: PortDirection::In,
            port_kind: PortKind::Event,
            drop_graph_xy: [200, 200],
        }));
        let ids: Vec<_> = dialog
            .filtered_entries()
            .into_iter()
            .filter_map(|e| e.plugin.and_then(|p| p.declared_node))
            .collect();
        assert_eq!(ids, vec!["esrc".to_owned()]);

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn rate_limit_and_debounce_appear_in_catalog_with_summaries_and_settings() {
        let mut dialog = AddNodeDialog::default();
        dialog.open(AddDialogMode::Palette);
        let kinds = dialog.filtered_kinds();
        assert!(kinds.contains(&"core.rate_limit"));
        assert!(kinds.contains(&"core.debounce"));
        assert_eq!(category_for_kind("core.rate_limit"), NodeCategory::Utility);
        assert_eq!(category_for_kind("core.debounce"), NodeCategory::Utility);
        assert!(!display_kind_name("core.rate_limit").is_empty());
        assert!(!display_kind_name("core.debounce").is_empty());
        assert!(!kind_description("core.rate_limit").is_empty());
        assert!(!kind_description("core.debounce").is_empty());

        let (_dir, config) = crate::model_downloads::choices::tests::memory_config();
        let mut project = Project::from_config(&config);
        let rl_id = project.graph.add_node("core.rate_limit", [0, 0]).unwrap();
        let db_id = project.graph.add_node("core.debounce", [100, 0]).unwrap();
        let rl_node = project.graph.nodes.iter().find(|n| n.id == rl_id).unwrap();
        let db_node = project.graph.nodes.iter().find(|n| n.id == db_id).unwrap();
        let cfg = NodeConfigSummary::default();
        assert!(real_status_summary(rl_node, &project, &cfg).contains("1.5s"));
        assert!(real_status_summary(db_node, &project, &cfg).contains("2.0s"));
    }

    #[test]
    fn sixth_category_organizes_utilities_triggers_and_screen_region() {
        assert_eq!(NodeCategory::ALL.len(), 6);
        assert_eq!(
            NodeCategory::ALL,
            [
                NodeCategory::Input,
                NodeCategory::RecognizeTransform,
                NodeCategory::Speech,
                NodeCategory::Output,
                NodeCategory::Utility,
                NodeCategory::Extension,
            ]
        );
        // Input keeps phrase source, screen region capture, and TRIMASEL input alongside core inputs.
        for kind in [
            "core.mic",
            "core.speaker",
            "core.chat",
            "core.ocr",
            "core.phrase_source",
            "core.screen_region",
            "core.trimasel_input",
        ] {
            assert_eq!(category_for_kind(kind), NodeCategory::Input, "{kind}");
        }
        // Recognition & Transform keeps core AI transforms plus text shaping and audio DSP nodes (Option B).
        for kind in [
            "core.asr.speechcpp",
            "core.translate",
            "core.glossary",
            "core.rvc",
            "core.talk_ai",
            "core.text_replace",
            "core.text_template",
            "core.text_split",
            "core.audio_gain",
            "core.audio_delay",
            "core.audio_mixer",
        ] {
            assert_eq!(category_for_kind(kind), NodeCategory::RecognizeTransform, "{kind}");
        }
        // Triggers, flow control, and caption timing control live in the 6th category (Triggers & Control).
        for kind in [
            "core.trigger.hotkey",
            "core.trigger.interval",
            "core.trigger.audio_level",
            "core.rate_limit",
            "core.debounce",
            "core.sleep",
            "core.counter",
            "core.toggle_gate",
            "core.switch",
            "core.language_detect",
            "core.random_choice",
            "core.caption_delay",
        ] {
            assert_eq!(category_for_kind(kind), NodeCategory::Utility, "{kind}");
        }
        // Extension holds avatar link and plugin.
        for kind in ["core.avatar_link", "core.plugin"] {
            assert_eq!(category_for_kind(kind), NodeCategory::Extension, "{kind}");
        }
        // Searching by the 6th category label in both languages finds trigger & control nodes.
        for (lang, query) in [("ja", "トリガと制御"), ("en", "Triggers & Control")] {
            let _guard = astarot_i18n::testing::use_language(lang);
            let mut dialog = AddNodeDialog::default();
            dialog.open(AddDialogMode::Palette);
            dialog.query = query.to_owned();
            let kinds = dialog.filtered_kinds();
            assert!(kinds.contains(&"core.trigger.hotkey"), "{lang}: missing hotkey trigger");
            assert!(kinds.contains(&"core.rate_limit"), "{lang}: missing rate_limit");
            assert!(kinds.contains(&"core.caption_delay"), "{lang}: missing caption_delay");
            assert!(!kinds.contains(&"core.text_replace"), "{lang}: text_replace belongs in RecognizeTransform");
            assert!(!kinds.contains(&"core.audio_gain"), "{lang}: audio_gain belongs in RecognizeTransform");
            assert!(!kinds.contains(&"core.mic"), "{lang}: unexpected input node");
        }
    }
}
