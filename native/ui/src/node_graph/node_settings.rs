//! The main settings of a node: the rows of its opened card, and the same rows in its detail panel.
//!
//! - One list for both places ([`NodeSettings::of`]). Neither place keeps a value: a row shows the
//!   value where it is kept, so a change made in one shows in the other.
//! - A setting of the workflow changes through the detail panel's own [`InspectorAction`], and so
//!   is an edit of the workflow like any other. A setting of the app changes through the endpoint
//!   its page of the common settings uses, and the core saves it at once.
//! - What is typed is kept only while its field has the keyboard ([`Draft`]). Enter, leaving the
//!   field or a step sends it once; Escape drops it.
//! - A node has a row only for what one press can change. A model to download, a permission or the
//!   terms of a voice stay in the settings that show them.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::time::Duration;

use astarot_core::config::{Config, TABS, keys};
use astarot_core::controller::messages::plan::Project;
use astarot_i18n::keys::config_page::device as device_text;
use astarot_i18n::keys::cpui::settings::{translation as feedback, tts as tts_text};
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::{voice as voice_text, voice_ui};
use cpui::{Key, Response, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, scaled_switch, status_readout};
use serde_json::{Value, json};

use super::card_frame::{CardField, CardSettingsLayout, card_setting_row};
use super::inspector::{InspectorAction, InspectorRowLayout};
use super::search::NodeMeta;
use crate::core_link::voice_settings::TtsPatch;
use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::device_page::{DeviceList, Source, device_choices, device_options};
use crate::setting_rows::Writes;
use crate::{rvc_page, tts_page};

/// The row of the RVC page's settings among the changes on their way.
const RVC_ROW: &str = "rvc.settings";
/// The row of the speech settings among the changes on their way.
const VOICE_ROW: &str = "tts.voice";
/// How long a stepped or typed number rests before it is sent: holding a step sends one change.
const NUMBER_RESTS: Duration = Duration::from_millis(500);
const PITCH: (f64, f64) = (-24.0, 24.0);

/// A main setting of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingId {
    MicAuto,
    MicDevice,
    SpeakerAuto,
    SpeakerDevice,
    Translate,
    LanguagePreset,
    RvcPitch,
    RvcBlend,
    Voice,
    OutputDevice,
}

impl SettingId {
    /// Whether the setting is part of the workflow. The others are the app's: every workflow
    /// uses the same value.
    pub fn is_of_workflow(self) -> bool {
        matches!(self, Self::Translate | Self::LanguagePreset)
    }

    /// The space its field takes on a card.
    fn card_field(self) -> CardField {
        match self {
            Self::MicAuto | Self::SpeakerAuto | Self::Translate => CardField::Switch,
            Self::RvcPitch | Self::RvcBlend => CardField::Number,
            Self::MicDevice | Self::SpeakerDevice | Self::LanguagePreset | Self::Voice | Self::OutputDevice => CardField::Words,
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
    /// What is wrong with the value, or why the last change was refused.
    pub problem: Option<String>,
}

/// A device setting as the core keeps it, and the devices to choose from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceValues {
    pub auto: bool,
    pub device: String,
    pub options: Vec<(String, String)>,
    pub locked: bool,
    pub reason: Option<String>,
}

/// The settings of the app that nodes show, as the core keeps them now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedValues {
    /// The core takes changes.
    pub ready: bool,
    pub mic: DeviceValues,
    pub speaker: DeviceValues,
    /// The speech settings (`VOICE_SETTINGS`).
    pub voice: Value,
    /// The output devices, once the core has listed them.
    pub outputs: Option<Vec<(String, String)>>,
    pub outputs_failed: bool,
    /// The direct voice's settings (`DIRECT_VOICE_SETTINGS`) with RVC's defaults.
    pub direct: Value,
}

/// Where a field is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    node: String,
    id: SettingId,
    panel: bool,
}

/// What a field holds that was not sent yet.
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
    /// The keyboard pressed the chevron.
    pub keyed: bool,
}

/// The settings of the cards for one frame of the graph.
pub struct CardSettings<'a> {
    pub state: &'a mut NodeSettings,
    /// Whether the detail panel takes edits of the workflow.
    pub can_edit: bool,
    /// Whether the voice conversion runs: its settings wait for its stop.
    pub converting: bool,
}

/// The main settings of the nodes over the core's settings, and which cards show them.
#[derive(Default)]
pub struct NodeSettings {
    /// The opened cards of each workflow. Kept while the app runs.
    open: HashMap<u64, BTreeSet<String>>,
    plan: u64,
    /// The card opened or used last: an opened card can reach over its neighbor.
    front: Option<String>,
    pub values: SharedValues,
    writes: Writes,
    /// The lists of the microphones, the speakers and the outputs.
    lists: [DeviceRead; 3],
    push_seq: u64,
    was_ready: bool,
    draft: Option<Draft>,
    /// The field that takes the keyboard again in the next frame ([`Self::focus_again`]).
    refocus: Option<Place>,
    /// Changes for the core, sent at the start of the next frame.
    queue: Vec<(SettingId, SettingValue)>,
    /// The setting changed last among those saved together, which a refusal is about.
    last_of_row: HashMap<&'static str, SettingId>,
    /// The node whose settings the detail panel shows.
    panel: Option<String>,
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
    fn poll(&mut self, link: &CoreLink, name: &str, read: impl Fn(&Value) -> Vec<(String, String)>) {
        if self.wanted && !self.asked {
            self.asked = true;
            self.slot.send(link, &endpoint::get_data(name), None);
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
            self.leave_draft();
            self.plan = plan;
            self.front = None;
        }
    }

    /// An unsaved workflow took a number of its own as it was saved.
    pub(super) fn plan_renumbered(&mut self, from: u64, to: u64) {
        if from != to && let Some(open) = self.open.remove(&from) {
            self.open.insert(to, open);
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
    }

    /// How much taller the settings make each opened card.
    pub(super) fn heights(&self, catalog: &[NodeMeta], theme: &SegalTheme) -> HashMap<String, f32> {
        let layout = CardSettingsLayout::new(theme);
        catalog.iter().filter(|meta| self.is_open(&meta.id))
            .map(|meta| (meta.id.clone(), layout.height(&self.fields(meta)))).collect()
    }

    /// The fields on the card of a node, for the space they take.
    pub(super) fn fields(&self, meta: &NodeMeta) -> Vec<CardField> {
        self.ids(meta).iter().map(|id| id.card_field()).collect()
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
        let drew = std::mem::take(&mut self.drew);
        if !drew.panel {
            self.panel = None;
        }
        // The field is gone, as the panel closed or the window became too narrow for the graph.
        if !drew.draft {
            self.leave_draft();
        }
        drew.text
    }

    /// Sends what a field holds that will not be drawn again, as if the user had left it.
    fn leave_draft(&mut self) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        let value = match draft.value {
            SettingValue::Text(typed) => tts_page::voice_to_save(&typed).map(SettingValue::Text),
            value => Some(value),
        };
        self.queue.extend(value.map(|value| (draft.place.id, value)));
    }

    /// Whether a change waits for the next frame to be sent.
    pub(super) fn has_changes(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Before a frame of the graph: sends what the last frame changed, takes the answers and reads
    /// the settings. Nothing is asked for until a row that shows it is drawn.
    pub(crate) fn frame(&mut self, config: &Config, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        if ready != self.was_ready {
            self.was_ready = ready;
            self.writes = self.writes.disconnected();
            self.lists = Default::default();
            self.push_seq = link.map_or(0, CoreLink::push_seq);
        }
        let queue = std::mem::take(&mut self.queue);
        if let Some(link) = link.filter(|_| ready) {
            self.writes.poll(link);
            for (id, value) in queue {
                self.send(config, link, id, &value);
            }
            self.read_lists(link);
        }
        self.read_values(config, ready);
    }

    fn read_lists(&mut self, link: &CoreLink) {
        let [mic, speaker, outputs] = &mut self.lists;
        mic.poll(link, "selectable_mic_device_options", device_options);
        speaker.poll(link, "selectable_speaker_device_options", device_options);
        outputs.poll(link, "voice_output_devices", tts_page::output_list);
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

    fn read_values(&mut self, config: &Config, ready: bool) {
        let mut voice = config.get("VOICE_SETTINGS");
        self.writes.apply_patch(VOICE_ROW, &mut voice);
        let direct = self.writes.latest(RVC_ROW).cloned()
            .unwrap_or_else(|| rvc_page::with_defaults(&config.read_json(keys::DIRECT_VOICE_SETTINGS)));
        self.values = SharedValues {
            ready,
            mic: self.device_values(config, Source::Mic, ready),
            speaker: self.device_values(config, Source::Speaker, ready),
            voice,
            outputs: (!self.lists[2].loading()).then(|| self.lists[2].listed.clone()),
            outputs_failed: self.lists[2].failed,
            direct,
        };
    }

    fn device_values(&self, config: &Config, source: Source, ready: bool) -> DeviceValues {
        let (saved, list) = match source {
            Source::Mic => (config.read(keys::AUTO_MIC_SELECT), &self.lists[0]),
            Source::Speaker => (config.read(keys::AUTO_SPEAKER_SELECT), &self.lists[1]),
        };
        let auto = self.writes.switch_value(source.auto_id(), saved);
        let (loading, failed) = (list.loading(), list.failed);
        let choices = device_choices(config, source, DeviceList { listed: &list.listed, loading, failed, asked: list.asked }, auto);
        // While the core chooses, or is asked to, the choice takes no change.
        let by_core = auto || self.writes.is_pending(source.auto_id());
        let reason = if loading {
            Some(feedback::LOADING)
        } else if failed {
            Some(feedback::LIST_FAILED)
        } else {
            choices.disconnected.or(by_core.then_some(feedback::MANUAL_DEVICE))
        };
        DeviceValues {
            auto,
            device: choices.selected,
            options: choices.options,
            locked: !ready || loading || failed || by_core || self.writes.is_pending(source.device_id()) || !choices.has_choices,
            reason: reason.map(|key| key.to_string()),
        }
    }

    /// Sends a change by the endpoint its page of the common settings uses.
    fn send(&mut self, config: &Config, link: &CoreLink, id: SettingId, value: &SettingValue) {
        let source = |id| if matches!(id, SettingId::MicAuto | SettingId::MicDevice) { Source::Mic } else { Source::Speaker };
        match (id, value) {
            (SettingId::MicAuto | SettingId::SpeakerAuto, SettingValue::Switch(on)) => {
                let name = if id == SettingId::MicAuto { "auto_mic_select" } else { "auto_speaker_select" };
                self.writes.send(link, source(id).auto_id(), &endpoint::set_enabled(name, *on), None);
            }
            (SettingId::MicDevice | SettingId::SpeakerDevice, SettingValue::Choice(device)) => {
                let name = if id == SettingId::MicDevice { "selected_mic_device_id" } else { "selected_speaker_device_id" };
                self.writes.send(link, source(id).device_id(), &endpoint::set_data(name), Some(&json!(device)));
            }
            (SettingId::Voice, SettingValue::Text(name)) => self.send_voice(link, id, json!({ "japanese_voice": name })),
            (SettingId::OutputDevice, SettingValue::Choice(device)) => self.send_voice(link, id, json!({ "output_device": device })),
            (SettingId::RvcPitch | SettingId::RvcBlend, SettingValue::Number(number)) => {
                let mut settings = self.writes.latest(RVC_ROW).cloned()
                    .unwrap_or_else(|| rvc_page::with_defaults(&config.read_json(keys::DIRECT_VOICE_SETTINGS)));
                if id == SettingId::RvcPitch {
                    settings["rvc_pitch"] = json!(number.round() as i64);
                } else {
                    settings["rvc_index_rate"] = json!((number * 100.0).round() / 100.0);
                }
                self.last_of_row.insert(RVC_ROW, id);
                self.writes.send(link, RVC_ROW, &endpoint::set_data("direct_voice_settings"), Some(&settings));
            }
            _ => {}
        }
    }

    fn send_voice(&mut self, link: &CoreLink, id: SettingId, fields: Value) {
        if let Some(patch) = TtsPatch::new(fields) {
            self.last_of_row.insert(VOICE_ROW, id);
            patch.write(link, &mut self.writes);
        }
    }

    /// The settings a node shows, whatever they hold now. Empty for a node without any.
    pub fn ids(&self, meta: &NodeMeta) -> &'static [SettingId] {
        match meta.kind.as_str() {
            "core.mic" => &[SettingId::MicAuto, SettingId::MicDevice],
            "core.speaker" => &[SettingId::SpeakerAuto, SettingId::SpeakerDevice],
            // The panel has the route's settings only for a node of one of the routes.
            "core.translate" if meta.route_id.is_some() => &[SettingId::Translate, SettingId::LanguagePreset],
            "core.rvc" => &[SettingId::RvcPitch, SettingId::RvcBlend],
            "core.tts.irodori" => &[SettingId::Voice],
            "core.tts" if tts_page::engine_of(&self.values.voice) == tts_page::SPEECHCPP => &[SettingId::Voice],
            "core.output" => &[SettingId::OutputDevice],
            _ => &[],
        }
    }

    /// The rows of a node. `can_edit` is whether the panel takes edits of the workflow, and
    /// `converting` whether the voice conversion runs.
    pub fn of(&self, meta: &NodeMeta, project: &Project, can_edit: bool, converting: bool) -> Vec<NodeSetting> {
        self.ids(meta).iter().map(|&id| self.row(id, meta, project, can_edit, converting)).collect()
    }

    fn row(&self, id: SettingId, meta: &NodeMeta, project: &Project, can_edit: bool, converting: bool) -> NodeSetting {
        let values = &self.values;
        let row = |label: String, input: SettingInput| NodeSetting {
            id, label, hint: None, input, disabled: !values.ready, reason: None, problem: None,
        };
        let refused = |row: &str| self.writes.refusal(row).map(str::to_owned);
        let of_row = |row: &'static str| self.last_of_row.get(row) == Some(&id);
        let auto = |values: &DeviceValues, source: Source| NodeSetting {
            problem: refused(source.auto_id()),
            ..row(device_text::LABEL_AUTO_SELECT.to_string(), SettingInput::Switch(values.auto))
        };
        let device = |values: &DeviceValues, source: Source| NodeSetting {
            disabled: values.locked,
            reason: values.reason.clone(),
            problem: refused(source.device_id()),
            ..row(device_text::LABEL_DEVICE.to_string(), SettingInput::Choice { value: values.device.clone(), options: values.options.clone() })
        };
        match id {
            SettingId::MicAuto => auto(&values.mic, Source::Mic),
            SettingId::MicDevice => device(&values.mic, Source::Mic),
            SettingId::SpeakerAuto => auto(&values.speaker, Source::Speaker),
            SettingId::SpeakerDevice => device(&values.speaker, Source::Speaker),
            SettingId::Translate => {
                let route = meta.route_id.map(|route| project.routes.get(route));
                let on = route.is_some_and(|route| route.on);
                let reason = if !can_edit { Some(ng::settings::READ_ONLY) } else if !on { Some(ng::summary::ROUTE_DISABLED) } else { None };
                NodeSetting {
                    disabled: reason.is_some(),
                    reason: reason.map(|key| key.to_string()),
                    ..row(ng::settings::TRANSLATE.to_string(), SettingInput::Switch(route.is_some_and(|route| route.translate)))
                }
            }
            SettingId::LanguagePreset => {
                let options = TABS.iter().map(|tab| ((*tab).to_owned(), format!("{tab} {}", project.languages_of(tab)))).collect();
                NodeSetting {
                    disabled: !can_edit,
                    reason: (!can_edit).then(|| ng::settings::READ_ONLY.to_string()),
                    ..row(ng::LANGUAGE_TAB.to_string(), SettingInput::Choice { value: project.tab.clone(), options })
                }
            }
            SettingId::RvcPitch | SettingId::RvcBlend => {
                let refusal = refused(RVC_ROW).filter(|_| of_row(RVC_ROW));
                let number = |name: &str| values.direct.get(name).and_then(Value::as_f64).unwrap_or(0.0);
                let mut row = if id == SettingId::RvcPitch {
                    let input = SettingInput::Number { value: number("rvc_pitch"), min: PITCH.0, max: PITCH.1, step: 1.0, decimals: 0 };
                    NodeSetting { hint: Some(ng::settings::PITCH_HINT.to_string()), problem: refusal, ..row(ng::settings::PITCH.to_string(), input) }
                } else {
                    let blend = number("rvc_index_rate");
                    let index = values.direct.get("rvc_index").and_then(Value::as_str).unwrap_or_default();
                    let missing = (blend > 0.0 && index.is_empty()).then(|| voice_ui::RVC_INDEX_REQUIRED.to_string());
                    let input = SettingInput::Number { value: blend, min: 0.0, max: 1.0, step: 0.05, decimals: 2 };
                    NodeSetting { hint: Some(ng::settings::BLEND_HINT.to_string()), problem: refusal.or(missing), ..row(ng::settings::BLEND.to_string(), input) }
                };
                if converting {
                    row.disabled = true;
                    row.reason = Some(feedback::STOP_CONVERSION.to_string());
                }
                row
            }
            SettingId::Voice => {
                let saved = values.voice.get("japanese_voice").and_then(Value::as_str).unwrap_or_default();
                let input = SettingInput::Text { value: tts_page::voice_shown(saved).to_owned(), placeholder: voice_ui::VOICE_NONE.to_string() };
                NodeSetting {
                    hint: Some(voice_ui::VOICE_LIST_HINT.to_string()),
                    problem: tts_page::voice_refusal(&self.writes).filter(|_| of_row(VOICE_ROW)),
                    ..row(ng::settings::VOICE.to_string(), input)
                }
            }
            SettingId::OutputDevice => {
                let saved = values.voice.get("output_device").and_then(Value::as_str).unwrap_or_default();
                let managed = values.voice.get("routing").and_then(Value::as_str) == Some("managed");
                let listed = values.outputs.as_deref();
                let reason = if managed {
                    Some(ng::settings::MANAGED)
                } else if values.outputs_failed {
                    Some(feedback::LIST_FAILED)
                } else {
                    listed.is_none().then_some(feedback::LOADING)
                };
                let options = tts_page::device_options(listed.unwrap_or_default(), saved, voice_text::SELECT_OUTPUT);
                NodeSetting {
                    disabled: !values.ready || reason.is_some(),
                    reason: reason.map(|key| key.to_string()),
                    problem: tts_page::voice_refusal(&self.writes).filter(|_| of_row(VOICE_ROW)),
                    ..row(voice_text::OUTPUT_DEVICE.to_string(), SettingInput::Choice { value: saved.to_owned(), options })
                }
            }
        }
    }

    /// Notes which lists the drawn rows show, so that the next frame reads them.
    fn want_lists(&mut self, ui: &mut Ui<'_>, rows: &[NodeSetting]) {
        for row in rows {
            let list = match row.id {
                SettingId::MicDevice => 0,
                SettingId::SpeakerDevice => 1,
                SettingId::OutputDevice => 2,
                _ => continue,
            };
            self.lists[list].wanted = true;
            if self.values.ready && !self.lists[list].asked {
                ui.request_repaint();
            }
        }
        if self.writes.has_pending() {
            ui.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Draws the rows of an opened card under its ports, in the card's own coordinates. `keyboard`
    /// makes the fields stops of Tab.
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
        for row in rows {
            let mut field = None;
            let ground = card_setting_row(ui, theme, layout, width, &row.label, row.id.card_field(), |ui| {
                let name = format!("{}: {}", meta.title, row.label);
                field = Some(self.field(ui, theme, meta, false, row, &name, keyboard, actions));
            });
            let (response, leave) = field.expect("the field is drawn");
            // A field that takes no change does not see the pointer; the space under it does.
            if response.hovered() || (ground.hovered() && row.disabled) {
                ui.tooltip(if row.disabled { &ground } else { &response }, self.words(row));
            }
            seen.hovered |= response.hovered() || ground.hovered();
            seen.focused |= response.focused();
            seen.leave |= leave;
        }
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
        let shared = (!row.id.is_of_workflow()).then(|| ng::settings::SHARED.to_string());
        [Some(row.label.clone()), shown, self.problem_of(row).or(row.reason.clone()).or(row.hint.clone()), shared]
            .into_iter().flatten().collect::<Vec<_>>().join("\n")
    }

    /// What is wrong with a row: what was typed into it, or what the core refused.
    fn problem_of(&self, row: &NodeSetting) -> Option<String> {
        let typed = self.draft.as_ref().filter(|draft| draft.place.id == row.id).and_then(|draft| draft.problem.clone());
        typed.or_else(|| row.problem.clone())
    }

    /// The first problem among a card's rows, for its status line.
    pub(super) fn first_problem(&self, rows: &[NodeSetting]) -> Option<String> {
        rows.iter().find_map(|row| self.problem_of(row))
    }

    /// Draws the rows that no other section of the detail panel has: the settings of the app.
    pub(super) fn show_in_panel(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, layout: &InspectorRowLayout<'_>, meta: &NodeMeta, rows: &[NodeSetting]) {
        let shared: Vec<NodeSetting> = rows.iter().filter(|row| !row.id.is_of_workflow()).cloned().collect();
        if shared.is_empty() {
            return;
        }
        self.drew.panel = true;
        if self.panel.as_ref() != Some(&meta.id) {
            self.panel = Some(meta.id.clone());
            self.read_again();
        }
        self.want_lists(ui, &shared);
        let mut actions = Vec::new();
        layout.section(ui, &ng::settings::SECTION.to_string(), |ui| {
            for (index, row) in shared.iter().enumerate() {
                if index > 0 {
                    layout.divider(ui);
                }
                let below = row.reason.clone().or_else(|| row.hint.clone());
                layout.control_row(ui, &row.label, below.as_deref(), |ui| {
                    ui.column().w(layout.control_col_width).children(|ui| {
                        self.field(ui, theme, meta, true, row, &row.label, true, &mut actions);
                    });
                });
                if let Some(problem) = self.problem_of(row) {
                    status_readout(ui, theme, ReadoutTone::Failed, &problem);
                }
            }
            layout.divider(ui);
            ui.row().w_fill().py(theme.spacing.xsmall).children(|ui| {
                ui.text(ng::settings::SHARED.to_string())
                    .w_fill()
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.secondary_text);
            });
        });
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
                    let mut select = ui.select(&mut chosen, options).small().w_fill().disabled(row.disabled).tab_stop(keyboard).aria_label(name);
                    if let Some(told) = &told {
                        select = select.aria_description(told);
                    }
                    response = Some(select.response());
                    if chosen != *value {
                        changed = Some(SettingValue::Choice(chosen));
                    }
                }
                SettingInput::Number { value, min, max, step, decimals } => {
                    let mut number = match drafted {
                        Some(SettingValue::Number(number)) => number,
                        _ => *value,
                    };
                    let mut input = ui.number_input(&mut number, *min..=*max).step(*step).decimals(*decimals).steppers_around()
                        .small().w_fill().disabled(row.disabled).tab_stop(keyboard).aria_label(name);
                    if let Some(told) = &told {
                        input = input.aria_description(told);
                    }
                    let input = input.response();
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

    /// Sends what a field holds once the user is done with it: Enter, leaving the field, or a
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
            SettingValue::Switch(_) | SettingValue::Choice(_) => self.draft = None,
        }
    }

    /// Gives a value to a setting: the workflow's by the panel's action, the app's to the core.
    fn give(&mut self, ui: &mut Ui<'_>, meta: &NodeMeta, id: SettingId, value: SettingValue, actions: &mut Vec<InspectorAction>) {
        match (id, value) {
            (SettingId::Translate, SettingValue::Switch(translate)) => {
                actions.extend(meta.route_id.map(|route| InspectorAction::SetRouteTranslate { route, translate }));
            }
            (SettingId::LanguagePreset, SettingValue::Choice(tab)) => actions.push(InspectorAction::SetLanguageTab(tab)),
            (id, value) => self.queue.push((id, value)),
        }
        ui.request_repaint();
    }

    /// Takes the changes waiting for the core, for a screen drawn without one.
    #[doc(hidden)]
    pub fn take_changes(&mut self) -> Vec<(SettingId, SettingValue)> {
        std::mem::take(&mut self.queue)
    }
}

#[cfg(test)]
mod tests {
    use super::super::search::build_node_catalog;
    use super::*;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Environment, Platform};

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

    /// The default workflow's nodes over settings the core keeps and takes changes of.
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
            settings.values.ready = true;
            Self { settings, catalog: build_node_catalog(&project), project, _dir }
        }

        fn meta(&self, kind: &str) -> NodeMeta {
            let mut meta = self.catalog[0].clone();
            meta.route_id = None;
            kind.clone_into(&mut meta.kind);
            self.catalog.iter().find(|node| node.kind == kind).cloned().unwrap_or(meta)
        }

        fn row(&self, kind: &str, id: SettingId, can_edit: bool, converting: bool) -> NodeSetting {
            let rows = self.settings.of(&self.meta(kind), &self.project, can_edit, converting);
            rows.into_iter().find(|row| row.id == id).unwrap_or_else(|| panic!("{kind} has no {id:?}"))
        }
    }

    /// A draft of the pitch or the voice on the card of `node`.
    fn draft(node: &str, id: SettingId, value: SettingValue) -> Option<Draft> {
        Some(Draft { place: Place { node: node.into(), id, panel: false }, value, at: Duration::ZERO, problem: None })
    }

    #[test]
    fn a_node_has_the_settings_of_its_kind_and_one_with_terms_or_consent_has_none() {
        use SettingId::*;
        let mut shown = Shown::new();
        let ids = |shown: &Shown, kind: &str| shown.settings.ids(&shown.meta(kind)).to_vec();
        assert_eq!(ids(&shown, "core.mic"), [MicAuto, MicDevice]);
        assert_eq!(ids(&shown, "core.speaker"), [SpeakerAuto, SpeakerDevice]);
        assert_eq!(ids(&shown, "core.translate"), [Translate, LanguagePreset]);
        assert_eq!(ids(&shown, "core.rvc"), [RvcPitch, RvcBlend]);
        assert_eq!(ids(&shown, "core.output"), [OutputDevice]);
        assert_eq!(ids(&shown, "core.tts.irodori"), [Voice]);
        assert_eq!(ids(&shown, "core.tts"), [Voice]);
        // The other engine's voices come with terms to read: the common settings show them.
        shown.settings.values.voice["japanese_engine"] = json!("voicevox");
        assert_eq!(ids(&shown, "core.tts"), []);
        for kind in ["core.asr", "core.tts.voicevox", "core.chatbox", "core.caption", "core.file.wav", "core.talk_ai", "core.plugin", "core.chat", "core.ocr"] {
            assert_eq!(ids(&shown, kind), [], "{kind}");
        }
        // A translation of no route has no settings in the panel, and so none on its card.
        let mut free = shown.meta("core.translate");
        free.route_id = None;
        assert!(shown.settings.ids(&free).is_empty());
    }

    #[test]
    fn a_setting_that_takes_no_change_now_says_why() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        let stop = Some(feedback::STOP_CONVERSION.to_string());
        for id in [SettingId::RvcPitch, SettingId::RvcBlend] {
            let row = shown.row("core.rvc", id, true, true);
            assert_eq!((row.disabled, row.reason), (true, stop.clone()));
            assert_eq!(shown.row("core.rvc", id, true, false).disabled, false);
        }
        let read_only = Some(ng::settings::READ_ONLY.to_string());
        for id in [SettingId::Translate, SettingId::LanguagePreset] {
            let row = shown.row("core.translate", id, false, false);
            assert_eq!((row.disabled, row.reason), (true, read_only.clone()));
            assert!(!shown.row("core.translate", id, true, false).disabled);
        }
        shown.settings.values.outputs = Some(vec![("a".into(), "A".into())]);
        assert!(!shown.row("core.output", SettingId::OutputDevice, false, false).disabled);
        shown.settings.values.voice["routing"] = json!("managed");
        let row = shown.row("core.output", SettingId::OutputDevice, true, false);
        assert_eq!((row.disabled, row.reason), (true, Some(ng::settings::MANAGED.to_string())));
        // Without the core nothing of the app can be changed.
        shown.settings.values.ready = false;
        assert!(shown.row("core.rvc", SettingId::RvcPitch, true, false).disabled);
        assert!(shown.row("core.mic", SettingId::MicAuto, true, false).disabled);
    }

    #[test]
    fn a_blend_without_an_index_is_told_on_its_own_row() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new();
        let problem = |shown: &Shown, id| shown.row("core.rvc", id, true, false).problem;
        assert_eq!(problem(&shown, SettingId::RvcBlend), None);
        shown.settings.values.direct["rvc_index_rate"] = json!(0.5);
        assert_eq!(problem(&shown, SettingId::RvcBlend), Some(voice_ui::RVC_INDEX_REQUIRED.to_string()));
        assert_eq!(problem(&shown, SettingId::RvcPitch), None);
        shown.settings.values.direct["rvc_index"] = json!("/a.index");
        assert_eq!(problem(&shown, SettingId::RvcBlend), None);
    }

    #[test]
    fn what_a_field_held_is_sent_when_the_field_goes_away() {
        let pitch = || draft("rvc.self", SettingId::RvcPitch, SettingValue::Number(3.0));
        let sent = vec![(SettingId::RvcPitch, SettingValue::Number(3.0))];
        // It is drawn no more, as the window became too narrow for the graph.
        let mut settings = NodeSettings { draft: pitch(), ..Default::default() };
        settings.drew.draft = true;
        settings.begin();
        assert!(!settings.has_changes(), "a field that is still drawn keeps what it holds");
        settings.begin();
        assert_eq!(settings.take_changes(), sent);
        // Its card closes, or another workflow is shown.
        let mut settings = NodeSettings { draft: pitch(), ..Default::default() };
        assert!(settings.toggle_open("in.mic"));
        assert!(!settings.toggle_open("in.mic"));
        assert!(!settings.has_changes(), "another card closed");
        settings.toggle_open("rvc.self");
        settings.toggle_open("rvc.self");
        assert_eq!(settings.take_changes(), sent);
        settings.draft = pitch();
        settings.show_plan(4);
        assert_eq!(settings.take_changes(), sent);
        // A name the core would refuse is not sent.
        settings.draft = draft("tts.self", SettingId::Voice, SettingValue::Text("x".repeat(129)));
        settings.begin();
        assert!(settings.draft.is_none() && !settings.has_changes());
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
    }

    #[test]
    fn the_card_used_last_is_drawn_over_the_other_opened_ones() {
        let mut settings = NodeSettings::default();
        settings.toggle_open("a");
        settings.toggle_open("b");
        assert_eq!(["a", "b", "closed"].map(|node| settings.drawn_last(node)), [1, 2, 0]);
    }
}
