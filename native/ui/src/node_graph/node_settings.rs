//! The main settings of a node: the rows of its opened card, and the same rows in its detail panel.
//!
//! - One list for both places ([`NodeSettings::of`]). Neither place keeps a value: a row shows what
//!   the node holds in the workflow ([`NodeValue`]), so a change made in one shows in the other.
//! - A node without a value of its own follows the common settings, and its row shows theirs. A
//!   translation follows the language preset of its workflow. The first change gives the node its own.
//! - Every change is an edit of the workflow like any other: it is undone, saved and applied with
//!   it. The separate language routing section edits common model settings across workflows.
//! - What is typed is kept only while its field has the keyboard ([`Draft`]). Enter, leaving the
//!   field or a step takes it once; Escape drops it.
//! - A node has a row only for what one press can change. The models have a list of their own in the
//!   panel ([`node_models`](super::node_models)), and a permission stays in the settings that show it.
//! - A voice of VOICEVOX and the other engines comes with a credit and terms, which have to stand
//!   under its choice. The panel has room for them, so it alone changes the voice
//!   ([`SettingId::on_card`]); the card says which one is chosen.

mod language_voices;

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::time::Duration;

use astarot_core::config::{Config, EngineVoice, EngineVoices, TABS, keys, schema};
use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::GraphNode;
use astarot_core::controller::messages::plan::node_values::{NodeValue, Saved, SpeakerApp, voices_of};
use astarot_i18n::keys::config_page::device as device_text;
use astarot_i18n::keys::config_page::translation::llm_translation_instructions as instructions_text;
use astarot_i18n::keys::cpui::settings::{translation as feedback, tts as tts_text};
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::voice_ui::voicevox as voicevox_text;
use astarot_i18n::keys::{voice as voice_text, voice_ui};
use astarot_i18n::tr;
use cpui::{Key, Response, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, scaled_switch, text_link, working_field};
use serde_json::Value;

use super::edit_session::UNSAVED_ID;
use super::card_frame::{CardField, CardSettingsLayout, card_setting_row, card_settings_foot, card_value_row};
use super::inspector::{InspectorAction, InspectorRowLayout};
use super::search::NodeMeta;
use crate::core_link::{CoreLink, RequestSlot};
use crate::engine_voices::{self, TermsButton, VoiceCheck};
use crate::device_page::{self, DeviceList, Source, device_choices, device_options};
use crate::language_settings::engine_label;
use crate::setting_rows::work_of;
use crate::settings_frame::PageId;
use crate::{rvc_page, tts_page};

/// How long a stepped or typed number rests before it is taken: holding a step is one change.
const NUMBER_RESTS: Duration = Duration::from_millis(500);
const PITCH: (f64, f64) = (-24.0, 24.0);

/// A main setting of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingId {
    MicAuto,
    MicDevice,
    SpeakerAuto,
    SpeakerDevice,
    /// Whether `core.speaker` captures an output device or a single application.
    SpeakerTargetMode,
    /// Running audio application selected for per-app `core.speaker` capture.
    SpeakerApp,
    /// Executable name typed for per-app `core.speaker` capture (also works before app launch).
    SpeakerAppExecutable,
    Translate,
    LanguagePreset,
    /// Per-node custom translation instructions (overrides `LLM_TRANSLATION_INSTRUCTIONS`).
    TranslationInstructions,
    RvcPitch,
    RvcBlend,
    RvcProtect,
    RvcFilterRadius,
    RvcRmsMixRate,
    Voice,
    /// A voice of the engine that a speech node runs with, for every engine but speech.cpp.
    EngineVoice,
    OutputDevice,
    RateLimitInterval,
    RateLimitOverflow,
    DebounceWindow,
    DebounceMode,
    TextFind,
    TextReplace,
    TextCaseSensitive,
    TextUseRegex,
    TextMaskWords,
    TextMaxChars,
    TextTemplate,
    SplitMaxChars,
    SplitInterval,
    PhraseText,
    SleepDelay,
    CounterEvery,
    GateOpen,
    SwitchMatchBy,
    SwitchPattern,
    RandomCandidates,
    TriggerHotkey,
    TriggerInterval,
    AudioThreshold,
    AudioCooldown,
    CaptionDelay,
    AudioGain,
    AudioDelay,
    RegionSource,
    RegionX,
    RegionY,
    RegionW,
    RegionH,
    AppendFile,
    AppendFormat,
    OscHost,
    OscPort,
    OscAddress,
    OscValueType,
}

impl SettingId {
    /// Whether the setting is of the node's route. The others are the node's own.
    pub fn is_of_route(self) -> bool {
        self == Self::Translate
    }

    /// Whether the card has its field too. The others are in the detail panel alone.
    fn on_card(self) -> bool {
        !matches!(
            self,
            Self::EngineVoice
                | Self::TranslationInstructions
                | Self::SpeakerTargetMode
                | Self::SpeakerApp
                | Self::SpeakerAppExecutable
                | Self::TextFind
                | Self::TextReplace
                | Self::TextMaskWords
                | Self::TextTemplate
                | Self::PhraseText
                | Self::SwitchPattern
                | Self::RandomCandidates
                | Self::TriggerHotkey
                | Self::RegionSource
                | Self::RegionX
                | Self::RegionY
                | Self::RegionW
                | Self::RegionH
                | Self::AppendFile
                | Self::OscHost
                | Self::OscAddress
        )
    }

    /// The space its field takes on a card.
    fn card_field(self) -> CardField {
        match self {
            Self::MicAuto
            | Self::SpeakerAuto
            | Self::Translate
            | Self::TextCaseSensitive
            | Self::TextUseRegex
            | Self::GateOpen => CardField::Switch,
            Self::RvcPitch
            | Self::RvcBlend
            | Self::RvcProtect
            | Self::RvcFilterRadius
            | Self::RvcRmsMixRate
            | Self::RateLimitInterval
            | Self::DebounceWindow
            | Self::TextMaxChars
            | Self::SplitMaxChars
            | Self::SplitInterval
            | Self::SleepDelay
            | Self::CounterEvery
            | Self::TriggerInterval
            | Self::AudioThreshold
            | Self::AudioCooldown
            | Self::CaptionDelay
            | Self::AudioGain
            | Self::AudioDelay
            | Self::RegionX
            | Self::RegionY
            | Self::RegionW
            | Self::RegionH
            | Self::OscPort => CardField::Number,
            Self::MicDevice
            | Self::SpeakerDevice
            | Self::SpeakerTargetMode
            | Self::SpeakerApp
            | Self::SpeakerAppExecutable
            | Self::LanguagePreset
            | Self::TranslationInstructions
            | Self::Voice
            | Self::EngineVoice
            | Self::OutputDevice
            | Self::RateLimitOverflow
            | Self::DebounceMode
            | Self::TextFind
            | Self::TextReplace
            | Self::TextMaskWords
            | Self::TextTemplate
            | Self::PhraseText
            | Self::SwitchMatchBy
            | Self::SwitchPattern
            | Self::RandomCandidates
            | Self::TriggerHotkey
            | Self::RegionSource
            | Self::AppendFile
            | Self::AppendFormat
            | Self::OscHost
            | Self::OscAddress
            | Self::OscValueType => CardField::Words,
        }
    }
}

/// How a setting is entered, with its value.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingInput {
    Switch(bool),
    Choice { value: String, options: Vec<(String, String)> },
    Number { value: f64, min: f64, max: f64, step: f64, decimals: usize },
    Text { value: String, placeholder: String },
}

/// A value given to a setting.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Switch(bool),
    Choice(String),
    Number(f64),
    Text(String),
}

/// One row: a setting, what it holds now, and what keeps it from being changed.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeSetting {
    pub id: SettingId,
    pub label: String,
    /// What the value means, where the name leaves it open.
    pub hint: Option<String>,
    pub input: SettingInput,
    pub disabled: bool,
    /// Why it cannot be changed now.
    pub reason: Option<String>,
    /// What is wrong with the value.
    pub problem: Option<String>,
    /// Whether the node holds the value itself, and not the common settings or the workflow.
    pub own: bool,
}

impl NodeSetting {
    /// Whether what it offers is being read.
    fn reads(&self) -> bool {
        self.reason.as_ref().is_some_and(|reason| *reason == feedback::LOADING.to_string())
    }
}

/// The capture of the common settings, and the devices to choose from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommonCapture {
    pub saved: Saved,
    pub listed: Vec<(String, String)>,
    pub loading: bool,
    pub failed: bool,
    asked: bool,
    pipewire: bool,
}

/// The common settings that a node without a value of its own follows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommonValues {
    pub mic: CommonCapture,
    pub speaker: CommonCapture,
    /// The speech settings (`VOICE_SETTINGS`).
    pub voice: Value,
    /// The voice last chosen for each engine.
    pub voices: EngineVoices,
    /// The output devices, once the core has listed them.
    pub outputs: Option<Vec<(String, String)>>,
    pub outputs_failed: bool,
    /// The direct voice's settings (`DIRECT_VOICE_SETTINGS`) with RVC's defaults.
    pub direct: Value,
    /// The common custom translation instructions (`LLM_TRANSLATION_INSTRUCTIONS`).
    pub llm_instructions: String,
    /// Running audio applications `(executable, label)` reported by the core.
    pub speaker_apps: Vec<(String, String)>,
    pub speaker_apps_loading: bool,
    pub speaker_apps_failed: bool,
}

/// A change of a node for the workflow it was made in. `value` is what the node holds from now on;
/// `None` follows the common settings again.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeEdit {
    pub plan: u64,
    pub node: String,
    pub value: Option<NodeValue>,
}

/// Where a field is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    node: String,
    id: SettingId,
    panel: bool,
}

/// What a field holds that the node does not yet.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    place: Place,
    value: SettingValue,
    /// When it last changed, in the time of the frames.
    at: Duration,
    problem: Option<String>,
}

/// How the pointer and the keyboard met the settings of a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RowsUse {
    pub hovered: bool,
    /// A field has the keyboard or takes a press.
    pub focused: bool,
    /// Escape in a field with nothing to drop: the keyboard goes back to the card.
    pub leave: bool,
    /// The keyboard pressed the handle that opens and closes the settings.
    pub keyed: bool,
    /// The way to all settings of the node was pressed.
    pub all: bool,
}

/// The settings of the cards for one frame of the graph.
pub struct CardSettings<'a> {
    pub state: &'a mut NodeSettings,
    /// Whether the detail panel takes edits of the routes: the default workflow has them read-only.
    pub can_edit: bool,
    /// Whether the nodes take edits now. One in the default workflow makes a copy of it.
    pub unlocked: bool,
}

/// The main settings of the nodes over the common settings, and which cards show them.
#[derive(Default)]
pub struct NodeSettings {
    pub(crate) trimasel: super::trimasel::Installer,
    language_voices: language_voices::Editor,
    /// The opened cards of each workflow. Kept while the app runs.
    open: HashMap<u64, BTreeSet<String>>,
    plan: u64,
    /// The card opened or used last: an opened card can reach over its neighbor.
    front: Option<String>,
    pub values: CommonValues,
    /// The lists of the microphones, the speakers and the outputs.
    lists: [DeviceRead; 3],
    /// Running audio applications for per-app `core.speaker` selection.
    apps: DeviceRead,
    /// `core.speaker` nodes switched to application mode in the detail panel before choosing an app.
    app_mode_nodes: BTreeSet<String>,
    /// The voices of the engine whose node the detail panel shows.
    voices: VoiceCheck,
    /// The engine to ask for its voices before the next frame, with its address.
    ask_voices: Option<(&'static str, String)>,
    /// Whether the list of in-app VOICEVOX was read since the panel opened.
    voices_read: bool,
    /// The page of a voice's terms that was pressed.
    link: Option<String>,
    push_seq: u64,
    was_ready: bool,
    draft: Option<Draft>,
    /// The field that takes the keyboard again in the next frame ([`Self::focus_again`]).
    refocus: Option<Place>,
    /// Changes for the workflows, taken in the same frame ([`Self::next_edit`]).
    edits: Vec<NodeEdit>,
    /// The node whose settings the detail panel shows.
    panel: Option<String>,
    pub(super) wiring_hint: super::inspector::WiringHint,
    /// A shorter list can put another disconnect button under the same pointer.
    pub(super) last_disconnect: Option<super::inspector::DisconnectPress>,
    /// Active drag selection inside the `core.screen_region` picker canvas: `(node_id, anchor_01, current_01)`.
    pub(super) region_drag: Option<(String, [f32; 2], [f32; 2])>,
    /// Armed 5-second inline delete confirmation for a node in the detail drawer (Decision 692 #1).
    pub(super) delete_armed: Option<(String, std::time::Instant)>,
    /// What this frame drew: the panel's rows, a field to type in, the field of the draft, and a
    /// field to type in that has the keyboard.
    drew: Drew,
}

#[derive(Clone, Copy, Debug, Default)]
struct Drew {
    panel: bool,
    text: bool,
    draft: bool,
    typing: bool,
}

impl fmt::Debug for NodeSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeSettings").field("open", &self.open).field("draft", &self.draft).finish_non_exhaustive()
    }
}

/// A list of devices the core answers with.
#[derive(Default)]
struct DeviceRead {
    slot: RequestSlot,
    /// A row that shows the list was drawn.
    wanted: bool,
    asked: bool,
    failed: bool,
    listed: Vec<(String, String)>,
}

impl DeviceRead {
    fn poll(&mut self, link: &CoreLink, command: astarot_core::dispatch::CoreCommand, read: impl Fn(&Value) -> Vec<(String, String)>) {
        if self.wanted && !self.asked {
            self.asked = true;
            self.slot.send_command(link, command);
        }
        if let Some(reply) = self.slot.poll(link) {
            self.failed = reply.outcome.is_err();
            if let Ok(answer) = reply.outcome {
                self.listed = read(&answer);
            }
        }
    }

    fn loading(&self) -> bool {
        !self.asked || self.slot.is_pending()
    }
}

impl NodeSettings {
    /// The workflow shown now. The opened cards are kept for each.
    pub(super) fn show_plan(&mut self, plan: u64) {
        if self.plan != plan {
            self.forget_changes();
            self.plan = plan;
            self.front = None;
        }
    }

    /// Another workflow takes the place of the open one. What was changed there and not taken yet
    /// goes with its edits, and a new workflow starts with its cards closed.
    pub(super) fn begin_visit(&mut self) {
        self.forget_changes();
        self.open.remove(&UNSAVED_ID);
    }

    /// A copy takes the place of the open workflow. What was changed there and not taken yet goes
    /// into the copy, which starts with its cards closed.
    pub(super) fn begin_copy(&mut self) {
        self.draft = None;
        self.open.remove(&UNSAVED_ID);
        self.follow(self.plan, UNSAVED_ID);
    }

    /// Drops what the fields hold and the changes not taken yet, as the edits are discarded.
    pub(super) fn forget_changes(&mut self) {
        self.draft = None;
        self.edits.clear();
        self.app_mode_nodes.clear();
    }

    /// An unsaved workflow took a number of its own as it was saved.
    pub(super) fn plan_renumbered(&mut self, from: u64, to: u64) {
        if from != to && let Some(open) = self.open.remove(&from) {
            self.open.insert(to, open);
        }
        self.follow(from, to);
    }

    /// An edit of the default workflow made a copy to hold it. The cards stay as they are.
    pub(super) fn plan_copied(&mut self, from: u64, to: u64) {
        self.open.insert(to, self.open.get(&from).cloned().unwrap_or_default());
        self.follow(from, to);
    }

    /// The workflow shown goes by another number: so does what is typed or changed in it.
    fn follow(&mut self, from: u64, to: u64) {
        if self.plan == from {
            self.plan = to;
        }
        for edit in self.edits.iter_mut().filter(|edit| edit.plan == from) {
            edit.plan = to;
        }
    }

    pub fn is_open(&self, node: &str) -> bool {
        self.open.get(&self.plan).is_some_and(|open| open.contains(node))
    }

    pub(super) fn any_open(&self) -> bool {
        self.open.get(&self.plan).is_some_and(|open| !open.is_empty())
    }

    /// Opens or closes the settings of the card of `node`. Answers whether they are open now.
    pub fn toggle_open(&mut self, node: &str) -> bool {
        let open = self.open.entry(self.plan).or_default();
        if open.remove(node) {
            if self.draft.as_ref().is_some_and(|draft| !draft.place.panel && draft.place.node == node) {
                self.leave_draft();
            }
            return false;
        }
        open.insert(node.to_owned());
        self.front = Some(node.to_owned());
        self.read_again();
        true
    }

    /// As rows open, the lists that no push keeps up to date, or that could not be read, are
    /// asked for again.
    fn read_again(&mut self) {
        for list in &mut self.lists {
            list.asked &= !list.failed;
        }
        self.lists[2].asked = false;
        self.apps.asked = false;
        self.voices_read = false;
    }

    /// Another screen is shown in place of the graph. What was downloaded there is read again as the
    /// graph comes back.
    pub(crate) fn left(&mut self) {
        self.voices_read = false;
    }

    /// The page to open for the user.
    pub(crate) fn take_link(&mut self) -> Option<String> {
        self.link.take()
    }

    /// How much taller the settings make each opened card.
    pub(super) fn heights(&self, catalog: &[NodeMeta], theme: &SegalTheme) -> HashMap<String, f32> {
        let layout = CardSettingsLayout::new(theme);
        catalog.iter().map(|meta| (meta.id.clone(), self.added_height(meta, layout)))
            .filter(|(_, added)| *added > 0.0).collect()
    }

    /// How much taller the settings make the card of a node now.
    pub(super) fn added_height(&self, meta: &NodeMeta, layout: CardSettingsLayout) -> f32 {
        if self.is_open(&meta.id) { layout.height(&self.fields(meta)) } else { 0.0 }
    }

    /// The rows on the card of a node, for the space they take: the settings that are changed there,
    /// then what is only shown. A card without any has nothing to open.
    pub(super) fn fields(&self, meta: &NodeMeta) -> Vec<CardField> {
        self.ids(meta).iter().filter(|id| id.on_card()).map(|id| id.card_field()).chain(meta.values.iter().map(|_| CardField::Value)).collect()
    }

    /// The order to draw the cards in: the opened ones last, over the cards they reach, and the
    /// one used last on top.
    pub(super) fn drawn_last(&self, node: &str) -> u8 {
        if !self.is_open(node) { 0 } else if self.front.as_deref() == Some(node) { 2 } else { 1 }
    }

    /// Whether a field to type in has the keyboard: Undo and Redo are then the field's.
    pub(super) fn typing(&self) -> bool {
        self.drew.typing
    }

    /// Starts a frame of the workspace. Answers whether the last one drew a field to type in.
    pub(super) fn begin(&mut self) -> bool {
        self.wiring_hint.begin_frame();
        let drew = std::mem::take(&mut self.drew);
        if !drew.panel {
            self.language_voices.clear_sliders();
            self.panel = None;
        }
        // The field is gone, as the panel closed or the window became too narrow for the graph.
        if !drew.draft {
            self.leave_draft();
        }
        drew.text
    }

    /// Takes what a field holds that will not be drawn again, as if the user had left it.
    fn leave_draft(&mut self) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        let value = match draft.value {
            SettingValue::Text(typed) if draft.place.id == SettingId::TranslationInstructions => {
                schema::llm_instructions_valid(&typed).then_some(SettingValue::Text(typed))
            }
            SettingValue::Text(typed) if draft.place.id == SettingId::SpeakerAppExecutable => {
                speaker_app_input_valid(&typed).then_some(SettingValue::Text(typed))
            }
            SettingValue::Text(typed)
                if matches!(
                    draft.place.id,
                    SettingId::TextFind
                        | SettingId::TextReplace
                        | SettingId::TextMaskWords
                        | SettingId::TextTemplate
                        | SettingId::PhraseText
                        | SettingId::SwitchPattern
                        | SettingId::RandomCandidates
                        | SettingId::TriggerHotkey
                        | SettingId::AppendFile
                        | SettingId::OscHost
                        | SettingId::OscAddress
                ) =>
            {
                let valid = !typed.chars().any(|c| c.is_control() && c != '\n')
                    && typed.chars().count() <= 1024;
                valid.then_some(SettingValue::Text(typed))
            }
            SettingValue::Text(typed) => tts_page::voice_to_save(&typed).map(SettingValue::Text),
            value => Some(value),
        };
        if let Some(value) = value.and_then(|value| self.node_value(draft.place.id, value)) {
            self.edits.push(NodeEdit { plan: self.plan, node: draft.place.node, value: Some(value) });
        }
    }

    /// Takes what a field holds before the workflow is saved. What the field refused stays in it.
    pub(super) fn settle(&mut self) {
        if self.has_draft() {
            self.leave_draft();
        }
    }

    /// Whether a field holds a change that the workflow does not have yet.
    pub(super) fn has_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.problem.is_none())
    }

    pub(super) fn has_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    /// The first change of a node that its workflow does not have yet.
    pub(super) fn next_edit(&mut self) -> Option<NodeEdit> {
        (!self.edits.is_empty()).then(|| self.edits.remove(0))
    }

    #[cfg(test)]
    fn take_edits(&mut self) -> Vec<NodeEdit> {
        std::mem::take(&mut self.edits)
    }

    /// The field of a number holds `value`, still being typed.
    #[cfg(test)]
    pub(super) fn type_number(&mut self, node: &str, id: SettingId, value: f64) {
        let place = Place { node: node.into(), id, panel: false };
        self.draft = Some(Draft { place, value: SettingValue::Number(value), at: Duration::ZERO, problem: None });
    }

    #[cfg(test)]
    pub(super) fn hold_edits(&mut self, edits: impl IntoIterator<Item = NodeEdit>) {
        self.edits.extend(edits);
    }

    /// Before a frame of the graph: takes the lists of devices and reads the common settings. A
    /// list is asked for once a row that shows it is drawn.
    pub(crate) fn frame(&mut self, config: &Config, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        if ready != self.was_ready {
            self.was_ready = ready;
            self.lists = Default::default();
            self.apps = DeviceRead::default();
            self.voices = VoiceCheck::default();
            self.voices_read = false;
            self.push_seq = link.map_or(0, CoreLink::push_seq);
        }
        if let Some(link) = link.filter(|_| ready) {
            self.read_lists(link);
        }
        self.read_values(config);
        self.language_voices.frame(config, link.filter(|_| ready));
    }

    fn read_lists(&mut self, link: &CoreLink) {
        if let Some((engine, url)) = self.ask_voices.take() {
            self.voices.ask(link, engine, &url);
        }
        self.voices.poll(link);
        let [mic, speaker, outputs] = &mut self.lists;
        mic.poll(link, astarot_core::dispatch::CoreCommand::GetSelectableMicDeviceOptions, device_options);
        speaker.poll(link, astarot_core::dispatch::CoreCommand::GetSelectableSpeakerDeviceOptions, device_options);
        outputs.poll(
            link,
            astarot_core::dispatch::CoreCommand::GetVoiceOutputDevices(
                astarot_core::protocol::input::VoiceOutputDevicesQuery { talk_ai: false },
            ),
            tts_page::output_list,
        );
        self.apps.poll(
            link,
            astarot_core::dispatch::CoreCommand::GetSelectableSpeakerAppOptions,
            speaker_app_options,
        );
        // The core says the lists again by itself when a device comes or goes.
        for push in link.pushes_since(self.push_seq) {
            self.push_seq = push.seq;
            let list = match push.endpoint.as_str() {
                "/run/selectable_mic_device_options" => &mut *mic,
                "/run/selectable_speaker_device_options" => &mut *speaker,
                _ => continue,
            };
            if push.status == 200 {
                list.asked = true;
                list.failed = false;
                list.listed = device_options(&push.result);
            }
        }
    }

    fn read_values(&mut self, config: &Config) {
        let capture = |source: Source, list: &DeviceRead| CommonCapture {
            saved: device_page::saved_device(config, source),
            listed: list.listed.clone(),
            loading: list.loading(),
            failed: list.failed,
            asked: list.asked,
            pipewire: device_page::lists_pipewire_outputs(config, source),
        };
        let [mic, speaker, outputs] = &self.lists;
        self.values = CommonValues {
            mic: capture(Source::Mic, mic),
            speaker: capture(Source::Speaker, speaker),
            voice: config.get("VOICE_SETTINGS"),
            voices: EngineVoices::of(config),
            outputs: (!outputs.loading()).then(|| outputs.listed.clone()),
            outputs_failed: outputs.failed,
            direct: rvc_page::with_defaults(&config.read_json(keys::DIRECT_VOICE_SETTINGS)),
            llm_instructions: config.translation().llm_instructions,
            speaker_apps: self.apps.listed.clone(),
            speaker_apps_loading: self.apps.loading(),
            speaker_apps_failed: self.apps.failed,
        };
    }

    fn capture_of(&self, id: SettingId) -> (Source, &CommonCapture) {
        if matches!(id, SettingId::MicAuto | SettingId::MicDevice) { (Source::Mic, &self.values.mic) } else { (Source::Speaker, &self.values.speaker) }
    }

    /// What a node holds once `id` is given `value`. `None` for a setting that is not the node's,
    /// and for a choice that is not listed.
    fn node_value(&self, id: SettingId, value: SettingValue) -> Option<NodeValue> {
        let common = &self.capture_of(id).1;
        Some(match (id, value) {
            (SettingId::MicAuto | SettingId::SpeakerAuto, SettingValue::Switch(true)) => NodeValue::Capture(Saved { auto: true, ..Saved::default() }),
            // The device that the common settings hold is the one captured until now, or near it.
            (SettingId::MicAuto | SettingId::SpeakerAuto, SettingValue::Switch(false)) => NodeValue::Capture(Saved { auto: false, ..common.saved.clone() }),
            (SettingId::MicDevice | SettingId::SpeakerDevice, SettingValue::Choice(device)) => {
                let (id, name) = common.listed.iter().find(|(id, _)| *id == device)?.clone();
                NodeValue::Capture(Saved { host: common.saved.host.clone(), name, id, auto: false })
            }
            (SettingId::SpeakerApp, SettingValue::Choice(executable)) => {
                if executable.is_empty() {
                    return None;
                }
                let label = self
                    .values
                    .speaker_apps
                    .iter()
                    .find(|(exec, _)| *exec == executable)
                    .map(|(_, label)| label.as_str())
                    .unwrap_or("");
                NodeValue::SpeakerApp(Some(SpeakerApp::new(&executable, label)?))
            }
            (SettingId::SpeakerAppExecutable, SettingValue::Text(text)) => {
                if text.trim().is_empty() {
                    NodeValue::SpeakerApp(None)
                } else {
                    if !speaker_app_input_valid(&text) {
                        return None;
                    }
                    let trimmed = text.trim();
                    let label = self
                        .values
                        .speaker_apps
                        .iter()
                        .find(|(exec, _)| exec.eq_ignore_ascii_case(trimmed))
                        .map(|(_, label)| label.as_str())
                        .unwrap_or("");
                    NodeValue::SpeakerApp(Some(SpeakerApp::new(trimmed, label)?))
                }
            }
            (SettingId::LanguagePreset, SettingValue::Choice(tab)) => NodeValue::Languages(tab),
            (SettingId::TranslationInstructions, SettingValue::Text(text)) => NodeValue::TranslationInstructions(text),
            (SettingId::Voice, SettingValue::Text(name)) => NodeValue::Voice(name),
            (SettingId::EngineVoice, SettingValue::Choice(id)) => {
                let listed = engine_voices::voices(self.voices.last());
                engine_voices::listed(listed, &id)?;
                NodeValue::EngineVoice(engine_voices::chosen(listed, &id))
            }
            (SettingId::OutputDevice, SettingValue::Choice(device)) => {
                let listed = self.values.outputs.iter().flatten().find(|(id, _)| *id == device);
                NodeValue::Output { name: listed.map(|(_, name)| name.clone()).unwrap_or_default(), id: device }
            }
            (SettingId::RvcPitch, SettingValue::Number(number)) => NodeValue::Pitch(number.round() as i64),
            (SettingId::RvcProtect, SettingValue::Number(number)) => NodeValue::Protect((number * 100.0).round() / 100.0),
            (SettingId::RvcFilterRadius, SettingValue::Number(number)) => NodeValue::FilterRadius(number.round() as u8),
            (SettingId::RvcRmsMixRate, SettingValue::Number(number)) => NodeValue::RmsMixRate((number * 100.0).round() / 100.0),
            (SettingId::RvcBlend, SettingValue::Number(number)) => NodeValue::IndexRate((number * 100.0).round() / 100.0),
            (SettingId::RateLimitInterval, SettingValue::Number(secs)) => {
                NodeValue::RateLimitIntervalMs((secs * 1000.0).round().clamp(100.0, 60_000.0) as u64)
            }
            (SettingId::RateLimitOverflow, SettingValue::Choice(mode)) => NodeValue::RateLimitOverflow(mode),
            (SettingId::DebounceWindow, SettingValue::Number(secs)) => {
                NodeValue::DebounceWindowMs((secs * 1000.0).round().clamp(100.0, 60_000.0) as u64)
            }
            (SettingId::DebounceMode, SettingValue::Choice(mode)) => NodeValue::DebounceMode(mode),
            (SettingId::TextFind, SettingValue::Text(text)) => NodeValue::TextFind(text),
            (SettingId::TextReplace, SettingValue::Text(text)) => NodeValue::TextReplace(text),
            (SettingId::TextCaseSensitive, SettingValue::Switch(flag)) => NodeValue::TextCaseSensitive(flag),
            (SettingId::TextUseRegex, SettingValue::Switch(flag)) => NodeValue::TextUseRegex(flag),
            (SettingId::TextMaskWords, SettingValue::Text(words)) => NodeValue::TextMaskWords(words),
            (SettingId::TextMaxChars, SettingValue::Number(n)) => NodeValue::TextMaxChars(n.round().clamp(0.0, 2000.0) as u64),
            (SettingId::TextTemplate, SettingValue::Text(tpl)) => NodeValue::TextTemplate(tpl),
            (SettingId::SplitMaxChars, SettingValue::Number(n)) => NodeValue::TextMaxChars(n.round().clamp(10.0, 1000.0) as u64),
            (SettingId::SplitInterval, SettingValue::Number(secs)) => {
                NodeValue::SplitIntervalMs((secs * 1000.0).round().clamp(0.0, 10_000.0) as u64)
            }
            (SettingId::PhraseText, SettingValue::Text(phrase)) => NodeValue::PhraseText(phrase),
            (SettingId::SleepDelay, SettingValue::Number(secs)) => {
                NodeValue::SleepDelayMs((secs * 1000.0).round().clamp(0.0, 30_000.0) as u64)
            }
            (SettingId::CounterEvery, SettingValue::Number(n)) => {
                NodeValue::CounterEvery(n.round().clamp(1.0, 1000.0) as u64)
            }
            (SettingId::GateOpen, SettingValue::Switch(open)) => NodeValue::GateOpen(open),
            (SettingId::SwitchMatchBy, SettingValue::Choice(by)) => NodeValue::SwitchMatchBy(by),
            (SettingId::SwitchPattern, SettingValue::Text(pat)) => NodeValue::SwitchPattern(pat),
            (SettingId::RandomCandidates, SettingValue::Text(cands)) => NodeValue::RandomCandidates(cands),
            (SettingId::TriggerHotkey, SettingValue::Text(keys)) => NodeValue::TriggerHotkey(keys),
            (SettingId::TriggerInterval, SettingValue::Number(secs)) => {
                NodeValue::TriggerIntervalMs((secs * 1000.0).round().clamp(1_000.0, 3_600_000.0) as u64)
            }
            (SettingId::AudioThreshold, SettingValue::Number(db)) => {
                NodeValue::AudioThresholdDb(db.round().clamp(-60.0, 0.0) as i64)
            }
            (SettingId::AudioCooldown, SettingValue::Number(secs)) => {
                NodeValue::AudioCooldownMs((secs * 1000.0).round().clamp(100.0, 60_000.0) as u64)
            }
            (SettingId::CaptionDelay, SettingValue::Number(secs)) => {
                NodeValue::CaptionDelayMs((secs * 1000.0).round().clamp(0.0, 10_000.0) as u64)
            }
            (SettingId::AudioGain, SettingValue::Number(db)) => {
                NodeValue::AudioGainDb(db.round().clamp(-24.0, 24.0) as i64)
            }
            (SettingId::AudioDelay, SettingValue::Number(ms)) => {
                NodeValue::AudioDelayMs(ms.round().clamp(0.0, 2_000.0) as u64)
            }
            (SettingId::RegionSource, SettingValue::Choice(source)) => NodeValue::RegionSource(source),
            (SettingId::RegionX, SettingValue::Number(pct)) => {
                NodeValue::RegionX((pct * 10.0).round().clamp(0.0, 999.0) as u64)
            }
            (SettingId::RegionY, SettingValue::Number(pct)) => {
                NodeValue::RegionY((pct * 10.0).round().clamp(0.0, 999.0) as u64)
            }
            (SettingId::RegionW, SettingValue::Number(pct)) => {
                NodeValue::RegionW((pct * 10.0).round().clamp(1.0, 1000.0) as u64)
            }
            (SettingId::RegionH, SettingValue::Number(pct)) => {
                NodeValue::RegionH((pct * 10.0).round().clamp(1.0, 1000.0) as u64)
            }
            (SettingId::AppendFile, SettingValue::Text(file)) => NodeValue::AppendFile(file),
            (SettingId::AppendFormat, SettingValue::Choice(fmt)) => NodeValue::AppendFormat(fmt),
            (SettingId::OscHost, SettingValue::Text(host)) => NodeValue::OscHost(host),
            (SettingId::OscPort, SettingValue::Number(port)) => {
                NodeValue::OscPort(port.round().clamp(1.0, 65535.0) as u64)
            }
            (SettingId::OscAddress, SettingValue::Text(addr)) => NodeValue::OscAddress(addr),
            (SettingId::OscValueType, SettingValue::Choice(kind)) => NodeValue::OscValueType(kind),
            _ => return None,
        })
    }

    /// The row of the device of a capture: the node's `own` choice, or the common one.
    fn device_row(&self, row: NodeSetting, own: Option<&Saved>) -> NodeSetting {
        let (source, common) = self.capture_of(row.id);
        let CommonCapture { listed, loading, failed, asked, pipewire, .. } = common;
        let saved = own.unwrap_or(&common.saved);
        // A node that follows the default beside a device chosen in the common settings.
        if saved.auto && !common.saved.auto {
            let options = vec![(String::new(), ng::stage2::SUMMARY_AUTO_DEVICE.to_string())];
            return NodeSetting {
                input: SettingInput::Choice { value: String::new(), options },
                disabled: true,
                reason: Some(feedback::MANUAL_DEVICE.to_string()),
                ..row
            };
        }
        // While both follow it, the common settings know the device.
        let shown = if saved.auto { &common.saved } else { saved };
        let list = DeviceList { listed, loading: *loading, failed: *failed, asked: *asked };
        let mut choices = device_choices(source, shown, list, saved.auto, *pipewire);
        // The list is of the common settings' host: a device of another one is not known to be gone.
        if source == Source::Mic && shown.host != common.saved.host && !listed.iter().any(|(id, _)| *id == shown.id) {
            choices.disconnected = None;
            if let Some(option) = choices.options.iter_mut().find(|(id, _)| *id == shown.id) {
                option.1.clone_from(&shown.name);
            }
        }
        let reason = if *loading {
            Some(feedback::LOADING)
        } else if *failed {
            Some(feedback::LIST_FAILED)
        } else {
            choices.disconnected.or(saved.auto.then_some(feedback::MANUAL_DEVICE))
        };
        NodeSetting {
            input: SettingInput::Choice { value: choices.selected, options: choices.options },
            disabled: row.disabled || *loading || *failed || saved.auto || !choices.has_choices,
            reason: reason.map(|key| key.to_string()),
            ..row
        }
    }

    /// The settings a node shows, whatever they hold now. Empty for a node without any.
    pub fn ids(&self, meta: &NodeMeta) -> &'static [SettingId] {
        match meta.kind.as_str() {
            "core.mic" => &[SettingId::MicAuto, SettingId::MicDevice],
            "core.speaker" => &[
                SettingId::SpeakerTargetMode,
                SettingId::SpeakerAuto,
                SettingId::SpeakerDevice,
                SettingId::SpeakerApp,
                SettingId::SpeakerAppExecutable,
            ],
            // The panel has the route's settings only for a node of one of the routes.
            "core.translate" if meta.route_id.is_none() => &[SettingId::LanguagePreset, SettingId::TranslationInstructions],
            "core.translate" => &[SettingId::Translate, SettingId::LanguagePreset, SettingId::TranslationInstructions],
            "core.rvc" => &[SettingId::RvcPitch, SettingId::RvcBlend, SettingId::RvcProtect, SettingId::RvcFilterRadius, SettingId::RvcRmsMixRate],
            "core.tts.speechcpp" | "core.tts.irodori_cpu" => &[SettingId::Voice],
            kind if voices_of(kind).is_some() => &[SettingId::EngineVoice],
            "core.output" => &[SettingId::OutputDevice],
            "core.rate_limit" => &[SettingId::RateLimitInterval, SettingId::RateLimitOverflow],
            "core.debounce" => &[SettingId::DebounceWindow, SettingId::DebounceMode],
            "core.text_replace" => &[
                SettingId::TextFind,
                SettingId::TextReplace,
                SettingId::TextCaseSensitive,
                SettingId::TextUseRegex,
                SettingId::TextMaskWords,
                SettingId::TextMaxChars,
            ],
            "core.text_template" => &[SettingId::TextTemplate],
            "core.text_split" => &[SettingId::SplitMaxChars, SettingId::SplitInterval],
            "core.phrase_source" => &[SettingId::PhraseText],
            "core.sleep" => &[SettingId::SleepDelay],
            "core.counter" => &[SettingId::CounterEvery],
            "core.toggle_gate" => &[SettingId::GateOpen],
            "core.switch" => &[SettingId::SwitchMatchBy, SettingId::SwitchPattern, SettingId::TextCaseSensitive],
            "core.random_choice" => &[SettingId::RandomCandidates],
            "core.trigger.hotkey" => &[SettingId::TriggerHotkey],
            "core.trigger.interval" => &[SettingId::TriggerInterval],
            "core.trigger.audio_level" => &[SettingId::AudioThreshold, SettingId::AudioCooldown],
            "core.caption_delay" => &[SettingId::CaptionDelay],
            "core.audio_gain" => &[SettingId::AudioGain],
            "core.audio_delay" => &[SettingId::AudioDelay],
            "core.screen_region" => &[
                SettingId::RegionSource,
                SettingId::RegionX,
                SettingId::RegionY,
                SettingId::RegionW,
                SettingId::RegionH,
            ],
            "core.file_append" => &[SettingId::AppendFile, SettingId::AppendFormat],
            "core.osc_send" => &[
                SettingId::OscHost,
                SettingId::OscPort,
                SettingId::OscAddress,
                SettingId::OscValueType,
            ],
            _ => &[],
        }
    }

    /// The address an engine is asked at. In-app VOICEVOX has none.
    fn address_of(&self, engine: &str) -> String {
        tts_page::installed_engine(engine).map_or_else(String::new, |installed| {
            self.values.voice.get(installed.url_field).and_then(Value::as_str).unwrap_or(installed.example).to_owned()
        })
    }

    /// The voices of `engine` as it answered last.
    fn voices_answer(&self, engine: &str) -> Option<&Value> {
        self.voices.answer(engine, &self.address_of(engine))
    }

    /// The row of the voice of `engine`: the node's `own`, or the one last chosen for the engine.
    fn voice_row(&self, row: NodeSetting, engine: &str, own: Option<&EngineVoice>, common: Option<&EngineVoice>) -> NodeSetting {
        let answer = self.voices_answer(engine);
        let voices = engine_voices::voices(answer);
        let saved = own.or(common).filter(|voice| !voice.id.is_empty());
        let mut options = engine_voices::options(engine, voices, saved);
        if saved.is_some() {
            // Once a voice is chosen, none is no choice: "Use common settings" takes it back.
            options.remove(0);
        }
        let reason = if self.voices.is_pending() || answer.is_none() && engine == tts_page::VOICEVOX_CORE {
            Some(feedback::LOADING.to_string())
        } else if let Some(installed) = tts_page::installed_engine(engine) {
            let (tone, words) = engine_voices::installed_readout(installed, answer, false);
            let without = answer.and_then(engine_voices::no_voices).map(|(_, words)| words.to_string());
            if tone == ReadoutTone::Active { without } else { Some(words) }
        } else {
            engine_voices::in_app_missing(answer).map(|key| key.to_string())
        };
        NodeSetting {
            input: SettingInput::Choice { value: saved.map(|voice| engine_voices::shown_id(engine, voices, voice)).unwrap_or_default(), options },
            disabled: row.disabled || voices.is_empty(),
            reason,
            ..row
        }
    }

    /// The rows of a node. `can_edit` is whether the panel takes edits of the routes, and `unlocked`
    /// whether the nodes take edits now.
    pub fn of(&self, meta: &NodeMeta, project: &Project, can_edit: bool, unlocked: bool) -> Vec<NodeSetting> {
        let node = project.graph.nodes.iter().find(|node| node.id == meta.id);
        self.ids(meta).iter().map(|&id| self.row(id, meta, project, node, can_edit, unlocked)).collect()
    }

    fn row(&self, id: SettingId, meta: &NodeMeta, project: &Project, node: Option<&GraphNode>, can_edit: bool, unlocked: bool) -> NodeSetting {
        let values = &self.values;
        let row = |label: String, own: bool, input: SettingInput| NodeSetting {
            id, label, hint: None, input, disabled: !unlocked, reason: None, problem: None, own,
        };
        match id {
            SettingId::MicAuto | SettingId::SpeakerAuto => {
                let own = node.and_then(GraphNode::capture_choice);
                let auto = own.as_ref().map_or(self.capture_of(id).1.saved.auto, |own| own.auto);
                row(device_text::LABEL_AUTO_SELECT.to_string(), own.is_some(), SettingInput::Switch(auto))
            }
            SettingId::MicDevice | SettingId::SpeakerDevice => {
                let own = node.and_then(GraphNode::capture_choice);
                self.device_row(row(device_text::LABEL_DEVICE.to_string(), own.is_some(), SettingInput::Switch(false)), own.as_ref())
            }
            SettingId::SpeakerTargetMode => {
                let own = node.and_then(GraphNode::speaker_app);
                let in_app_mode = own.is_some() || self.app_mode_nodes.contains(&meta.id);
                let value = if in_app_mode { "app" } else { "device" }.to_owned();
                let options = vec![
                    ("device".to_owned(), ng::settings::SPEAKER_TARGET_DEVICE.to_string()),
                    ("app".to_owned(), ng::settings::SPEAKER_TARGET_APP.to_string()),
                ];
                row(ng::settings::SPEAKER_TARGET.to_string(), own.is_some(), SettingInput::Choice { value, options })
            }
            SettingId::SpeakerApp => {
                let own = node.and_then(GraphNode::speaker_app);
                let listed = &values.speaker_apps;
                let mut options = Vec::new();
                if own.is_none() {
                    let placeholder = if listed.is_empty() && !values.speaker_apps_loading && !values.speaker_apps_failed {
                        ng::settings::SPEAKER_APP_NONE_RUNNING.to_string()
                    } else {
                        ng::settings::SPEAKER_APP_SELECT.to_string()
                    };
                    options.push((String::new(), placeholder));
                }
                for (exec, label) in listed {
                    options.push((exec.clone(), label.clone()));
                }
                let mut not_running = false;
                let selected = if let Some(app) = &own {
                    if let Some((exec, _)) = listed.iter().find(|(exec, _)| exec.eq_ignore_ascii_case(&app.executable)) {
                        exec.clone()
                    } else {
                        not_running = true;
                        let label = if values.speaker_apps_loading {
                            app.display_label().to_owned()
                        } else {
                            tr!(ng::settings::SPEAKER_APP_NOT_RUNNING, name = app.display_label()).to_string()
                        };
                        options.push((app.executable.clone(), label));
                        app.executable.clone()
                    }
                } else {
                    String::new()
                };
                let reason = if values.speaker_apps_loading {
                    Some(feedback::LOADING.to_string())
                } else if values.speaker_apps_failed {
                    Some(feedback::LIST_FAILED.to_string())
                } else {
                    None
                };
                let hint = if own.is_none() {
                    Some(ng::settings::SPEAKER_APP_MISSING_HINT.to_string())
                } else if not_running && !values.speaker_apps_loading && !values.speaker_apps_failed {
                    Some(tr!(ng::settings::SPEAKER_APP_WAITING, app = own.as_ref().unwrap().display_label()).to_string())
                } else {
                    None
                };
                NodeSetting {
                    hint,
                    disabled: !unlocked || values.speaker_apps_loading || values.speaker_apps_failed || (listed.is_empty() && own.is_none()),
                    reason,
                    ..row(ng::settings::SPEAKER_APP.to_string(), own.is_some(), SettingInput::Choice { value: selected, options })
                }
            }
            SettingId::SpeakerAppExecutable => {
                let own = node.and_then(GraphNode::speaker_app);
                let value = own.as_ref().map(|app| app.executable.clone()).unwrap_or_default();
                let input = SettingInput::Text {
                    value,
                    placeholder: ng::settings::SPEAKER_APP_EXECUTABLE_PLACEHOLDER.to_string(),
                };
                NodeSetting {
                    hint: Some(ng::settings::SPEAKER_APP_EXECUTABLE_HINT.to_string()),
                    ..row(ng::settings::SPEAKER_APP_EXECUTABLE.to_string(), own.is_some(), input)
                }
            }
            SettingId::Translate => {
                let route = meta.route_id.map(|route| project.routes.get(route));
                let on = route.is_some_and(|route| route.on);
                let reason = if !can_edit { Some(ng::settings::READ_ONLY) } else if !on { Some(ng::summary::ROUTE_DISABLED) } else { None };
                NodeSetting {
                    disabled: reason.is_some(),
                    reason: reason.map(|key| key.to_string()),
                    ..row(ng::settings::TRANSLATE.to_string(), true, SettingInput::Switch(route.is_some_and(|route| route.translate)))
                }
            }
            SettingId::LanguagePreset => {
                let own = node.and_then(GraphNode::own_languages);
                let tab = own.unwrap_or(&project.tab);
                let languages = |tab: &str| node.map_or_else(|| project.languages_of(tab), |node| project.languages_at(node, tab));
                let options = TABS.iter().map(|tab| ((*tab).to_owned(), format!("{tab} {}", crate::language_names::preset(&languages(tab))))).collect();
                NodeSetting {
                    hint: Some(tr!(ng::settings::TRANSLATOR, name = engine_label(project.engine_of(tab))).to_string()),
                    ..row(ng::LANGUAGE_TAB.to_string(), own.is_some(), SettingInput::Choice { value: tab.to_owned(), options })
                }
            }
            SettingId::TranslationInstructions => {
                let own = node.and_then(GraphNode::own_translation_instructions);
                let value = own.unwrap_or(&values.llm_instructions).to_owned();
                let input = SettingInput::Text { value, placeholder: ng::settings::TRANSLATION_INSTRUCTIONS_PLACEHOLDER.to_string() };
                let hint = if own.is_some() {
                    ng::settings::TRANSLATION_INSTRUCTIONS_OWN_HINT.to_string()
                } else {
                    ng::settings::TRANSLATION_INSTRUCTIONS_INHERIT_HINT.to_string()
                };
                NodeSetting {
                    hint: Some(hint),
                    ..row(instructions_text::LABEL.to_string(), own.is_some(), input)
                }
            }
            SettingId::RvcPitch => {
                let own = node.and_then(GraphNode::own_pitch);
                let common = || values.direct.get("rvc_pitch").and_then(Value::as_f64).unwrap_or(0.0);
                let value = own.map_or_else(common, |pitch| pitch as f64);
                let input = SettingInput::Number { value, min: PITCH.0, max: PITCH.1, step: 1.0, decimals: 0 };
                NodeSetting { hint: Some(ng::settings::PITCH_HINT.to_string()), ..row(ng::settings::PITCH.to_string(), own.is_some(), input) }
            }
            SettingId::RvcProtect => {
                let own = node.and_then(GraphNode::own_protect);
                let value = own.or_else(|| values.direct.get("rvc_protect").and_then(Value::as_f64)).unwrap_or(0.5);
                let input = SettingInput::Number { value, min: 0.0, max: 0.5, step: 0.01, decimals: 2 };
                NodeSetting { hint: Some(voice_text::VC_RVC_PROTECT_HINT.to_string()), ..row(voice_text::VC_RVC_PROTECT.to_string(), own.is_some(), input) }
            }
            SettingId::RvcFilterRadius => {
                let own = node.and_then(GraphNode::own_filter_radius);
                let value = own.map(f64::from).or_else(|| values.direct.get("rvc_filter_radius").and_then(Value::as_f64)).unwrap_or(0.0);
                let input = SettingInput::Number { value, min: 0.0, max: 7.0, step: 1.0, decimals: 0 };
                NodeSetting { hint: Some(voice_text::VC_RVC_FILTER_RADIUS_HINT.to_string()), ..row(voice_text::VC_RVC_FILTER_RADIUS.to_string(), own.is_some(), input) }
            }
            SettingId::RvcRmsMixRate => {
                let own = node.and_then(GraphNode::own_rms_mix_rate);
                let value = own.or_else(|| values.direct.get("rvc_rms_mix_rate").and_then(Value::as_f64)).unwrap_or(1.0);
                let input = SettingInput::Number { value, min: 0.0, max: 1.0, step: 0.01, decimals: 2 };
                NodeSetting { hint: Some(voice_text::VC_RVC_RMS_MIX_RATE_HINT.to_string()), ..row(voice_text::VC_RVC_RMS_MIX_RATE.to_string(), own.is_some(), input) }
            }
            SettingId::RvcBlend => {
                let own = node.and_then(GraphNode::own_index_rate);
                let blend = own.or_else(|| values.direct.get("rvc_index_rate").and_then(Value::as_f64)).unwrap_or(0.0);
                let index = values.direct.get("rvc_index").and_then(Value::as_str).unwrap_or_default();
                let input = SettingInput::Number { value: blend, min: 0.0, max: 1.0, step: 0.05, decimals: 2 };
                NodeSetting {
                    hint: Some(ng::settings::BLEND_HINT.to_string()),
                    problem: (blend > 0.0 && index.is_empty()).then(|| voice_ui::RVC_INDEX_REQUIRED.to_string()),
                    ..row(ng::settings::BLEND.to_string(), own.is_some(), input)
                }
            }
            SettingId::Voice => {
                let own = node.and_then(GraphNode::own_voice);
                let common = values.voice.get("japanese_voice").and_then(Value::as_str).unwrap_or_default();
                let input = SettingInput::Text { value: tts_page::voice_shown(own.unwrap_or(common)).to_owned(), placeholder: voice_ui::VOICE_NONE.to_string() };
                NodeSetting { hint: Some(voice_ui::VOICE_LIST_HINT.to_string()), ..row(ng::settings::VOICE.to_string(), own.is_some(), input) }
            }
            SettingId::EngineVoice => {
                let engine = voices_of(&meta.kind).unwrap_or_default();
                let own = node.and_then(GraphNode::own_engine_voice).map(|(_, voice)| voice);
                let row = row(voice_ui::engine::VOICE.to_string(), own.is_some(), SettingInput::Switch(false));
                self.voice_row(row, engine, own.as_ref(), values.voices.get(engine))
            }
            SettingId::OutputDevice => {
                let own = node.and_then(GraphNode::output_choice);
                let common = values.voice.get("output_device").and_then(Value::as_str).unwrap_or_default();
                let (device, name) = own.unwrap_or((common, ""));
                let managed = values.voice.get("routing").and_then(Value::as_str) == Some("managed");
                let listed = values.outputs.as_deref();
                let reason = if managed {
                    Some(ng::settings::MANAGED)
                } else if values.outputs_failed {
                    Some(feedback::LIST_FAILED)
                } else {
                    listed.is_none().then_some(feedback::LOADING)
                };
                let mut options = tts_page::device_options(listed.unwrap_or_default(), device, voice_text::SELECT_OUTPUT);
                if !device.is_empty() {
                    // Once a device is chosen, none is no choice: "Use common settings" takes it back.
                    options.remove(0);
                    if let Some(option) = options.last_mut().filter(|(id, _)| !name.is_empty() && id == device && !listed.into_iter().flatten().any(|(id, _)| id == device)) {
                        option.1 = if listed.is_some() { format!("{name} · {}", voice_text::DISCONNECTED) } else { name.to_owned() };
                    }
                }
                NodeSetting {
                    disabled: !unlocked || reason.is_some(),
                    reason: reason.map(|key| key.to_string()),
                    ..row(voice_text::OUTPUT_DEVICE.to_string(), own.is_some(), SettingInput::Choice { value: device.to_owned(), options })
                }
            }
            SettingId::RateLimitInterval => {
                let own = node.and_then(GraphNode::own_rate_limit_interval_ms);
                let ms = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_RATE_LIMIT_INTERVAL_MS,
                    GraphNode::rate_limit_interval_ms,
                );
                let input = SettingInput::Number { value: ms as f64 / 1000.0, min: 0.1, max: 60.0, step: 0.1, decimals: 1 };
                NodeSetting {
                    hint: Some(ng::settings::RATE_LIMIT_INTERVAL_HINT.to_string()),
                    ..row(ng::settings::RATE_LIMIT_INTERVAL.to_string(), own.is_some(), input)
                }
            }
            SettingId::RateLimitOverflow => {
                let own = node.and_then(GraphNode::own_rate_limit_overflow);
                let value = node.map_or("drop", GraphNode::rate_limit_overflow).to_owned();
                let options = vec![
                    ("drop".to_owned(), ng::settings::RATE_LIMIT_DROP.to_string()),
                    ("queue".to_owned(), ng::settings::RATE_LIMIT_QUEUE.to_string()),
                ];
                row(ng::settings::RATE_LIMIT_OVERFLOW.to_string(), own.is_some(), SettingInput::Choice { value, options })
            }
            SettingId::DebounceWindow => {
                let own = node.and_then(GraphNode::own_debounce_window_ms);
                let ms = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_DEBOUNCE_WINDOW_MS,
                    GraphNode::debounce_window_ms,
                );
                let input = SettingInput::Number { value: ms as f64 / 1000.0, min: 0.1, max: 60.0, step: 0.1, decimals: 1 };
                NodeSetting {
                    hint: Some(ng::settings::DEBOUNCE_WINDOW_HINT.to_string()),
                    ..row(ng::settings::DEBOUNCE_WINDOW.to_string(), own.is_some(), input)
                }
            }
            SettingId::DebounceMode => {
                let own = node.and_then(GraphNode::own_debounce_mode);
                let value = node.map_or("duplicate", GraphNode::debounce_mode).to_owned();
                let options = vec![
                    ("duplicate".to_owned(), ng::settings::DEBOUNCE_DUPLICATE.to_string()),
                    ("any".to_owned(), ng::settings::DEBOUNCE_ANY.to_string()),
                ];
                row(ng::settings::DEBOUNCE_MODE.to_string(), own.is_some(), SettingInput::Choice { value, options })
            }
            SettingId::TextFind => {
                let own = node.and_then(GraphNode::own_text_find);
                let input = SettingInput::Text {
                    value: node.map_or("", GraphNode::text_find).to_owned(),
                    placeholder: ng::settings::TEXT_FIND_PLACEHOLDER.to_string(),
                };
                row(ng::settings::TEXT_FIND.to_string(), own.is_some(), input)
            }
            SettingId::TextReplace => {
                let own = node.and_then(GraphNode::own_text_replace);
                let input = SettingInput::Text {
                    value: node.map_or("", GraphNode::text_replace).to_owned(),
                    placeholder: ng::settings::TEXT_REPLACE_PLACEHOLDER.to_string(),
                };
                row(ng::settings::TEXT_REPLACE_WITH.to_string(), own.is_some(), input)
            }
            SettingId::TextCaseSensitive => {
                let own = node.and_then(GraphNode::own_text_case_sensitive);
                let flag = node.is_some_and(GraphNode::text_case_sensitive);
                row(ng::settings::TEXT_CASE_SENSITIVE.to_string(), own.is_some(), SettingInput::Switch(flag))
            }
            SettingId::TextUseRegex => {
                let own = node.and_then(GraphNode::own_text_use_regex);
                let flag = node.is_some_and(GraphNode::text_use_regex);
                NodeSetting {
                    hint: Some(ng::settings::TEXT_USE_REGEX_HINT.to_string()),
                    ..row(ng::settings::TEXT_USE_REGEX.to_string(), own.is_some(), SettingInput::Switch(flag))
                }
            }
            SettingId::TextMaskWords => {
                let own = node.and_then(GraphNode::own_text_mask_words);
                let input = SettingInput::Text {
                    value: node.map_or("", GraphNode::text_mask_words).to_owned(),
                    placeholder: ng::settings::TEXT_MASK_WORDS_PLACEHOLDER.to_string(),
                };
                row(ng::settings::TEXT_MASK_WORDS.to_string(), own.is_some(), input)
            }
            SettingId::TextMaxChars => {
                let own = node.and_then(GraphNode::own_text_max_chars);
                let n = node.map_or(0, GraphNode::text_max_chars);
                let input = SettingInput::Number { value: n as f64, min: 0.0, max: 2000.0, step: 10.0, decimals: 0 };
                NodeSetting {
                    hint: Some(ng::settings::TEXT_MAX_CHARS_HINT.to_string()),
                    ..row(ng::settings::TEXT_MAX_CHARS.to_string(), own.is_some(), input)
                }
            }
            SettingId::TextTemplate => {
                let own = node.and_then(GraphNode::own_text_template);
                let input = SettingInput::Text {
                    value: node.map_or("{text}", GraphNode::text_template).to_owned(),
                    placeholder: ng::settings::TEXT_TEMPLATE_PLACEHOLDER.to_string(),
                };
                NodeSetting {
                    hint: Some(ng::settings::TEXT_TEMPLATE_HINT.to_string()),
                    ..row(ng::settings::TEXT_TEMPLATE.to_string(), own.is_some(), input)
                }
            }
            SettingId::SplitMaxChars => {
                let own = node.and_then(GraphNode::own_split_max_chars);
                let n = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_SPLIT_MAX_CHARS,
                    GraphNode::split_max_chars,
                );
                let input = SettingInput::Number { value: n as f64, min: 10.0, max: 1000.0, step: 1.0, decimals: 0 };
                NodeSetting {
                    hint: Some(ng::settings::SPLIT_MAX_CHARS_HINT.to_string()),
                    ..row(ng::settings::SPLIT_MAX_CHARS.to_string(), own.is_some(), input)
                }
            }
            SettingId::SplitInterval => {
                let own = node.and_then(GraphNode::own_split_interval_ms);
                let ms = node.map_or(0, GraphNode::split_interval_ms);
                let input = SettingInput::Number { value: ms as f64 / 1000.0, min: 0.0, max: 10.0, step: 0.1, decimals: 1 };
                NodeSetting {
                    hint: Some(ng::settings::SPLIT_INTERVAL_HINT.to_string()),
                    ..row(ng::settings::SPLIT_INTERVAL.to_string(), own.is_some(), input)
                }
            }
            SettingId::PhraseText => {
                let own = node.and_then(GraphNode::own_phrase_text);
                let input = SettingInput::Text {
                    value: node.map_or("", GraphNode::phrase_text).to_owned(),
                    placeholder: ng::settings::PHRASE_TEXT_PLACEHOLDER.to_string(),
                };
                row(ng::settings::PHRASE_TEXT.to_string(), own.is_some(), input)
            }
            SettingId::SleepDelay => {
                let own = node.and_then(GraphNode::own_sleep_delay_ms);
                let ms = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_SLEEP_DELAY_MS,
                    GraphNode::sleep_delay_ms,
                );
                let input = SettingInput::Number { value: ms as f64 / 1000.0, min: 0.0, max: 30.0, step: 0.1, decimals: 1 };
                NodeSetting {
                    hint: Some(ng::settings::SLEEP_DELAY_HINT.to_string()),
                    ..row(ng::settings::SLEEP_DELAY.to_string(), own.is_some(), input)
                }
            }
            SettingId::CounterEvery => {
                let own = node.and_then(GraphNode::own_counter_every);
                let n = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_COUNTER_EVERY,
                    GraphNode::counter_every,
                );
                let input = SettingInput::Number { value: n as f64, min: 1.0, max: 1000.0, step: 1.0, decimals: 0 };
                NodeSetting {
                    hint: Some(ng::settings::COUNTER_EVERY_HINT.to_string()),
                    ..row(ng::settings::COUNTER_EVERY.to_string(), own.is_some(), input)
                }
            }
            SettingId::GateOpen => {
                let own = node.and_then(GraphNode::own_gate_open);
                let open = node.map_or(true, GraphNode::gate_open);
                row(ng::settings::GATE_OPEN.to_string(), own.is_some(), SettingInput::Switch(open))
            }
            SettingId::SwitchMatchBy => {
                let own = node.and_then(GraphNode::own_switch_match_by);
                let value = node.map_or("keyword", GraphNode::switch_match_by).to_owned();
                let options = vec![
                    ("keyword".to_owned(), ng::settings::SWITCH_BY_KEYWORD.to_string()),
                    ("language".to_owned(), ng::settings::SWITCH_BY_LANGUAGE.to_string()),
                    ("speaker".to_owned(), ng::settings::SWITCH_BY_SPEAKER.to_string()),
                ];
                row(ng::settings::SWITCH_MATCH_BY.to_string(), own.is_some(), SettingInput::Choice { value, options })
            }
            SettingId::SwitchPattern => {
                let own = node.and_then(GraphNode::own_switch_pattern);
                let input = SettingInput::Text {
                    value: node.map_or("", GraphNode::switch_pattern).to_owned(),
                    placeholder: ng::settings::SWITCH_PATTERN_PLACEHOLDER.to_string(),
                };
                row(ng::settings::SWITCH_PATTERN.to_string(), own.is_some(), input)
            }
            SettingId::RandomCandidates => {
                let own = node.and_then(GraphNode::own_random_candidates);
                let input = SettingInput::Text {
                    value: node.map_or("", GraphNode::random_candidates).to_owned(),
                    placeholder: ng::settings::RANDOM_CANDIDATES_PLACEHOLDER.to_string(),
                };
                row(ng::settings::RANDOM_CANDIDATES.to_string(), own.is_some(), input)
            }
            SettingId::TriggerHotkey => {
                let own = node.and_then(GraphNode::own_trigger_hotkey);
                let input = SettingInput::Text {
                    value: node.map_or("", GraphNode::trigger_hotkey).to_owned(),
                    placeholder: ng::settings::TRIGGER_HOTKEY_PLACEHOLDER.to_string(),
                };
                row(ng::settings::TRIGGER_HOTKEY.to_string(), own.is_some(), input)
            }
            SettingId::TriggerInterval => {
                let own = node.and_then(GraphNode::own_trigger_interval_ms);
                let ms = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_TRIGGER_INTERVAL_MS,
                    GraphNode::trigger_interval_ms,
                );
                let input = SettingInput::Number { value: ms as f64 / 1000.0, min: 1.0, max: 3600.0, step: 1.0, decimals: 0 };
                NodeSetting {
                    hint: Some(ng::settings::TRIGGER_INTERVAL_HINT.to_string()),
                    ..row(ng::settings::TRIGGER_INTERVAL.to_string(), own.is_some(), input)
                }
            }
            SettingId::AudioThreshold => {
                let own = node.and_then(GraphNode::own_audio_threshold_db);
                let db = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_AUDIO_THRESHOLD_DB,
                    GraphNode::audio_threshold_db,
                );
                let input = SettingInput::Number { value: db as f64, min: -60.0, max: 0.0, step: 1.0, decimals: 0 };
                NodeSetting {
                    hint: Some(ng::settings::AUDIO_THRESHOLD_HINT.to_string()),
                    ..row(ng::settings::AUDIO_THRESHOLD.to_string(), own.is_some(), input)
                }
            }
            SettingId::AudioCooldown => {
                let own = node.and_then(GraphNode::own_audio_cooldown_ms);
                let ms = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_AUDIO_COOLDOWN_MS,
                    GraphNode::audio_cooldown_ms,
                );
                let input = SettingInput::Number { value: ms as f64 / 1000.0, min: 0.1, max: 60.0, step: 0.1, decimals: 1 };
                NodeSetting {
                    hint: Some(ng::settings::AUDIO_COOLDOWN_HINT.to_string()),
                    ..row(ng::settings::AUDIO_COOLDOWN.to_string(), own.is_some(), input)
                }
            }
            SettingId::CaptionDelay => {
                let own = node.and_then(GraphNode::own_caption_delay_ms);
                let ms = node.map_or(
                    astarot_core::controller::messages::plan::node_values::DEFAULT_CAPTION_DELAY_MS,
                    GraphNode::caption_delay_ms,
                );
                let input = SettingInput::Number { value: ms as f64 / 1000.0, min: 0.0, max: 10.0, step: 0.1, decimals: 1 };
                NodeSetting {
                    hint: Some(ng::settings::CAPTION_DELAY_HINT.to_string()),
                    ..row(ng::settings::CAPTION_DELAY.to_string(), own.is_some(), input)
                }
            }
            SettingId::AudioGain => {
                let own = node.and_then(GraphNode::own_audio_gain_db);
                let db = node.map_or(0, GraphNode::audio_gain_db);
                let input = SettingInput::Number { value: db as f64, min: -24.0, max: 24.0, step: 1.0, decimals: 0 };
                NodeSetting {
                    hint: Some(ng::settings::AUDIO_GAIN_HINT.to_string()),
                    ..row(ng::settings::AUDIO_GAIN.to_string(), own.is_some(), input)
                }
            }
            SettingId::AudioDelay => {
                let own = node.and_then(GraphNode::own_audio_delay_ms);
                let ms = node.map_or(0, GraphNode::audio_delay_ms);
                let input = SettingInput::Number { value: ms as f64, min: 0.0, max: 2000.0, step: 10.0, decimals: 0 };
                NodeSetting {
                    hint: Some(ng::settings::AUDIO_DELAY_HINT.to_string()),
                    ..row(ng::settings::AUDIO_DELAY.to_string(), own.is_some(), input)
                }
            }
            SettingId::RegionSource => {
                let own = node.and_then(GraphNode::own_region_source);
                let value = node.map_or("window", GraphNode::screen_region_source).to_owned();
                let options = vec![
                    ("window".to_owned(), ng::settings::REGION_SOURCE_WINDOW.to_string()),
                    ("monitor".to_owned(), ng::settings::REGION_SOURCE_MONITOR.to_string()),
                    ("vr".to_owned(), ng::settings::REGION_SOURCE_VR.to_string()),
                ];
                row(ng::settings::REGION_SOURCE.to_string(), own.is_some(), SettingInput::Choice { value, options })
            }
            SettingId::RegionX => {
                let own = node.and_then(GraphNode::own_region_x);
                let v = node.map_or(0, |n| n.screen_region_permille().0);
                let input = SettingInput::Number { value: v as f64 / 10.0, min: 0.0, max: 99.9, step: 1.0, decimals: 1 };
                row(ng::settings::REGION_X.to_string(), own.is_some(), input)
            }
            SettingId::RegionY => {
                let own = node.and_then(GraphNode::own_region_y);
                let v = node.map_or(0, |n| n.screen_region_permille().1);
                let input = SettingInput::Number { value: v as f64 / 10.0, min: 0.0, max: 99.9, step: 1.0, decimals: 1 };
                row(ng::settings::REGION_Y.to_string(), own.is_some(), input)
            }
            SettingId::RegionW => {
                let own = node.and_then(GraphNode::own_region_w);
                let v = node.map_or(1000, |n| n.screen_region_permille().2);
                let input = SettingInput::Number { value: v as f64 / 10.0, min: 0.1, max: 100.0, step: 1.0, decimals: 1 };
                row(ng::settings::REGION_W.to_string(), own.is_some(), input)
            }
            SettingId::RegionH => {
                let own = node.and_then(GraphNode::own_region_h);
                let v = node.map_or(1000, |n| n.screen_region_permille().3);
                let input = SettingInput::Number { value: v as f64 / 10.0, min: 0.1, max: 100.0, step: 1.0, decimals: 1 };
                row(ng::settings::REGION_H.to_string(), own.is_some(), input)
            }
            SettingId::AppendFile => {
                let own = node.and_then(GraphNode::own_append_file);
                let input = SettingInput::Text {
                    value: node.map_or("astarot-append.txt", GraphNode::append_file).to_owned(),
                    placeholder: ng::settings::APPEND_FILE_PLACEHOLDER.to_string(),
                };
                NodeSetting {
                    hint: Some(ng::settings::APPEND_FILE_HINT.to_string()),
                    ..row(ng::settings::APPEND_FILE.to_string(), own.is_some(), input)
                }
            }
            SettingId::AppendFormat => {
                let own = node.and_then(GraphNode::own_append_format);
                let value = node.map_or("timestamped", GraphNode::append_format).to_owned();
                let options = vec![
                    ("timestamped".into(), ng::settings::APPEND_FORMAT_TIMESTAMPED.to_string()),
                    ("plain".into(), ng::settings::APPEND_FORMAT_PLAIN.to_string()),
                    ("csv".into(), ng::settings::APPEND_FORMAT_CSV.to_string()),
                    ("jsonl".into(), ng::settings::APPEND_FORMAT_JSONL.to_string()),
                ];
                row(
                    ng::settings::APPEND_FORMAT.to_string(),
                    own.is_some(),
                    SettingInput::Choice { value, options },
                )
            }
            SettingId::OscHost => {
                let own = node.and_then(GraphNode::own_osc_host);
                let input = SettingInput::Text {
                    value: node.map_or("127.0.0.1", GraphNode::osc_host).to_owned(),
                    placeholder: ng::settings::OSC_HOST_PLACEHOLDER.to_string(),
                };
                NodeSetting {
                    hint: Some(ng::settings::OSC_HOST_HINT.to_string()),
                    ..row(ng::settings::OSC_HOST.to_string(), own.is_some(), input)
                }
            }
            SettingId::OscPort => {
                let own = node.and_then(GraphNode::own_osc_port);
                let port = node.map_or(9000, GraphNode::osc_port);
                let input = SettingInput::Number { value: f64::from(port), min: 1.0, max: 65535.0, step: 1.0, decimals: 0 };
                row(ng::settings::OSC_PORT.to_string(), own.is_some(), input)
            }
            SettingId::OscAddress => {
                let own = node.and_then(GraphNode::own_osc_address);
                let input = SettingInput::Text {
                    value: node.map_or("/astarot/text", GraphNode::osc_address).to_owned(),
                    placeholder: ng::settings::OSC_ADDRESS_PLACEHOLDER.to_string(),
                };
                row(ng::settings::OSC_ADDRESS.to_string(), own.is_some(), input)
            }
            SettingId::OscValueType => {
                let own = node.and_then(GraphNode::own_osc_value_type);
                let value = node.map_or("string", GraphNode::osc_value_type).to_owned();
                let options = vec![
                    ("string".into(), ng::settings::OSC_VALUE_STRING.to_string()),
                    ("int".into(), ng::settings::OSC_VALUE_INT.to_string()),
                    ("float".into(), ng::settings::OSC_VALUE_FLOAT.to_string()),
                    ("bool".into(), ng::settings::OSC_VALUE_BOOL.to_string()),
                ];
                row(
                    ng::settings::OSC_VALUE_TYPE.to_string(),
                    own.is_some(),
                    SettingInput::Choice { value, options },
                )
            }
        }
    }

    /// Notes which lists the drawn rows show, so that the next frame reads them.
    fn want_lists(&mut self, ui: &mut Ui<'_>, rows: &[NodeSetting]) {
        for row in rows {
            if row.id == SettingId::SpeakerApp {
                self.apps.wanted = true;
                if self.was_ready && !self.apps.asked {
                    ui.request_repaint();
                }
                continue;
            }
            let list = match row.id {
                SettingId::MicDevice => 0,
                SettingId::SpeakerDevice => 1,
                SettingId::OutputDevice => 2,
                _ => continue,
            };
            self.lists[list].wanted = true;
            if self.was_ready && !self.lists[list].asked {
                ui.request_repaint();
            }
        }
    }

    /// Draws the rows of an opened card, in the card's own coordinates, and the way to all settings of
    /// the node. `keyboard` makes the fields stops of Tab.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_on_card(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        meta: &NodeMeta,
        layout: CardSettingsLayout,
        width: f32,
        rows: &[NodeSetting],
        keyboard: bool,
        actions: &mut Vec<InspectorAction>,
    ) -> RowsUse {
        self.want_lists(ui, rows);
        let mut seen = RowsUse::default();
        for row in rows.iter().filter(|row| row.id.on_card()) {
            let mut field = None;
            let ground = card_setting_row(ui, theme, layout, width, &row.label, row.id.card_field(), |ui| {
                let name = format!("{}: {}", meta.title, row.label);
                field = Some(self.field(ui, theme, meta, false, row, &name, keyboard, actions));
            });
            let (response, leave) = field.expect("the field is drawn");
            // A field that takes no change does not see the pointer; the space under it does.
            if response.hovered() || (ground.hovered() && row.disabled) {
                segal_cpui::tooltip(ui, theme, if row.disabled { &ground } else { &response }, self.words(row));
            }
            seen.hovered |= response.hovered() || ground.hovered();
            seen.focused |= response.focused();
            seen.leave |= leave;
        }
        for (name, value) in &meta.values {
            card_value_row(ui, theme, layout, width, name, value);
        }
        let words = ng::settings::ALL.to_string();
        let foot = card_settings_foot(ui, layout, width, &words, &format!("{}: {words}", meta.title), keyboard);
        seen.hovered |= foot.hovered();
        seen.focused |= foot.focused();
        seen.all = foot.clicked();
        // A press on a field makes its card the one that Tab goes through.
        seen.focused |= seen.hovered && ui.input().pressed;
        if seen.focused {
            self.front = Some(meta.id.clone());
        }
        seen
    }

    /// The tooltip of a field on a card: its label, what it holds and what is said about it. The
    /// field cuts long words, and they are too small to read on a graph drawn small.
    fn words(&self, row: &NodeSetting) -> String {
        let shown = match &row.input {
            _ if self.draft.as_ref().is_some_and(|draft| draft.place.id == row.id) => None,
            SettingInput::Switch(_) => None,
            SettingInput::Choice { value, options } => options.iter().find(|(id, _)| id == value).map(|(_, name)| name.clone()),
            SettingInput::Number { value, decimals, .. } => Some(format!("{value:.decimals$}")),
            SettingInput::Text { value, placeholder } => Some(if value.is_empty() { placeholder } else { value }.clone()),
        };
        let whose = (!row.id.is_of_route()).then(|| self.whose(row).to_string());
        [Some(row.label.clone()), shown, self.problem_of(row).or(row.reason.clone()).or(row.hint.clone()), whose]
            .into_iter().flatten().collect::<Vec<_>>().join("\n")
    }

    /// Whose value a row shows, and what a change of it does.
    /// Use the same source in the panel and its accessible descriptions.
    fn with_source(&self, row: &NodeSetting, hint: Option<String>) -> Option<String> {
        if row.id.is_of_route() {
            return hint;
        }
        let source = if row.own {
            ng::settings::SOURCE_NODE
        } else if row.id == SettingId::LanguagePreset && self.plan != 0 {
            ng::settings::SOURCE_WORKFLOW
        } else {
            ng::settings::SOURCE_COMMON
        };
        Some(hint.map_or_else(|| source.to_string(), |hint| format!("{source}\n{hint}")))
    }

    fn whose(&self, row: &NodeSetting) -> astarot_i18n::Key {
        match (row.own, self.plan) {
            (true, _) => ng::settings::OWN,
            (false, 0) => ng::settings::COMMON_OF_DEFAULT,
            (false, _) if row.id == SettingId::LanguagePreset => ng::settings::OF_WORKFLOW,
            (false, _) => ng::settings::COMMON,
        }
    }

    /// What is wrong with a row: what was typed into it, or the value it holds.
    fn problem_of(&self, row: &NodeSetting) -> Option<String> {
        let typed = self.draft.as_ref().filter(|draft| draft.place.id == row.id).and_then(|draft| draft.problem.clone());
        typed.or_else(|| row.problem.clone())
    }

    /// The first problem among a card's rows, for its status line.
    pub(super) fn first_problem(&self, rows: &[NodeSetting]) -> Option<String> {
        rows.iter().find_map(|row| self.problem_of(row))
    }

    /// Draws the rows that no other section of the detail panel has: the settings of the node's own.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_in_panel(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, layout: &InspectorRowLayout<'_>, panel_width: f32, meta: &NodeMeta, rows: &[NodeSetting], unlocked: bool) -> Option<InspectorAction> {
        let speaker_app_mode = meta.kind == "core.speaker"
            && rows.iter().any(|row| {
                row.id == SettingId::SpeakerTargetMode
                    && matches!(&row.input, SettingInput::Choice { value, .. } if value == "app")
            });
        let rows: Vec<NodeSetting> = rows
            .iter()
            .filter(|row| {
                if row.id.is_of_route() {
                    return false;
                }
                if meta.kind == "core.speaker" {
                    if speaker_app_mode {
                        return !matches!(row.id, SettingId::SpeakerAuto | SettingId::SpeakerDevice);
                    }
                    return !matches!(row.id, SettingId::SpeakerApp | SettingId::SpeakerAppExecutable);
                }
                true
            })
            .cloned()
            .collect();
        if rows.is_empty() {
            if matches!(meta.kind.as_str(), "core.tts" | "core.tts.irodori") {
                self.drew.text = true;
                self.drew.typing |= self.language_voices.show(ui, theme, layout, &self.values.voice, &meta.kind, !self.was_ready || !unlocked);
            }
            return None;
        }
        self.drew.panel = true;
        if self.panel.as_ref() != Some(&meta.id) {
            self.panel = Some(meta.id.clone());
            self.read_again();
        }
        self.want_lists(ui, &rows);
        let stacked = layout.stacks_in(panel_width);
        // These rows change the node by its edits, never by an action of the panel.
        let mut actions = Vec::new();
        let mut open = None;
        let translation = meta.kind == "core.translate";
        let any_own = rows.iter().any(|row| row.own);
        let section_title = ng::settings::SECTION.to_string();
        let source_label = if any_own {
            ng::settings::SOURCE_HAS_CUSTOM.to_string()
        } else {
            ng::settings::SOURCE_USING_COMMON.to_string()
        };
        let source_tip = self.whose(&rows[0]).to_string();
        layout.section_with_header(
            ui,
            &section_title,
            |ui| {
                if !translation {
                    ui.row().items_center().gap(4.0).children(|ui| {
                        ui.text(&source_label)
                            .text_size(theme.typography.description)
                            .text_color(theme.palette.secondary_text);
                        crate::resources_page::info(ui, theme, &source_label, &source_tip);
                    });
                }
            },
            |ui| {
            if meta.replaced_by.is_some() {
                segal_cpui::view!(ui, theme, {
                    <col class="w-full py-xs">
                        {
                            let words = if translation { ng::settings::ONE_TRANSLATES } else { ng::settings::ONE_RUNS };
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Warning} message={&words.to_string()} />
                            });
                        }
                    </col>
                });
            }
            let custom_pill = ng::settings::SOURCE_CUSTOM_PILL.to_string();
            for (index, row) in rows.iter().enumerate() {
                if index > 0 {
                    layout.divider(ui);
                }
                // Narrow drawer (Type 7): keep blocking reason inline, move prose hints into `ⓘ`,
                // and mark only overridden rows with a compact Custom pill.
                let reason = row.reason.clone().filter(|_| !row.reads());
                let badge = if row.own {
                    Some(custom_pill.as_str())
                } else {
                    None
                };
                let hint = row.hint.as_deref();
                let instructions = (row.id == SettingId::TranslationInstructions)
                    .then(|| format!("{}\n{}", row.hint.as_deref().unwrap_or_default(), self.whose(row)));
                let mut show = |ui: &mut Ui<'_>| {
                    self.field(ui, theme, meta, true, row, &row.label, true, &mut actions);
                };
                // A switch ends where the other switches of the panel do, and clicking anywhere on
                // an enabled row toggles it.
                if let SettingInput::Switch(on) = row.input {
                    let (switch, row_resp) = layout.clickable_control_row_with_hint(
                        ui,
                        &row.label,
                        badge,
                        hint,
                        reason.as_deref(),
                        !row.disabled,
                        |ui| self.field(ui, theme, meta, true, row, &row.label, true, &mut actions).0,
                    );
                    if !row.disabled && row_resp.clicked() && !switch.clicked() {
                        self.give(ui, meta, row.id, SettingValue::Switch(!on), &mut actions);
                        ui.focus(&switch);
                        ui.request_repaint();
                    }
                } else if let Some(instructions) = instructions {
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full py-xs gap-xs">
                            {
                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full items-center flex-wrap gap-xs">
                                        {
                                            segal_cpui::view!(ui, theme, {
                                                <text>{&row.label}</text>
                                            });
                                            crate::resources_page::info(ui, theme, &row.label, &instructions);
                                            if let Some(source) = badge {
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="text-description text-primary">{source}</text>
                                                });
                                            }
                                            ui.column().w_fill().children(|_| {});
                                            ui.text(ng::settings::INSTRUCTIONS_SAFETY.to_string())
                                                .text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                                        }
                                    </row>
                                });
                                ui.column().w_fill().children(show);
                            }
                        </col>
                    });
                } else if row.id == SettingId::EngineVoice {
                    // The style ends the name of a voice.
                    layout.stacked_row_with_hint(ui, &row.label, badge, hint, reason.as_deref(), |ui| {
                        ui.column().w_fill().children(show);
                    });
                } else {
                    // Two languages and the number of their preset need more than a number does.
                    let wide = if row.id == SettingId::LanguagePreset && !stacked { 1.1 } else { 1.0 };
                    let column = |ui: &mut Ui<'_>| {
                        ui.column().w(layout.control_col_width * wide).children(&mut show);
                    };
                    if stacked {
                        layout.stacked_row_with_hint(ui, &row.label, badge, hint, reason.as_deref(), column);
                    } else {
                        layout.control_row_with_hint(ui, &row.label, badge, hint, reason.as_deref(), column);
                    }
                }
                if let Some(problem) = self.problem_of(row) {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Failed} message={&problem} />
                    });
                }
                if row.id == SettingId::SpeakerApp {
                    let refresh = ng::settings::SPEAKER_APP_REFRESH.to_string();
                    let off = !self.was_ready || self.apps.loading();
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full justify-end py-xs">
                            {
                                if ui.button(&refresh).small().outline().disabled(off).clicked() {
                                    self.apps.asked = false;
                                    self.apps.wanted = true;
                                    ui.request_repaint();
                                }
                            }
                        </row>
                    });
                }
                if row.id == SettingId::EngineVoice {
                    open = self.under_voice(ui, theme, layout, stacked, meta, row);
                }
            }
            if any_own {
                layout.divider(ui);
                let mut follow = false;
                let (hint, back) = if translation {
                    (ng::settings::OWN_PRESET_HINT, ng::settings::USE_WORKFLOW)
                } else {
                    (ng::settings::OWN_VALUES_HINT, ng::settings::USE_COMMON)
                };
                let button = |ui: &mut Ui<'_>| {
                    follow = ui.button(back.to_string()).small().outline().disabled(!unlocked).clicked();
                };
                let (title, hint) = (ng::settings::OWN_VALUES.to_string(), hint.to_string());
                if stacked {
                    layout.stacked_row_with_hint(ui, &title, None, Some(&hint), None, button);
                } else {
                    layout.control_row_with_hint(ui, &title, None, Some(&hint), None, button);
                }
                if follow && unlocked {
                    self.draft = None;
                    self.app_mode_nodes.remove(&meta.id);
                    self.edits.push(NodeEdit { plan: self.plan, node: meta.id.clone(), value: None });
                    ui.request_repaint();
                }
            }
        });
        if rows.iter().any(|row| matches!(row.id, SettingId::Voice | SettingId::EngineVoice)) {
            self.drew.text = true;
            self.drew.typing |= self.language_voices.show(ui, theme, layout, &self.values.voice, &meta.kind, !self.was_ready || !unlocked);
        }
        open
    }

    /// What stands under the choice of an engine's voice: what the voice asks of its user, the way to
    /// what in-app VOICEVOX lacks, and the check of an installed engine. Its voices are listed by
    /// that check alone, as on the page of text to speech.
    fn under_voice(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, layout: &InspectorRowLayout<'_>, stacked: bool, meta: &NodeMeta, row: &NodeSetting) -> Option<InspectorAction> {
        let engine = voices_of(&meta.kind)?;
        let Some(installed) = tts_page::installed_engine(engine) else {
            if !self.voices_read && self.was_ready {
                self.voices_read = true;
                self.ask_voices = Some((engine, String::new()));
                ui.request_repaint();
            }
            let answer = self.voices_answer(engine);
            let missing = engine_voices::in_app_missing(answer).is_some();
            let SettingInput::Choice { value, .. } = &row.input else { return None };
            let mut link = None;
            if let Some(voice) = engine_voices::listed(engine_voices::voices(answer), value) {
                let converted = self.values.voice.get("conversion").and_then(Value::as_str) == Some("on");
                segal_cpui::view!(ui, theme, {
                    <col class="w-full py-xs">
                        {
                            link = engine_voices::show_terms(ui, theme, voice, converted, TermsButton::RowEnd { under: stacked }, |ui, credit| credit_hint(ui, theme, credit), &mut |_| ());
                        }
                    </col>
                });
            }
            self.link = link.or(self.link.take());
            let way = InspectorAction::OpenCommonSettingsPage(PageId::Tts);
            let label = super::idle::way_label(&way).filter(|_| missing)?;
            return text_link(ui, theme, &label, None).clicked().then_some(way);
        };
        let url = self.address_of(engine);
        if let Some(credit) = engine_voices::engine_credit(engine) {
            ui.text(credit).w_fill().my(theme.spacing.xsmall).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
        }
        layout.divider(ui);
        let (tone, words) = engine_voices::installed_readout(installed, self.voices_answer(engine), false);
        let again = voice_ui::engine::RECHECK.to_string();
        let spoken = [installed.name, again.as_str()].join(": ");
        let off = !self.was_ready || self.voices.is_pending();
        let connected = (tone == ReadoutTone::Active).then_some(words);
        if layout.action_row(ui, "check-engine", installed.name, connected.as_deref(), &again, Some(&spoken), false, off).clicked() {
            self.ask_voices = Some((engine, url));
            ui.request_repaint();
        }
        None
    }

    /// Draws the field of a row and takes what the user does with it. Answers its response, and
    /// whether Escape was pressed in it with nothing to drop.
    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        meta: &NodeMeta,
        panel: bool,
        row: &NodeSetting,
        name: &str,
        keyboard: bool,
        actions: &mut Vec<InspectorAction>,
    ) -> (Response, bool) {
        let place = Place { node: meta.id.clone(), id: row.id, panel };
        self.drew.text |= matches!(row.input, SettingInput::Number { .. } | SettingInput::Text { .. });
        let told = self.problem_of(row).or_else(|| row.reason.clone()).or_else(|| row.hint.clone());
        let told = if panel { self.with_source(row, told) } else { told };
        let mut response = None;
        let mut changed = None;
        ui.key(("node-setting", place.node.as_str(), row.id as u8, place.panel), |ui| {
            let drafted = self.draft.as_ref().filter(|draft| draft.place == place).map(|draft| draft.value.clone());
            match &row.input {
                SettingInput::Switch(on) => {
                    let mut on = *on;
                    let options = SwitchOptions {
                        disabled: row.disabled, name: Some(name), description: told.as_deref(), at_row_end: true, skip_tab: !keyboard,
                    };
                    let switch = if panel {
                        scaled_switch(ui, theme, &mut on, "", options)
                    } else {
                        let mut switch = None;
                        // A switch without words keeps their gap after its track: moved by it, the
                        // track ends where the other fields do.
                        ui.row().w_fill().h_fill().justify_end().items_center().translate(8.0, 0.0).children(|ui| {
                            switch = Some(scaled_switch(ui, theme, &mut on, "", options));
                        });
                        switch.expect("the switch is drawn")
                    };
                    if switch.changed() {
                        changed = Some(SettingValue::Switch(on));
                    }
                    response = Some(switch);
                }
                SettingInput::Choice { value, options } => {
                    let mut chosen = value.clone();
                    let reads = row.reads().then(|| work_of(Some(feedback::LOADING))).flatten();
                    response = Some(working_field(ui, theme, reads.as_ref(), |ui| {
                        let mut select = ui.select(&mut chosen, options).small().w_fill().disabled(row.disabled).tab_stop(keyboard).aria_label(name);
                        if let Some(told) = &told {
                            select = select.aria_description(told);
                        }
                        select.response()
                    }));
                    if chosen != *value {
                        changed = Some(SettingValue::Choice(chosen));
                    }
                }
                SettingInput::Number { value, min, max, step, decimals } => {
                    let mut number = match drafted {
                        Some(SettingValue::Number(number)) => number,
                        _ => *value,
                    };
                    let mut show = |ui: &mut Ui<'_>| {
                        let mut input = ui.number_input(&mut number, *min..=*max).step(*step).decimals(*decimals).steppers_around()
                            .small().w_fill().disabled(row.disabled).tab_stop(keyboard).aria_label(name);
                        if row.id == SettingId::RvcPitch {
                            input = input.suffix(ng::settings::SEMITONES.to_string());
                        }
                        if let Some(told) = &told {
                            input = input.aria_description(told);
                        }
                        input.response()
                    };
                    let input = show(ui);
                    if input.changed() {
                        self.draft = Some(Draft { place: place.clone(), value: SettingValue::Number(number), at: ui.elapsed(), problem: None });
                    }
                    response = Some(input);
                }
                SettingInput::Text { value, placeholder } => {
                    let mut text = match drafted {
                        Some(SettingValue::Text(text)) => text,
                        _ => value.clone(),
                    };
                    let mut input = ui.text_input(&mut text).small().w_fill().placeholder(placeholder).disabled(row.disabled).tab_stop(keyboard).aria_label(name);
                    if let Some(told) = &told {
                        input = input.aria_description(told);
                    }
                    let input = input.response();
                    if input.changed() {
                        self.draft = Some(Draft { place: place.clone(), value: SettingValue::Text(text), at: ui.elapsed(), problem: None });
                    }
                    response = Some(input);
                }
            }
        });
        let response = response.expect("the field is drawn");
        if panel && row.id == SettingId::LanguagePreset {
            segal_cpui::tooltip(ui, theme, &response, self.words(row));
        }
        if let Some(value) = changed.filter(|_| !row.disabled) {
            self.give(ui, meta, row.id, value, actions);
        }
        let leave = self.take_keys(ui, &place, row, &response);
        self.finish_draft(ui, meta, &place, row, &response, actions);
        (response, leave)
    }

    /// The keyboard in a field: Escape drops what was typed, and the field shows the saved value.
    /// Enter in a number field shows the number that was taken.
    fn take_keys(&mut self, ui: &mut Ui<'_>, place: &Place, row: &NodeSetting, response: &Response) -> bool {
        if self.refocus.as_ref() == Some(place) {
            self.refocus = None;
            ui.focus(response);
        }
        // CPUI takes the keyboard out of a text field on Escape, in the same frame.
        if !response.focused() && !response.lost_focus() {
            return false;
        }
        self.drew.typing |= matches!(row.input, SettingInput::Number { .. } | SettingInput::Text { .. });
        if !ui.input().preedit.is_empty() {
            return false;
        }
        if response.submitted() && matches!(row.input, SettingInput::Number { .. }) {
            // What was typed can be no number, or one out of range: the field shows the one it holds.
            self.focus_again(ui, place);
        }
        let drafted = self.draft.as_ref().is_some_and(|draft| draft.place == *place);
        if (drafted || !place.panel) && ui.key_pressed(Key::Escape) {
            ui.take_key(Key::Escape);
            if drafted {
                self.draft = None;
                self.focus_again(ui, place);
                return false;
            }
            return true;
        }
        false
    }

    /// Takes the keyboard out of a field and gives it back in the next frame: a number field shows
    /// a value given to it only once the keyboard has left it.
    fn focus_again(&mut self, ui: &mut Ui<'_>, place: &Place) {
        ui.clear_focus();
        self.refocus = Some(place.clone());
        ui.request_repaint();
    }

    /// Takes what a field holds once the user is done with it: Enter, leaving the field, or a
    /// number that rests. A refused text stays in the field with the reason.
    fn finish_draft(&mut self, ui: &mut Ui<'_>, meta: &NodeMeta, place: &Place, row: &NodeSetting, response: &Response, actions: &mut Vec<InspectorAction>) {
        let Some(draft) = self.draft.as_mut().filter(|draft| draft.place == *place) else {
            return;
        };
        self.drew.draft = true;
        if row.disabled {
            self.draft = None;
            return;
        }
        let composing = !ui.input().preedit.is_empty();
        let left = !response.focused() && !ui.input().down;
        match draft.value.clone() {
            SettingValue::Number(number) => {
                let rested = ui.elapsed().saturating_sub(draft.at);
                if !(left || response.submitted() || (rested >= NUMBER_RESTS && !ui.input().down)) {
                    ui.request_repaint_after(NUMBER_RESTS.saturating_sub(rested).max(Duration::from_millis(16)));
                    return;
                }
                self.draft = None;
                if !matches!(row.input, SettingInput::Number { value, .. } if value == number) {
                    self.give(ui, meta, row.id, SettingValue::Number(number), actions);
                }
            }
            SettingValue::Text(typed) => {
                if composing || !(left || response.submitted()) || draft.problem.is_some() {
                    return;
                }
                if row.id == SettingId::TranslationInstructions {
                    let count = typed.chars().count();
                    if count > schema::LLM_INSTRUCTIONS_MAX_CHARS {
                        draft.problem = Some(tr!(instructions_text::errors::INVALID, count = count).to_string());
                    } else if typed.chars().any(char::is_control) {
                        draft.problem = Some(feedback::INSTRUCTIONS_CONTROL_CHARACTERS.to_string());
                    } else {
                        self.draft = None;
                        if !matches!(&row.input, SettingInput::Text { value, .. } if *value == typed) {
                            self.give(ui, meta, row.id, SettingValue::Text(typed), actions);
                        }
                    }
                } else if row.id == SettingId::SpeakerAppExecutable {
                    if !speaker_app_input_valid(&typed) {
                        draft.problem = Some(ng::settings::SPEAKER_APP_INVALID.to_string());
                    } else {
                        self.draft = None;
                        let trimmed = typed.trim().to_owned();
                        if !matches!(&row.input, SettingInput::Text { value, .. } if *value == trimmed) {
                            self.give(ui, meta, row.id, SettingValue::Text(trimmed), actions);
                        }
                    }
                } else if matches!(
                    row.id,
                    SettingId::TextFind
                        | SettingId::TextReplace
                        | SettingId::TextMaskWords
                        | SettingId::TextTemplate
                        | SettingId::PhraseText
                        | SettingId::SwitchPattern
                        | SettingId::RandomCandidates
                        | SettingId::TriggerHotkey
                        | SettingId::AppendFile
                        | SettingId::OscHost
                        | SettingId::OscAddress
                ) {
                    if typed.chars().any(|c| c.is_control() && c != '\n') {
                        draft.problem = Some(feedback::INSTRUCTIONS_CONTROL_CHARACTERS.to_string());
                    } else {
                        self.draft = None;
                        if !matches!(&row.input, SettingInput::Text { value, .. } if *value == typed) {
                            self.give(ui, meta, row.id, SettingValue::Text(typed), actions);
                        }
                    }
                } else {
                    match tts_page::voice_to_save(&typed) {
                        None => draft.problem = Some(tts_text::VOICE_INVALID.to_string()),
                        Some(name) => {
                            self.draft = None;
                            if !matches!(&row.input, SettingInput::Text { value, .. } if *value == tts_page::voice_shown(&name)) {
                                self.give(ui, meta, row.id, SettingValue::Text(name), actions);
                            }
                        }
                    }
                }
            }
            SettingValue::Switch(_) | SettingValue::Choice(_) => self.draft = None,
        }
    }

    /// Gives a value to a setting: a route's by the panel's action, the node's own by an edit of it.
    fn give(&mut self, ui: &mut Ui<'_>, meta: &NodeMeta, id: SettingId, value: SettingValue, actions: &mut Vec<InspectorAction>) {
        match (id, value) {
            (SettingId::Translate, SettingValue::Switch(translate)) => {
                actions.extend(meta.route_id.map(|route| InspectorAction::SetRouteTranslate { route, translate }));
            }
            (SettingId::SpeakerTargetMode, SettingValue::Choice(mode)) => {
                if mode == "app" {
                    self.app_mode_nodes.insert(meta.id.clone());
                    self.apps.wanted = true;
                    self.apps.asked = false;
                } else {
                    self.app_mode_nodes.remove(&meta.id);
                    self.edits.push(NodeEdit {
                        plan: self.plan,
                        node: meta.id.clone(),
                        value: Some(NodeValue::SpeakerApp(None)),
                    });
                }
            }
            (id, value) => {
                if let Some(value) = self.node_value(id, value) {
                    if matches!(value, NodeValue::SpeakerApp(Some(_))) {
                        self.app_mode_nodes.insert(meta.id.clone());
                    }
                    self.edits.push(NodeEdit { plan: self.plan, node: meta.id.clone(), value: Some(value) });
                }
            }
        }
        ui.request_repaint();
    }
}

fn speaker_app_options(answer: &Value) -> Vec<(String, String)> {
    let Some(items) = answer.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let executable = item.get("executable")?.as_str()?.trim();
            if executable.is_empty() {
                return None;
            }
            let label = item
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(executable);
            Some((executable.to_owned(), label.to_owned()))
        })
        .collect()
}

fn speaker_app_input_valid(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    !trimmed.contains(['/', '\\']) && SpeakerApp::new(trimmed, "").is_some()
}

/// The mark beside a credit, whose tooltip says where the credit has to be written.
fn credit_hint(ui: &mut Ui<'_>, theme: &SegalTheme, credit: &str) {
    let hint = [tr!(voicevox_text::CREDIT_HINT, credit = credit).to_string(), voicevox_text::READING_TERMS.to_string()].join("\n");
    super::log_times::info_mark(ui, theme, theme.typography.body.round(), &ng::settings::CREDIT_HINT.to_string(), &hint);
}

#[cfg(test)]
mod tests {
    use super::super::search::build_node_catalog;
    use super::*;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Environment, Platform};
    use serde_json::json;

    fn config() -> (tempfile::TempDir, std::sync::Arc<Config>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let env = Environment {
            version: "0.10.0-test".into(),
            state_dir: path.clone(),
            app_dir: path.clone(),
            data_dir: path,
            platform: Platform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, MemoryStore::new());
        (dir, config)
    }

    /// The default workflow's nodes over the common settings.
    struct Shown {
        settings: NodeSettings,
        project: Project,
        catalog: Vec<NodeMeta>,
        _dir: tempfile::TempDir,
    }

    impl Shown {
        fn new() -> Self {
            let (_dir, config) = config();
            let project = Project::from_config(&config);
            let mut settings = NodeSettings::default();
            settings.frame(&config, None);
            Self { settings, catalog: build_node_catalog(&project), project, _dir }
        }

        fn meta(&self, kind: &str) -> NodeMeta {
            let mut meta = self.catalog[0].clone();
            meta.route_id = None;
            kind.clone_into(&mut meta.kind);
            self.catalog.iter().find(|node| node.kind == kind).cloned().unwrap_or(meta)
        }

        fn row(&self, kind: &str, id: SettingId, can_edit: bool, unlocked: bool) -> NodeSetting {
            let rows = self.settings.of(&self.meta(kind), &self.project, can_edit, unlocked);
            rows.into_iter().find(|row| row.id == id).unwrap_or_else(|| panic!("{kind} has no {id:?}"))
        }
    }

    impl Shown {
        fn own(&mut self, node: &str, value: NodeValue) {
            assert!(self.project.graph.nodes.iter_mut().find(|n| n.id == node).unwrap().set_own(&value), "{node} {value:?}");
        }
    }

    fn device(name: &str, auto: bool) -> Saved {
        Saved { host: "PipeWire".into(), name: name.into(), id: format!("pipewire:{name}"), auto }
    }

    /// A draft of the pitch or the voice on the card of `node`.
    fn draft(node: &str, id: SettingId, value: SettingValue) -> Option<Draft> {
        Some(Draft { place: Place { node: node.into(), id, panel: false }, value, at: Duration::ZERO, problem: None })
    }

    #[test]
    fn the_panel_puts_a_control_under_its_words_once_large_text_leaves_no_room_beside_it() {
        let stacks = |percent: i64, width: f32| {
            InspectorRowLayout::new(&SegalTheme::lilac().with_ui_scaling(percent), false).stacks_in(width)
        };
        let side = super::super::OVERLAY_RIGHT_WIDTH;
        assert_eq!([100, 125, 150, 200].map(|percent| stacks(percent, side)), [false, true, true, true]);
        assert!(!stacks(200, 700.0), "the panel at the bottom has the room");
    }

    #[test]
    fn a_node_has_the_settings_of_its_kind_and_one_with_terms_or_consent_has_none() {
        use SettingId::*;
        let mut shown = Shown::new();
        let ids = |shown: &Shown, kind: &str| shown.settings.ids(&shown.meta(kind)).to_vec();
        assert_eq!(ids(&shown, "core.mic"), [MicAuto, MicDevice]);
        assert_eq!(
            ids(&shown, "core.speaker"),
            [SpeakerTargetMode, SpeakerAuto, SpeakerDevice, SpeakerApp, SpeakerAppExecutable]
        );
        assert!(
            !SpeakerTargetMode.on_card() && !SpeakerApp.on_card() && !SpeakerAppExecutable.on_card(),
            "per-app speaker controls live in the detail panel"
        );
        assert_eq!(ids(&shown, "core.translate"), [LanguagePreset, TranslationInstructions]);
        assert!(!TranslationInstructions.on_card(), "custom instructions live in the detail panel");
        assert_eq!(ids(&shown, "core.rvc"), [RvcPitch, RvcBlend, RvcProtect, RvcFilterRadius, RvcRmsMixRate]);
        assert_eq!(ids(&shown, "core.output"), [OutputDevice]);
        // Whatever engine the common settings use.
        for engine in ["speechcpp", "voicevox"] {
            shown.settings.values.voice["japanese_engine"] = json!(engine);
            assert_eq!(ids(&shown, "core.tts.speechcpp"), [Voice]);
            assert_eq!(ids(&shown, "core.tts.voicevox_app"), [SettingId::EngineVoice]);
            assert_eq!(ids(&shown, "core.tts.voicevox_core"), [SettingId::EngineVoice]);
        }
        for kind in ["core.asr.speechcpp", "core.asr.groq", "core.chatbox", "core.caption", "core.file.wav", "core.talk_ai", "core.plugin", "core.chat", "core.ocr"] {
            assert_eq!(ids(&shown, kind), [], "{kind}");
        }
        // A legacy single-route translation still carries its route's Translate switch.
        let mut single_route = shown.meta("core.translate");
        single_route.route_id = Some("mic_chatbox");
        assert_eq!(shown.settings.ids(&single_route), [Translate, LanguagePreset, TranslationInstructions]);
    }

    #[test]
    fn a_setting_that_takes_no_change_now_says_why() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        let mut single_route = shown.meta("core.translate");
        single_route.route_id = Some("mic_chatbox");
        let row = shown
            .settings
            .of(&single_route, &shown.project, false, true)
            .into_iter()
            .find(|row| row.id == SettingId::Translate)
            .unwrap();
        assert_eq!((row.disabled, row.reason), (true, Some(ng::settings::READ_ONLY.to_string())));
        let editable = shown
            .settings
            .of(&single_route, &shown.project, true, true)
            .into_iter()
            .find(|row| row.id == SettingId::Translate)
            .unwrap();
        assert!(!editable.disabled);
        // The node's own settings can be changed in the default workflow too: a copy takes them.
        for (kind, id) in [("core.translate", SettingId::LanguagePreset), ("core.rvc", SettingId::RvcPitch), ("core.rvc", SettingId::RvcBlend)] {
            assert!(!shown.row(kind, id, false, true).disabled);
            assert!(shown.row(kind, id, true, false).disabled, "not while the workflows are busy");
        }
        shown.settings.values.outputs = Some(vec![("a".into(), "A".into())]);
        assert!(!shown.row("core.output", SettingId::OutputDevice, false, true).disabled);
        shown.settings.values.voice["routing"] = json!("managed");
        let row = shown.row("core.output", SettingId::OutputDevice, true, true);
        assert_eq!((row.disabled, row.reason), (true, Some(ng::settings::MANAGED.to_string())));
        // A list that is not here yet takes no choice. The switch over it does.
        let row = shown.row("core.mic", SettingId::MicDevice, true, true);
        assert_eq!((row.disabled, row.reason), (true, Some(feedback::LOADING.to_string())));
        assert!(!shown.row("core.mic", SettingId::MicAuto, true, true).disabled);
    }

    /// Two voices as the core answers them, the first with terms of its own.
    fn answer(engine: &str) -> Value {
        json!({ "engine": engine, "connected": true, "version": "1", "error_code": null, "voices": [
            { "id": "10", "speaker": "雨晴はう", "style": "ノーマル", "credit": "VOICEVOX:雨晴はう", "terms": "https://amehau.com/?page_id=225", "restrictions": ["no_voice_conversion"] },
            { "id": "3", "speaker": "ずんだもん", "style": "ノーマル", "credit": "VOICEVOX:ずんだもん", "terms": "https://zunko.jp/con_ongen_kiyaku.html", "restrictions": [] },
        ] })
    }

    #[test]
    fn a_node_chooses_among_the_voices_of_its_own_engine() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        let (app, core) = ("core.tts.voicevox_app", "core.tts.voicevox_core");
        let voice = |shown: &Shown, kind: &str| {
            let row = shown.row(kind, SettingId::EngineVoice, true, true);
            let SettingInput::Choice { value, options } = row.input else { panic!("a choice") };
            (value, options.into_iter().map(|(id, _)| id).collect::<Vec<_>>(), row.disabled, row.reason)
        };
        // An installed engine lists its voices once the user checks it, and in-app VOICEVOX by itself.
        assert_eq!(voice(&shown, app), (String::new(), vec![String::new()], true, Some(tts_text::CHECK_ON_REQUEST.to_string())));
        assert_eq!(voice(&shown, core).3, Some(feedback::LOADING.to_string()));
        shown.settings.voices.set_for_test("voicevox", "http://127.0.0.1:50021", answer("voicevox"));
        assert_eq!(voice(&shown, app), (String::new(), vec!["".into(), "10".into(), "3".into()], false, None));
        assert_eq!(voice(&shown, core).1, [""], "never the voices of another engine");

        // The one last chosen for the engine shows until the node holds its own.
        shown.settings.values.voices = std::mem::take(&mut shown.settings.values.voices)
            .with("voicevox", EngineVoice { id: "8".into(), speaker: "春日部つむぎ".into(), style: "ノーマル".into() });
        assert_eq!(voice(&shown, app), ("8".into(), vec!["8".into(), "10".into(), "3".into()], false, None));
        let taken = shown.settings.node_value(SettingId::EngineVoice, SettingValue::Choice("3".into()));
        let zundamon = EngineVoice { id: "3".into(), speaker: "ずんだもん".into(), style: "ノーマル".into() };
        assert_eq!(taken, Some(NodeValue::EngineVoice(zundamon)));
        assert_eq!(shown.settings.node_value(SettingId::EngineVoice, SettingValue::Choice("99".into())), None);

        // The engine gave its voices other ids: the names find the voice that is read with, and the
        // voice that has the id now is another choice.
        let mut moved = answer("voicevox");
        (moved["voices"][0]["id"], moved["voices"][1]["id"]) = (json!("3"), json!("7"));
        let saved = |shown: &mut Shown, speaker: &str| {
            let voice = EngineVoice { id: "3".into(), speaker: speaker.into(), style: "ノーマル".into() };
            shown.settings.values.voices = std::mem::take(&mut shown.settings.values.voices).with("voicevox", voice);
        };
        shown.settings.voices.set_for_test("voicevox", "http://127.0.0.1:50021", moved);
        saved(&mut shown, "ずんだもん");
        assert_eq!(voice(&shown, app), ("7".into(), vec!["3".into(), "7".into()], false, None));
        saved(&mut shown, "春日部つむぎ");
        let (value, options, ..) = voice(&shown, app);
        assert!(value != "3" && options == [value.as_str(), "3", "7"], "{value} {options:?}");

        // In-app VOICEVOX reads by the id alone, and so do its credit and its terms.
        shown.settings.voices.set_for_test("voicevox_core", "", answer("voicevox_core"));
        let renamed = EngineVoice { id: "10".into(), speaker: "ずんだもん".into(), style: "ノーマル".into() };
        shown.settings.values.voices = std::mem::take(&mut shown.settings.values.voices).with("voicevox_core", renamed);
        assert_eq!(voice(&shown, core).0, "10");
        shown.settings.values.voices = Default::default();
        shown.settings.voices.set_for_test("voicevox", "http://127.0.0.1:50021", answer("voicevox"));

        // After a change of the address the voices of the address before are not offered.
        shown.settings.values.voice["voicevox_url"] = json!("http://127.0.0.1:50099");
        assert!(voice(&shown, app).2);
        let said = |shown: &mut Shown, kind: &str, answer: Value| {
            let (engine, url) = if kind == core { ("voicevox_core", "") } else { ("voicevox", "http://127.0.0.1:50099") };
            shown.settings.voices.set_for_test(engine, url, answer);
            voice(shown, kind).3
        };
        let gone = json!({ "engine": "voicevox", "connected": false, "error_code": "tts_engine_not_ready", "voices": [] });
        assert_eq!(said(&mut shown, app, gone), Some(voice_ui::engine::NOT_CONNECTED.to_string()));
        let empty = json!({ "engine": "voicevox", "connected": true, "error_code": null, "voices": [] });
        assert_eq!(said(&mut shown, app, empty), Some(voice_ui::engine::NO_VOICES.to_string()));
        // In-app VOICEVOX lists the voices of its packs before its runtime is set up.
        let mut unready = answer("voicevox_core");
        unready["error_code"] = json!("voicevox_runtime_missing");
        assert_eq!(said(&mut shown, core, unready), Some(ng::settings::VOICEVOX_RUNTIME_MISSING.to_string()));
        assert!(!voice(&shown, core).2, "a voice can be chosen before that");
    }

    #[test]
    fn the_card_says_the_voice_and_the_panel_alone_changes_it() {
        let shown = Shown::new();
        let meta = shown.meta("core.tts.voicevox_app");
        assert_eq!(shown.settings.ids(&meta), [SettingId::EngineVoice]);
        assert_eq!(shown.settings.fields(&meta).len(), meta.values.len(), "its credit and its terms have no room on the card");
        assert!(shown.settings.fields(&shown.meta("core.tts.speechcpp")).contains(&CardField::Words));
    }

    #[test]
    fn a_translation_shows_the_preset_of_its_workflow_until_it_holds_its_own() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        shown.settings.show_plan(1);
        shown.project.tab = "3".into();
        let of = |shown: &Shown| {
            let row = shown.row("core.translate", SettingId::LanguagePreset, true, true);
            let SettingInput::Choice { value, options } = &row.input else { panic!("a choice") };
            assert_eq!(options.iter().map(|(tab, _)| tab.as_str()).collect::<Vec<_>>(), TABS);
            (value.clone(), row.own, shown.settings.whose(&row))
        };
        assert_eq!(of(&shown), ("3".into(), false, ng::settings::OF_WORKFLOW));
        let node = shown.meta("core.translate").id;
        shown.own(&node, shown.settings.node_value(SettingId::LanguagePreset, SettingValue::Choice("2".into())).unwrap());
        assert_eq!(of(&shown), ("2".into(), true, ng::settings::OWN));
        // The workflow's preset moves the others.
        shown.project.tab = "1".into();
        assert_eq!(of(&shown).0, "2");
        // The default workflow is the common settings themselves.
        shown.settings.show_plan(0);
        let common = shown.catalog.iter().find(|meta| meta.kind == "core.translate" && meta.id != node).unwrap();
        let rows = shown.settings.of(common, &shown.project, false, true);
        let preset_row = rows.iter().find(|row| row.id == SettingId::LanguagePreset).unwrap();
        assert_eq!(shown.settings.whose(preset_row), ng::settings::COMMON_OF_DEFAULT);
    }

    #[test]
    fn a_blend_without_an_index_is_told_on_its_own_row() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        let problem = |shown: &Shown, id| shown.row("core.rvc", id, true, true).problem;
        assert_eq!(problem(&shown, SettingId::RvcBlend), None);
        shown.own("rvc.self", NodeValue::IndexRate(0.5));
        assert_eq!(problem(&shown, SettingId::RvcBlend), Some(voice_ui::RVC_INDEX_REQUIRED.to_string()));
        assert_eq!(problem(&shown, SettingId::RvcPitch), None);
        shown.settings.values.direct["rvc_index"] = json!("/a.index");
        assert_eq!(problem(&shown, SettingId::RvcBlend), None);
    }

    #[test]
    fn a_row_shows_the_common_setting_until_the_node_holds_its_own() {
        let mut shown = Shown::new();
        shown.settings.values.direct["rvc_pitch"] = json!(4);
        shown.settings.values.voice["japanese_voice"] = json!("ryan");
        shown.settings.values.voice["output_device"] = json!("a");
        shown.settings.values.outputs = Some(vec![("a".into(), "A".into()), ("b".into(), "B".into())]);
        let number = |value: f64| SettingInput::Number { value, min: -24.0, max: 24.0, step: 1.0, decimals: 0 };
        let of = |shown: &Shown, kind: &str, id| { let row = shown.row(kind, id, true, true); (row.input, row.own) };
        let voice = |value: &str| SettingInput::Text { value: value.into(), placeholder: voice_ui::VOICE_NONE.to_string() };
        assert_eq!(of(&shown, "core.rvc", SettingId::RvcPitch), (number(4.0), false));
        assert_eq!(of(&shown, "core.tts.speechcpp", SettingId::Voice), (voice("ryan"), false));
        let options = vec![("a".to_owned(), "A".to_owned()), ("b".to_owned(), "B".to_owned())];
        assert_eq!(of(&shown, "core.output", SettingId::OutputDevice), (SettingInput::Choice { value: "a".into(), options: options.clone() }, false));

        shown.own("rvc.self", NodeValue::Pitch(-3));
        shown.own("tts.self", NodeValue::Voice("none".into()));
        shown.own("out.audio", NodeValue::Output { id: "b".into(), name: "B".into() });
        assert_eq!(of(&shown, "core.rvc", SettingId::RvcPitch), (number(-3.0), true));
        assert!(!shown.row("core.rvc", SettingId::RvcBlend, true, true).own, "each setting is the node's own by itself");
        assert_eq!(of(&shown, "core.tts.speechcpp", SettingId::Voice), (voice(""), true));
        assert_eq!(of(&shown, "core.output", SettingId::OutputDevice), (SettingInput::Choice { value: "b".into(), options: options.clone() }, true));
        // A device that is gone keeps the name it had.
        shown.own("out.audio", NodeValue::Output { id: "c".into(), name: "Desk".into() });
        let SettingInput::Choice { value, options } = shown.row("core.output", SettingId::OutputDevice, true, true).input else { panic!("a choice") };
        assert_eq!((value.as_str(), options.last().unwrap().1.as_str()), ("c", format!("Desk · {}", voice_text::DISCONNECTED).as_str()));
        // With none chosen the field asks for one.
        shown.own("out.audio", NodeValue::Output { id: String::new(), name: String::new() });
        let SettingInput::Choice { options, .. } = shown.row("core.output", SettingId::OutputDevice, true, true).input else { panic!("a choice") };
        assert_eq!(options[0], (String::new(), voice_text::SELECT_OUTPUT.to_string()));
    }

    #[test]
    fn the_device_of_a_microphone_is_the_nodes_and_its_switch_keeps_the_one_in_use() {
        let mut shown = Shown::new();
        shown.settings.values.mic = CommonCapture {
            saved: device("desk", true),
            listed: ["desk", "headset"].map(|name| (format!("pipewire:{name}"), name.to_owned())).into(),
            asked: true,
            ..Default::default()
        };
        let auto = |shown: &Shown| { let row = shown.row("core.mic", SettingId::MicAuto, true, true); (row.input == SettingInput::Switch(true), row.own) };
        let chosen = |shown: &Shown| {
            let row = shown.row("core.mic", SettingId::MicDevice, true, true);
            let SettingInput::Choice { value, options } = row.input else { panic!("a choice") };
            let name = options.into_iter().find(|(id, _)| *id == value).unwrap().1;
            (name, row.disabled, row.reason)
        };
        let manual = Some(feedback::MANUAL_DEVICE.to_string());
        assert_eq!((auto(&shown), chosen(&shown)), ((true, false), ("desk".into(), true, manual.clone())));
        // Turned off, the device stays the one that was in use.
        let off = shown.settings.node_value(SettingId::MicAuto, SettingValue::Switch(false)).unwrap();
        assert_eq!(off, NodeValue::Capture(device("desk", false)));
        shown.own("in.mic", off);
        assert_eq!((auto(&shown), chosen(&shown)), ((false, true), ("desk".into(), false, None)));
        let other = shown.settings.node_value(SettingId::MicDevice, SettingValue::Choice("pipewire:headset".into())).unwrap();
        assert_eq!(other, NodeValue::Capture(device("headset", false)));
        assert_eq!(shown.settings.node_value(SettingId::MicDevice, SettingValue::Choice("pipewire:gone".into())), None);
        // The node follows the default beside a device chosen in the common settings: which one it
        // is, those do not know.
        shown.own("in.mic", NodeValue::Capture(Saved { auto: true, ..Saved::default() }));
        shown.settings.values.mic.saved.auto = false;
        assert_eq!((auto(&shown), chosen(&shown)), ((true, true), (ng::stage2::SUMMARY_AUTO_DEVICE.to_string(), true, manual)));
        // A device of another host is not in the list, and is not said to be gone for it.
        shown.own("in.mic", NodeValue::Capture(Saved { host: "ALSA".into(), ..device("line", false) }));
        assert_eq!(chosen(&shown), ("line".into(), false, None));
        shown.own("in.mic", NodeValue::Capture(device("line", false)));
        assert_eq!(chosen(&shown), (format!("line · {}", feedback::DISCONNECTED), false, Some(device_text::mic_host_device::DISCONNECTED.to_string())));
    }

    #[test]
    fn what_a_field_held_is_taken_when_the_field_goes_away() {
        let pitch = || draft("rvc.self", SettingId::RvcPitch, SettingValue::Number(3.0));
        let taken = |plan| vec![NodeEdit { plan, node: "rvc.self".into(), value: Some(NodeValue::Pitch(3)) }];
        // It is drawn no more, as the window became too narrow for the graph.
        let mut settings = NodeSettings { draft: pitch(), ..Default::default() };
        settings.drew.draft = true;
        settings.begin();
        assert!(!settings.has_edits(), "a field that is still drawn keeps what it holds");
        settings.begin();
        assert_eq!(settings.take_edits(), taken(0));
        // Its card closes.
        let mut settings = NodeSettings { draft: pitch(), ..Default::default() };
        assert!(settings.toggle_open("in.mic"));
        assert!(!settings.toggle_open("in.mic"));
        assert!(!settings.has_edits(), "another card closed");
        settings.toggle_open("rvc.self");
        settings.toggle_open("rvc.self");
        assert_eq!(settings.take_edits(), taken(0));
        // Another workflow is shown: what was not taken before the user left goes with the edits.
        settings.show_plan(4);
        settings.draft = pitch();
        settings.show_plan(5);
        assert!(!settings.has_draft() && !settings.has_edits());
        // Saving takes it too.
        settings.draft = pitch();
        assert!(settings.has_draft());
        settings.settle();
        assert_eq!(settings.take_edits(), taken(5));
        // A name out of the limits is not taken, and one that was refused stays in its field.
        settings.draft = draft("tts.self", SettingId::Voice, SettingValue::Text("x".repeat(129)));
        settings.draft.as_mut().unwrap().problem = Some("too long".into());
        settings.settle();
        assert!(!settings.has_draft() && settings.draft.is_some());
        settings.begin();
        assert!(settings.draft.is_none() && !settings.has_edits());
    }

    #[test]
    fn each_workflow_keeps_its_opened_cards_and_a_saved_draft_takes_them_along() {
        let mut settings = NodeSettings::default();
        settings.show_plan(1);
        settings.toggle_open("in.mic");
        settings.show_plan(2);
        assert!(!settings.is_open("in.mic") && !settings.any_open());
        settings.show_plan(1);
        assert!(settings.is_open("in.mic"));
        settings.plan_renumbered(1, 7);
        settings.show_plan(7);
        assert!(settings.is_open("in.mic"));
        settings.plan_renumbered(7, 7);
        assert!(settings.is_open("in.mic"));
        // An edit of the default workflow goes on in its copy.
        settings.show_plan(0);
        settings.toggle_open("rvc.self");
        settings.plan_copied(0, 9);
        assert!(settings.is_open("rvc.self"));
        settings.show_plan(0);
        assert!(settings.is_open("rvc.self"));
    }

    #[test]
    fn a_new_workflow_takes_nothing_over_from_the_one_before_it() {
        // Both are unsaved, and so go by the same number.
        let mut settings = NodeSettings::default();
        settings.begin_visit();
        settings.show_plan(UNSAVED_ID);
        settings.toggle_open("in.mic");
        settings.hold_edits([NodeEdit { plan: UNSAVED_ID, node: "rvc.self".into(), value: Some(NodeValue::Pitch(3)) }]);
        settings.draft = draft("rvc.self", SettingId::RvcPitch, SettingValue::Number(4.0));
        settings.begin_visit();
        settings.show_plan(UNSAVED_ID);
        assert!(!settings.any_open() && !settings.has_draft() && !settings.has_edits());
    }

    #[test]
    fn the_card_used_last_is_drawn_over_the_other_opened_ones() {
        let mut settings = NodeSettings::default();
        settings.toggle_open("a");
        settings.toggle_open("b");
        assert_eq!(["a", "b", "closed"].map(|node| settings.drawn_last(node)), [1, 2, 0]);
    }

    #[test]
    fn translation_instructions_row_inherits_common_setting_and_shows_override() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        shown.settings.values.llm_instructions = "Common casual style".into();
        let inherited = shown.row("core.translate", SettingId::TranslationInstructions, true, true);
        assert!(!inherited.own);
        assert!(matches!(inherited.input, SettingInput::Text { ref value, .. } if value == "Common casual style"));

        shown.own("tx.send", NodeValue::TranslationInstructions("Formal polite style".into()));
        let overridden = shown.row("core.translate", SettingId::TranslationInstructions, true, true);
        assert!(overridden.own);
        assert!(matches!(overridden.input, SettingInput::Text { ref value, .. } if value == "Formal polite style"));
    }

    #[test]
    fn speaker_app_rows_show_mode_running_apps_and_not_running_status() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        shown.settings.values.speaker_apps = vec![
            ("firefox".into(), "Firefox".into()),
            ("VRChat.exe".into(), "VRChat".into()),
        ];
        shown.settings.values.speaker_apps_loading = false;

        // Default workflow starts in whole-device mode.
        let mode = shown.row("core.speaker", SettingId::SpeakerTargetMode, true, true);
        assert!(!mode.own);
        assert!(matches!(mode.input, SettingInput::Choice { ref value, .. } if value == "device"));

        // Selecting a running app switches mode to app and converts to NodeValue::SpeakerApp.
        let picked = shown
            .settings
            .node_value(SettingId::SpeakerApp, SettingValue::Choice("VRChat.exe".into()))
            .unwrap();
        assert_eq!(picked, NodeValue::SpeakerApp(SpeakerApp::new("VRChat.exe", "VRChat")));

        shown.own("in.speaker", picked);
        let mode = shown.row("core.speaker", SettingId::SpeakerTargetMode, true, true);
        assert!(mode.own);
        assert!(matches!(mode.input, SettingInput::Choice { ref value, .. } if value == "app"));

        // When the saved app is no longer running, the dropdown keeps it with an explicit not-running marker.
        shown.settings.values.speaker_apps = vec![("firefox".into(), "Firefox".into())];
        let app_row = shown.row("core.speaker", SettingId::SpeakerApp, true, true);
        assert!(app_row.own);
        let SettingInput::Choice { value, options } = &app_row.input else { panic!("expected choice") };
        assert_eq!(value, "VRChat.exe");
        assert!(options.iter().any(|(id, label)| id == "VRChat.exe" && label.contains("not running")));
        assert!(app_row.hint.as_deref().is_some_and(|h| h.contains("VRChat")));

        // Executable input validates against path separators and control characters.
        assert!(speaker_app_input_valid("VRChat.exe"));
        assert!(speaker_app_input_valid(""));
        assert!(!speaker_app_input_valid(r"C:\VRChat.exe"));
        assert!(!speaker_app_input_valid("bad\napp"));
    }
}
