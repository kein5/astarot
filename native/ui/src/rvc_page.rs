//! The Voice changer (RVC) page of the settings: what the conversion does now, choosing RVC, the
//! model and runtime it converts with, its numbers, the input it converts, and starting and
//! stopping it.
//!
//! The rules are the shipping app's (`Rvc.tsx`, `DirectVoiceSettings.tsx` with the variant `rvc`,
//! `directVoiceDraft.ts`, `rvcStartOptions.ts`, `routeState.ts`):
//!
//! - The page reads the direct voice state (`/get/data/direct_voice_state`) when it is shown
//!   and every second while it stays shown, and the inputs (`/get/data/direct_voice_sources`) when
//!   it is shown and when Refresh is pressed. It changes nothing by being shown.
//! - Choosing RVC is a press of its own ("Use RVC for direct voice"): saving another field never
//!   switches the mode.
//! - Each field saves by itself, a choice at once and a text on Enter or when the keyboard leaves
//!   it, as the whole `DIRECT_VOICE_SETTINGS` with that field changed
//!   (`/set/data/direct_voice_settings`). Nothing can be changed while the conversion runs.
//! - Pitch is a whole number from -24 to 24, the retrieval blend a number from 0 to 1, and CPU
//!   threads a whole number from 0 to 64. A blend above 0 needs an index.
//! - Start is pressed only when nothing holds it back, and the first thing that does is said
//!   under it. Start sends the saved settings (`/run/start_direct_voice`); Stop stops it.
//!
//! The text to speech switch is not touched: the voice changer and text to speech start and stop
//! apart (CT-22).

use astarot_i18n::keys::cpui::settings::translation as feedback;
use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{DirectStart, DirectVoiceSettings, FromRequest};
use astarot_core::voice_settings::DirectMode;
use astarot_i18n::keys::config_page::{advanced_settings, side_menu_labels};
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::keys::cpui::settings::rvc as own_text;
use astarot_i18n::keys::{path_picker, speech_servers, voice, voice_ui};
use astarot_i18n::{Key, tr};
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest};
use cpui::{IconName, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, scaled_switch, setting_group_with_hint, setting_row_with_focus, setting_toggle_row, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot};
use crate::core_link::voice_settings::Routing;
use crate::setting_rows::{Again, ChoiceRow, TextSpec, Texts, Writes, choice_row, land, listed_choice_row, page_pointer, range_placeholder, said_under, text_field};
use crate::settings_frame::{PageId, PageUi, sections};

/// How often the direct voice state is read while the page is shown.
pub const STATE_EVERY: Duration = Duration::from_millis(1000);
/// The most CPU threads the worker takes.
pub const MAX_THREADS: i64 = 64;

/// The row every change of the settings waits under: one change at a time.
const SETTINGS_ROW: &str = "rvc.settings";
/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const SELECT: &str = "rvc.select";
    pub const RUNTIME: &str = "rvc.rvc_runtime";
    pub const MODEL: &str = "rvc.rvc_model";
    pub const INDEX: &str = "rvc.rvc_index";
    pub const PITCH: &str = "rvc.rvc_pitch";
    pub const PROTECT: &str = "rvc.rvc_protect";
    pub const FILTER_RADIUS: &str = "rvc.rvc_filter_radius";
    pub const RMS_MIX_RATE: &str = "rvc.rvc_rms_mix_rate";
    pub const INDEX_RATE: &str = "rvc.rvc_index_rate";
    pub const SOURCE: &str = "rvc.source";
    pub const DEVICE: &str = "rvc.rvc_device";
    pub const THREADS: &str = "rvc.rvc_threads";
    pub const HIGHPASS: &str = "rvc.rvc_highpass";
}

/// The paths, each with what its picker shows and what its empty field says. The runtime and
/// the model are needed to start; the index is the one a user may leave out.
const PATHS: [(&str, &str, Key, Option<&str>, Key); 3] = [
    ("rvc_runtime", rows::RUNTIME, voice::VC_RVC_RUNTIME, None, placeholder_text::RVC_RUNTIME),
    ("rvc_model", rows::MODEL, voice::VC_RVC_MODEL, Some("pth"), placeholder_text::RVC_MODEL),
    ("rvc_index", rows::INDEX, voice::VC_RVC_INDEX, Some("index"), placeholder_text::RVC_INDEX),
];

/// What the conversion does now, as its status line says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unknown,
    Failed,
    Pending,
    Stopped,
    /// Forwarding without conversion (another page started it).
    Active,
    /// Converting, with no speech yet.
    Idle,
    /// Converting, the conversion not confirmed yet.
    Ready,
    /// Converting.
    Converting,
}

impl Status {
    /// The status of a direct voice state.
    pub fn of(state: &Value) -> Self {
        let flag = |name: &str| state.get(name).and_then(Value::as_bool) == Some(true);
        if state.get("observation_id").and_then(Value::as_str).is_none_or(str::is_empty) {
            Status::Unknown
        } else if state.get("error").and_then(Value::as_str).is_some_and(|error| !error.is_empty()) {
            Status::Failed
        } else if flag("pending") || flag("stopping") {
            Status::Pending
        } else if flag("active") {
            if state.get("mode").and_then(Value::as_str) != Some("converted") {
                Status::Active
            } else if state.get("conversion_state").and_then(Value::as_str) == Some("idle") {
                Status::Idle
            } else if flag("conversion_verified") {
                Status::Converting
            } else {
                Status::Ready
            }
        } else {
            Status::Stopped
        }
    }

    fn words(self) -> String {
        match self {
            Status::Unknown => voice::INPUT_UNKNOWN,
            Status::Failed => voice::INPUT_FAILED,
            Status::Pending => voice::INPUT_PENDING,
            Status::Stopped => voice::INPUT_STOPPED,
            Status::Active => voice::INPUT_ACTIVE,
            Status::Idle => voice::VC_IDLE,
            Status::Ready => voice::VC_READY,
            Status::Converting => voice::VC_ACTIVE,
        }
        .to_string()
    }

    fn tone(self) -> ReadoutTone {
        match self {
            Status::Failed => ReadoutTone::Failed,
            Status::Active | Status::Idle | Status::Ready | Status::Converting => ReadoutTone::Active,
            _ => ReadoutTone::Info,
        }
    }
}

/// The saved settings with RVC's defaults where they say nothing (`RVC_WORKER_DEFAULTS`).
pub fn with_defaults(saved: &Value) -> Value {
    let mut settings = json!({
        "mode": "passthrough", "engine": "rvc", "rvc_runtime": "", "rvc_model": "", "rvc_index": "",
        "rvc_pitch": 0, "rvc_index_rate": 0, "rvc_protect": 0.5, "rvc_filter_radius": 0, "rvc_rms_mix_rate": 1.0, "rvc_device": "auto", "rvc_threads": 0, "rvc_highpass": true,
    });
    if let (Some(settings), Some(saved)) = (settings.as_object_mut(), saved.as_object()) {
        for (name, value) in saved {
            if !value.is_null() {
                settings.insert(name.clone(), value.clone());
            }
        }
    }
    settings
}

/// Whether the saved settings still have to select converted RVC.
pub fn needs_selection(saved: &Value) -> bool {
    saved.get("mode").and_then(Value::as_str) != Some("converted") || saved.get("engine").and_then(Value::as_str) != Some("rvc")
}

/// Whether the numbers are in their ranges: pitch, blend and threads.
pub fn numbers_valid(settings: &Value) -> bool {
    let pitch = settings["rvc_pitch"].as_f64().filter(|pitch| pitch.fract() == 0.0 && pitch.abs() <= 24.0);
    let blend = settings["rvc_index_rate"].as_f64().filter(|blend| (0.0..=1.0).contains(blend));
    let threads = settings["rvc_threads"].as_i64().filter(|threads| (0..=MAX_THREADS).contains(threads));
    pitch.is_some() && blend.is_some() && threads.is_some()
        && settings["rvc_protect"].as_f64().is_some_and(|v| (0.0..=0.5).contains(&v))
        && settings["rvc_filter_radius"].as_u64().is_some_and(|v| v <= 7)
        && settings["rvc_rms_mix_rate"].as_f64().is_some_and(|v| (0.0..=1.0).contains(&v))
}

/// Whether the conversion has what it cannot run without: a runtime, a `.pth` model, an
/// `.index` index where one is given, an index where the blend is above 0, and valid numbers.
pub fn complete(settings: &Value) -> bool {
    let text = |name: &str| settings[name].as_str().unwrap_or_default().trim().to_owned();
    let (runtime, model, index) = (text("rvc_runtime"), text("rvc_model"), text("rvc_index"));
    let blend = settings["rvc_index_rate"].as_f64().unwrap_or(0.0);
    !runtime.is_empty()
        && model.to_ascii_lowercase().ends_with(".pth")
        && (index.is_empty() || index.to_ascii_lowercase().ends_with(".index"))
        && (blend == 0.0 || !index.is_empty())
        && numbers_valid(settings)
}

/// The options of `/run/start_direct_voice` for converted RVC (`rvcStartOptions.ts`).
pub fn start_options(settings: &Value) -> Value {
    json!({
        "engine": "rvc",
        "runtime": settings["rvc_runtime"],
        "model": settings["rvc_model"],
        "index": settings["rvc_index"],
        "pitch": settings["rvc_pitch"],
        "index_rate": settings["rvc_index_rate"],
        "protect": settings["rvc_protect"],
        "filter_radius": settings["rvc_filter_radius"],
        "rms_mix_rate": settings["rvc_rms_mix_rate"],
        "device": settings["rvc_device"].as_str().unwrap_or("auto"),
        "threads": settings["rvc_threads"].as_u64().unwrap_or(0),
        "highpass": settings["rvc_highpass"].as_bool().unwrap_or(true),
    })
}

/// What Start waits for first, as its words; none when it can start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    Output,
    Mic,
    Input,
    Setup,
    Rvc,
    /// A number typed is out of its range: it is to be corrected, not waited for.
    Invalid,
    Save,
    Route,
    InputsUnavailable,
    Running,
}

impl Blocked {
    fn words(self) -> String {
        match self {
            Blocked::Output => voice_ui::START_NEEDS_OUTPUT,
            Blocked::Mic => voice_ui::START_NEEDS_MIC,
            Blocked::Input => voice_ui::START_NEEDS_INPUT,
            Blocked::Setup => voice_ui::START_NEEDS_SETUP,
            Blocked::Rvc => voice_ui::START_NEEDS_RVC,
            Blocked::Invalid => voice_ui::INVALID_RVC_NUMBERS,
            Blocked::Save => voice_ui::START_NEEDS_SAVE,
            Blocked::Route => voice_ui::START_WAITING_ROUTE,
            Blocked::InputsUnavailable => voice_ui::START_INPUT_UNAVAILABLE,
            Blocked::Running => voice_ui::START_RUNNING,
        }
        .to_string()
    }
}

/// What the page knows when Start is drawn.
#[derive(Debug, Clone, Copy)]
pub struct StartInputs {
    /// The voice goes to a chosen output device (Windows), not the managed virtual microphone.
    pub to_device: bool,
    /// The route the voice goes out on is ready: an output device chosen, or the managed route.
    pub route_ready: bool,
    pub input_chosen: bool,
    pub complete: bool,
    pub needs_selection: bool,
    /// A number typed is out of its range.
    pub invalid: bool,
    pub saving: bool,
    pub state_known: bool,
    pub inputs_failed: bool,
    pub busy: bool,
}

/// The first thing Start waits for, in the shipping app's order.
pub fn blocked(inputs: StartInputs) -> Option<Blocked> {
    if !inputs.route_ready {
        return Some(if inputs.to_device { Blocked::Output } else { Blocked::Mic });
    }
    if !inputs.input_chosen {
        return Some(Blocked::Input);
    }
    if !inputs.complete {
        return Some(Blocked::Setup);
    }
    if inputs.needs_selection {
        return Some(Blocked::Rvc);
    }
    if inputs.invalid {
        return Some(Blocked::Invalid);
    }
    if inputs.saving {
        return Some(Blocked::Save);
    }
    if !inputs.state_known {
        return Some(Blocked::Route);
    }
    if inputs.inputs_failed {
        return Some(Blocked::InputsUnavailable);
    }
    inputs.busy.then_some(Blocked::Running)
}

/// An input the conversion can take: its id as the core gives it, and its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub id: Value,
    pub label: String,
}

impl Source {
    /// The id as one text, for the choice.
    pub fn key(&self) -> String {
        source_key(&self.id)
    }
}

fn source_key(id: &Value) -> String {
    match id {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn picker(name: &str) -> DialogKey {
    DialogKey::new(format!("rvc-{name}"))
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct RvcPage {
    writes: Writes,
    texts: Texts,
    /// The direct voice state as the core last said it.
    state: Value,
    state_read: RequestSlot,
    state_asked: Option<Instant>,
    sources: Vec<Source>,
    preferred: Option<String>,
    /// Why the inputs could not be listed, by the core's code.
    sources_failed: Option<String>,
    sources_read: RequestSlot,
    /// The input chosen on this page, by its key; none takes the one the core prefers.
    chosen: Option<String>,
    /// The id of the input chosen, kept apart from the list: an input that left the list since
    /// is still the one the switch and the hotkey ask for, and the core checks it then.
    chosen_id: Option<Value>,
    start: RequestSlot,
    /// Why the last start or stop was refused, in words.
    refusal: Option<String>,
    picker_missing: bool,
    shown: bool,
    /// A path chosen in a picker, or a text typed, that could not be sent yet (the conversation
    /// was starting, or another change was on its way): sent once it can be.
    held: Vec<Held>,
    /// The core's number of the state shown: an older answer does not replace it.
    observation: Option<u128>,
}

/// A change kept until it can be sent.
#[derive(Debug, Clone, PartialEq)]
enum Held {
    Picked(&'static str, Value),
    Typed(&'static str, String),
}

impl RvcPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The direct voice state, as the page has it, for a test.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, state: Value, sources: Vec<Source>) {
        self.state = state;
        self.sources = sources;
    }

    /// Once a frame while the page is shown: takes the core's answers and a path chosen in a
    /// picker, and reads the state again when a read is due. Returns how long until then.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, dialogs: &dyn DialogService, now: Instant) -> Option<Duration> {
        if !link.is_ready() {
            return None;
        }
        self.writes.poll(link);
        for (name, ..) in PATHS {
            match dialogs.take_outcome(&picker(name)) {
                Some(DialogOutcome::Picked(paths)) => {
                    if let Some(path) = paths.first() {
                        self.held.retain(|held| !matches!(held, Held::Picked(other, _) if *other == name));
                        self.held.push(Held::Picked(name, json!(path.to_string_lossy())));
                    }
                }
                Some(DialogOutcome::Unavailable) => self.picker_missing = true,
                Some(DialogOutcome::Cancelled) | None => {}
            }
        }
        if let Some(reply) = self.sources_read.poll(link) {
            match reply.outcome {
                Ok(answer) => {
                    let error = answer.get("error").and_then(Value::as_str).filter(|error| !error.is_empty());
                    self.sources_failed = error.map(str::to_owned);
                    self.sources = answer
                        .get("sources")
                        .and_then(Value::as_array)
                        .map(|sources| {
                            sources
                                .iter()
                                .filter_map(|source| {
                                    let id = source.get("id")?.clone();
                                    let label = source.get("label").and_then(Value::as_str).unwrap_or_default().to_owned();
                                    Some(Source { id, label })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    self.preferred = answer.get("preferred").filter(|preferred| !preferred.is_null()).map(source_key);
                }
                Err(error) => self.sources_failed = Some(error.error_code().unwrap_or("failed").to_owned()),
            }
        }
        self.deliver(link, config, now);
        if !self.shown {
            // Shown anew: the inputs are listed once.
            self.shown = true;
            self.sources_read.send_command(link, CoreCommand::GetDirectVoiceSources);
        }
        let due = self.state_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= STATE_EVERY);
        if due && !self.state_read.is_pending() {
            self.state_asked = Some(now);
            self.state_read.send_command(link, CoreCommand::GetDirectVoiceState);
        }
        Some(STATE_EVERY)
    }

    /// The page is no longer shown: a text typed and not saved yet is saved, as on leaving it,
    /// and the inputs are listed again when it is shown next.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        self.shown = false;
        let Some(link) = link else { return };
        for (id, typed) in self.texts.take_left() {
            self.save_typed(config, link, id, &typed);
        }
        if link.is_ready() {
            self.deliver(link, config, Instant::now());
        }
    }

    /// Whether a change was kept and is not sent yet: the screen keeps drawing until it is.
    pub fn holds(&self) -> bool {
        !self.held.is_empty()
    }

    /// Whether a change still waits for the core's answer, or was kept and is not sent yet; what
    /// was kept is sent as soon as it can be.
    pub fn waits(&mut self, config: &Config, link: &CoreLink) -> bool {
        // The answers are taken also after the core has ended: it answers what it did not
        // finish as ended, and the exit does not wait for those.
        self.writes.poll(link);
        if link.is_ready() {
            self.deliver(link, config, Instant::now());
        }
        self.writes.has_pending() || !self.held.is_empty()
    }

    /// Takes the answers to the changes and to the start, and sends what was kept once nothing
    /// holds it back, oldest first: while the page is shown, after it was left, and at exit.
    /// While something is kept, the state is read again when due, so that the end of a start
    /// is heard even with the page not shown.
    fn deliver(&mut self, link: &CoreLink, config: &Config, now: Instant) {
        self.writes.poll(link);
        if let Some(reply) = self.state_read.poll(link)
            && let Ok(state) = reply.outcome
        {
            self.take_state(state);
        }
        if let Some(reply) = self.start.poll(link) {
            match reply.outcome {
                Ok(state) => self.take_state(state),
                Err(error) => self.refusal = Some(crate::setting_rows::refusal_words(&error, &reply.endpoint)),
            }
        }
        if self.held.is_empty() {
            return;
        }
        if !self.busy() && !self.writes.is_pending(SETTINGS_ROW) {
            match self.held.remove(0) {
                Held::Picked(name, value) => {
                    if !self.save(config, link, name, value.clone()) {
                        self.held.insert(0, Held::Picked(name, value));
                    }
                }
                Held::Typed(id, typed) => self.save_typed(config, link, id, &typed),
            }
        } else if self.busy() && !self.shown {
            let due = self.state_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= STATE_EVERY);
            if due && !self.state_read.is_pending() {
                self.state_asked = Some(now);
                self.state_read.send_command(link, CoreCommand::GetDirectVoiceState);
            }
        }
    }

    /// Takes a state the core said, unless it is older than the one shown.
    fn take_state(&mut self, state: Value) {
        let observation = state.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse::<u128>().ok());
        if let (Some(new), Some(shown)) = (observation, self.observation)
            && new < shown
        {
            return;
        }
        self.observation = observation.or(self.observation);
        self.state = state;
    }

    /// The input chosen on this page, by its id as the core gives it; none while the page leaves
    /// it to the one the core prefers. The control panel's switch and the hotkey start with it.
    pub fn chosen_source(&self) -> Option<Value> {
        self.chosen.as_ref()?;
        self.chosen_id.clone()
    }

    /// The input picked in the choice, by its key: its id is kept with it.
    fn choose(&mut self, picked: String) {
        if let Some(source) = self.sources.iter().find(|source| source.key() == picked) {
            self.chosen_id = Some(source.id.clone());
        } else if self.chosen.as_ref() != Some(&picked) {
            // Nothing, or the one the core prefers while it is not listed.
            self.chosen_id = None;
        }
        self.chosen = Some(picked);
    }

    fn busy(&self) -> bool {
        let flag = |name: &str| self.state.get(name).and_then(Value::as_bool) == Some(true);
        flag("requested") || flag("pending") || flag("stopping") || self.start.is_pending()
    }

    /// The saved settings, as the core keeps them now: a change saved a moment ago is in them
    /// before the next read of the state.
    fn saved(&self, config: &Config) -> Value {
        self.writes.latest(SETTINGS_ROW).cloned().unwrap_or_else(|| with_defaults(&config.read_json(keys::DIRECT_VOICE_SETTINGS)))
    }

    /// Saves the whole settings with `name` set to `value`. False when it could not be sent now:
    /// the conversation is starting or running, or another change is on its way.
    fn save(&mut self, config: &Config, link: &CoreLink, name: &str, value: Value) -> bool {
        if self.busy() {
            return false;
        }
        let mut settings = self.saved(config);
        settings[name] = value;
        let parsed = Option::<DirectVoiceSettings>::from_request(&settings);
        self.writes.send_command(link, SETTINGS_ROW, CoreCommand::SetDirectVoiceSettings(parsed))
    }

    /// Saves what was typed into the field `id`, or says why not.
    fn save_typed(&mut self, config: &Config, link: &CoreLink, id: &'static str, typed: &str) {
        let (name, value) = match id {
            rows::PITCH => ("rvc_pitch", typed.trim().parse::<i64>().ok().filter(|pitch| (-24..=24).contains(pitch)).map(Value::from)),
            rows::INDEX_RATE => ("rvc_index_rate", typed.trim().parse::<f64>().ok().filter(|blend| (0.0..=1.0).contains(blend)).map(Value::from)),
            rows::PROTECT => ("rvc_protect", typed.trim().parse::<f64>().ok().filter(|x| (0.0..=0.5).contains(x)).map(Value::from)),
            rows::FILTER_RADIUS => ("rvc_filter_radius", typed.trim().parse::<u8>().ok().filter(|x| *x <= 7).map(Value::from)),
            rows::RMS_MIX_RATE => ("rvc_rms_mix_rate", typed.trim().parse::<f64>().ok().filter(|x| (0.0..=1.0).contains(x)).map(Value::from)),
            rows::THREADS => ("rvc_threads", typed.trim().parse::<i64>().ok().filter(|threads| (0..=MAX_THREADS).contains(threads)).map(Value::from)),
            _ => match PATHS.iter().find(|(_, row, ..)| *row == id) {
                Some((name, ..)) => (*name, Some(Value::from(typed.trim()))),
                None => return,
            },
        };
        let Some(value) = value else {
            let (min, max) = limits(id);
            let words = if id == rows::PROTECT { feedback::PROTECT_RANGE.to_string() } else if matches!(id, rows::INDEX_RATE | rows::RMS_MIX_RATE) { feedback::BLEND_RANGE.to_string() } else {
                tr!(feedback::INTEGER_RANGE, min = min.to_string(), max = max.to_string()).to_string()
            };
            self.texts.set_problem(id, Some(words));
            return;
        };
        if self.save(config, link, name, value) {
            self.texts.sent(id);
        } else {
            // Kept, and sent once nothing holds it back; the field keeps what was typed.
            self.held.retain(|held| !matches!(held, Held::Typed(other, _) if *other == id));
            self.held.push(Held::Typed(id, typed.to_owned()));
        }
    }

    /// Draws the page. Returns the page of the settings a pointer was pressed for.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, dialogs: &dyn DialogService) -> Option<PageId> {
        let mut open = None;
        let ready = link.is_some_and(CoreLink::is_ready);
        let saved = self.saved(config);
        let busy = self.busy();
        let saving = self.writes.is_pending(SETTINGS_ROW);
        let locked = !ready || busy;
        let status = Status::of(&self.state);
        let to_device = self.state.get("output_route").and_then(Value::as_str) == Some("device");
        let voice_settings = config.read_json(keys::VOICE_SETTINGS);
        let route_ready = if to_device {
            voice_settings.get("output_device").and_then(Value::as_str).is_some_and(|device| !device.is_empty())
        } else {
            voice_settings.get("routing").and_then(Value::as_str) == Some("managed")
        };
        let chosen = self.chosen.clone().or_else(|| self.preferred.clone());
        let source = chosen.as_ref().and_then(|key| self.sources.iter().find(|source| source.key() == *key)).cloned();

        page.section(ui, sections::RVC, |ui, page| {
            let group_hint = format!("{}\n{}", voice::VC_RVC_HINT, voice_ui::RVC_LATENCY_HINT);
            setting_group_with_hint(ui, theme, &own_text::PREPARATION.to_string(), Some(&group_hint), |ui| {
                if self.state.get("notice").and_then(Value::as_str) == Some("seed_vc_moved_to_rvc") {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Info} message={&voice_ui::SEED_VC_MOVED_TO_RVC.to_string()} />
                    });
                }
                // Choosing RVC is its own press: saving another field never switches the mode.
                let runtime_set = !saved["rvc_runtime"].as_str().unwrap_or_default().is_empty();
                let model_set = saved["rvc_model"].as_str().unwrap_or_default().to_ascii_lowercase().ends_with(".pth");
                let route_words = if to_device {
                    if route_ready { voice_ui::OUTPUT_READY } else { voice_ui::OUTPUT_UNREADY }
                } else if route_ready {
                    voice_ui::MIC_READY
                } else {
                    voice_ui::MIC_UNREADY
                };
                let missing = [
                    (!runtime_set, voice_ui::RUNTIME_UNSET),
                    (!model_set, speech_servers::MODEL_UNSET),
                    (!route_ready, route_words),
                ];
                let count = missing.iter().filter(|(needed, _)| *needed).count();
                segal_cpui::view!(ui, theme, {
                    <row class="w-full flex-wrap gap-sm items-center">
                        {
                            if status != Status::Failed {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={status.tone()} message={&status.words()} />
                                });
                            }
                            for (needed, key) in missing {
                                if needed {
                                    segal_cpui::components::state_chip(ui, theme, &key.to_string(), ReadoutTone::Warning);
                                }
                            }
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full items-end">
                                    <text class="text-description">{tr!(own_text::REMAINING, count = count)}</text>
                                </col>
                            });
                        }
                    </row>
                });
                if let Some(error) = self.state.get("error").and_then(Value::as_str).filter(|error| !error.is_empty()) {
                    let words = astarot_i18n::errors::notice_key(error)
                        .filter(|key| key.variables().is_empty())
                        .map_or_else(|| match error {
                            "model_missing" => own_text::MISSING_FILE.to_string(),
                            _ => voice::INPUT_FAILED.to_string(),
                        }, |key| key.to_string());
                    segal_cpui::components::status_banner(ui, theme, ReadoutTone::Failed, |ui| {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={&format!("{}: {words}", voice::INPUT_ERROR)} />
                        });
                    });
                }
                if !route_ready && self.state.get("observation_id").is_some() {
                    let words = (if to_device { voice::INPUT_REQUIRES_OUTPUT } else { voice::INPUT_REQUIRES_MANAGED }).to_string();
                    if to_device {
                        let tts = side_menu_labels::TTS.to_string();
                        if page_pointer(ui, theme, page, &voice_ui::OUTPUT_UNREADY.to_string(), Some(&words), &tts) {
                            open = Some(PageId::Tts);
                        }
                    } else {
                        setting_row_with_focus(ui, theme, &voice_ui::MIC_UNREADY.to_string(), Some(&words), |ui| {
                            let prepare = ui.row().w_fill().justify_end().children(|ui| {
                                let response = ui.button(voice::PREPARE_MICROPHONE.to_string()).small().outline().disabled(locked).aria_description(&words).response();
                                segal_cpui::tooltip(ui, theme, &response, &words);
                                response
                            });
                            if !locked { page.tab_stop(&prepare); }
                            if prepare.clicked()
                                && !locked
                                && let Some(link) = link
                            {
                                // Only the routing: the core keeps the other saved fields as they are.
                                Routing::Managed.write(link, &mut self.writes, "rvc.route");
                            }
                            prepare.focused()
                        });
                        if busy {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Info} message={&feedback::STOP_CONVERSION.to_string()} />
                            });
                        }
                        said_under(ui, theme, None, self.writes.refusal("rvc.route"));
                    }
                }
                // One's own model and runtime: the paths, typed or picked.
            });
            segal_cpui::view!(ui, theme, {
                <setting_group title={&own_text::MODEL_RUNTIME.to_string()}>
                    {
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full justify-end">
                                {
                                    let link = segal_cpui::text_link_if(ui, theme, &side_menu_labels::ADVANCED_SETTINGS.to_string(), Some(&own_text::SETUP_POINTER.to_string()), true);
                                    page.tab_stop(&link);
                                    if link.clicked() { open = Some(PageId::AdvancedSettings); }
                                }
                            </row>
                        });
                        for (name, id, label, extension, placeholder) in PATHS {
                            let placeholder = placeholder.to_string();
                            let label = label.to_string();
                            let saved_path = saved[name].as_str().unwrap_or_default().to_owned();
                            let (mut focused, mut submitted) = (false, false);
                            page.row(ui, id, 0.0, |ui, page| {
                                segal_cpui::components::compact_field_row(ui, theme, &label, None, |ui| {
                                    segal_cpui::view!(ui, theme, {
                                        <col class="w-full gap-xs">
                                            {
                                                segal_cpui::view!(ui, theme, {
                                                    <row class="w-full gap-xs items-center">
                                                        {
                                                            let spec = TextSpec { blocked: busy.then_some(feedback::STOP_CONVERSION), range: None, id, name: &label, description: None, saved: &saved_path, placeholder: Some(&placeholder), width: None, disabled: locked, pending: saving };
                                                            (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                                                            let words = if extension.is_some() { path_picker::CHOOSE_FILE } else { path_picker::CHOOSE_FOLDER }.to_string();
                                                            let pick_off = locked || !dialogs.is_available() || dialogs.is_pending(&picker(name));
                                                            let mut style = ui.theme();
                                                            let side = style.control_height;
                                                            style.spacing = 0.0;
                                                            let pick = ui.with_theme(style, |ui| {
                                                                ui.button("")
                                                                    .w(side)
                                                                    .icon(IconName::Folder)
                                                                    .outline()
                                                                    .disabled(pick_off)
                                                                    .aria_label([label.as_str(), words.as_str()].join(": "))
                                                                    .response()
                                                            });
                                                            segal_cpui::tooltip(ui, theme, &pick, &words);
                                                            if !pick_off {
                                                                page.tab_stop(&pick);
                                                            }
                                                            focused |= pick.focused();
                                                            if pick.clicked() && !pick_off {
                                                                let request = match extension {
                                                                    Some(extension) => PickRequest::new(PickKind::File).title(words.clone()).filter(FileFilter::new(extension, &[extension])),
                                                                    None => PickRequest::new(PickKind::Folder).title(words.clone()),
                                                                };
                                                                if dialogs.request(picker(name), request).is_err() && !dialogs.is_pending(&picker(name)) {
                                                                    self.picker_missing = true;
                                                                }
                                                            }
                                                        }
                                                    </row>
                                                });
                                                said_under(ui, theme, None, self.texts.problem(id));
                                            }
                                        </col>
                                    });
                                    focused
                                });
                            });
                            if let Some(typed) = self.texts.settle(id, &saved_path, focused, submitted)
                                && let Some(link) = link
                            {
                                self.save_typed(config, link, id, &typed);
                            }
                        }
                        if self.picker_missing {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Warning} message={&path_picker::FILE_PICKER_UNAVAILABLE.to_string()} />
                            });
                        }
                        if !numbers_valid(&saved) {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={&voice_ui::INVALID_RVC_NUMBERS.to_string()} />
                            });
                        }
                        if saved["rvc_index_rate"].as_f64().unwrap_or(0.0) > 0.0 && saved["rvc_index"].as_str().unwrap_or_default().is_empty() {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={&voice_ui::RVC_INDEX_REQUIRED.to_string()} />
                            });
                        }
                        // The input it converts.
                        let mut options: Vec<(String, String)> = vec![(String::new(), voice::SELECT_INPUT.to_string())];
                        if let Some(key) = &chosen
                            && source.is_none()
                        {
                            options.push((key.clone(), voice::DISCONNECTED.to_string()));
                        }
                        options.extend(self.sources.iter().map(|source| (source.key(), source.label.clone())));
                        let hint = if to_device { voice::INPUT_SELECTION_HINT_DEVICE } else { voice::INPUT_SELECTION_HINT };
                        let value = chosen.clone().unwrap_or_default();
                        let (picked, refresh) = listed_choice_row(
                            ui,
                            theme,
                            page,
                            ChoiceRow { blocked: busy.then_some(feedback::STOP_CONVERSION), id: rows::SOURCE, label: voice::INPUT_SOURCE, description: Some(hint), value: &value, options: &options, disabled: busy, refusal: None },
                            Again { words: voice::REFRESH_INPUTS, disabled: !ready || self.sources_read.is_pending() },
                        );
                        if let Some(picked) = picked {
                            self.choose(picked);
                        }
                        if refresh
                            && let Some(link) = link
                        {
                            self.sources_read.send_command(link, CoreCommand::GetDirectVoiceSources);
                        }
                        // Start and Stop, and what Start waits for.
                        if saved["rvc_device"] == "cpu" {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Warning} message={&voice_ui::RVC_CPU_LOAD_WARNING.to_string()} />
                            });
                        }
                    }
                </setting_group>
                <setting_group title={&astarot_i18n::keys::cpui::RVC_GROUP.to_string()}>
                    {
                        let why = blocked(StartInputs {
                            to_device,
                            route_ready,
                            input_chosen: source.is_some(),
                            complete: complete(&saved),
                            needs_selection: needs_selection(&saved),
                            invalid: self.texts_invalid(),
                            saving: saving || self.texts_changed() || !self.held.is_empty(),
                            state_known: status != Status::Unknown,
                            inputs_failed: self.sources_failed.is_some(),
                            busy,
                        });
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full flex-wrap gap-sm items-center">
                                {
                                    let start_off = !ready || why.is_some();
                                    let start = segal_cpui::widgets::named_primary(ui, &voice::INPUT_START.to_string(), &voice::INPUT_START.to_string(), start_off, true);
                                    if !start_off {
                                        page.tab_stop(&start);
                                    }
                                    if start.clicked()
                                        && !start_off
                                        && let (Some(link), Some(source)) = (link, &source)
                                    {
                                        self.refusal = None;
                                        if let Some(start) = DirectStart::new(&source.id, DirectMode::Converted, &start_options(&saved)) {
                                            self.start.send_command(link, CoreCommand::StartDirectVoice(start));
                                        }
                                    }
                                    // Stop stops the voice changer only: input forwarding, which another page
                                    // starts, is left running.
                                    let converted = self.state.get("mode").and_then(Value::as_str) == Some("converted");
                                    let running = self.state.get("active").and_then(Value::as_bool) == Some(true);
                                    let stop_off = !ready || !(self.start.is_pending() || (converted && (busy || running)));
                                    let stop = ui.button(voice::INPUT_STOP.to_string()).small().outline().disabled(stop_off).response();
                                    if !stop_off {
                                        page.tab_stop(&stop);
                                    }
                                    if stop.clicked()
                                        && !stop_off
                                        && let Some(link) = link
                                    {
                                        self.refusal = None;
                                        self.start.send_command(link, CoreCommand::StopDirectVoice);
                                    }
                                    if needs_selection(&saved) {
                                        let description = if busy { feedback::STOP_CONVERSION } else { voice_ui::SELECT_RVC_PENDING }.to_string();
                                            let button = ui.button(voice_ui::SELECT_RVC.to_string()).small().outline().disabled(locked).aria_description(&description).response();
                                            land(ui, page, rows::SELECT, &button, locked);
                                            if button.clicked()
                                                && !locked
                                                && let Some(link) = link
                                            {
                                                let mut selection = saved.clone();
                                                selection["mode"] = json!("converted");
                                                selection["engine"] = json!("rvc");
                                                let parsed = Option::<DirectVoiceSettings>::from_request(&selection);
                                                self.writes.send_command(link, SETTINGS_ROW, CoreCommand::SetDirectVoiceSettings(parsed));
                                            }
                                    }
                                    // What the conversion cannot run without, and where it is set up.
                                }
                            </row>
                        });
                        if let Some(why) = why.filter(|_| !busy) {
                            segal_cpui::view!(ui, theme, {
                                <text class="text-description text-muted">{why.words()}</text>
                            });
                        }
                        said_under(ui, theme, None, self.refusal.as_deref().or(self.writes.refusal(SETTINGS_ROW)));
                    }
                </setting_group>
            });
        });
        if saved["rvc_pitch"].as_f64().unwrap_or_default() != 0.0 || saved["rvc_index_rate"].as_f64().unwrap_or_default() != 0.0 {
            let words = tr!(astarot_i18n::keys::config_page::common::RVC_VALUES,
                pitch = saved["rvc_pitch"].to_string(), rate = saved["rvc_index_rate"].to_string()).to_string();
            segal_cpui::view!(ui, theme, {
                <text class="w-full text-secondary">{words}</text>
            });
        }
        // How the worker converts: read at Start, tuned rarely.
        page.advanced(ui, |ui, page| {
            page.section(ui, sections::RVC_WORKER, |ui, page| {
                let worker_hint = voice_ui::RVC_WORKER_HINT.to_string();
                setting_group_with_hint(ui, theme, &voice_ui::RVC_WORKER_TITLE.to_string(), Some(&worker_hint), |ui| {
                    for (name, id, label, placeholder) in [
                        ("rvc_pitch", rows::PITCH, voice::VC_RVC_PITCH, Some(range_placeholder(-24, 24))),
                        ("rvc_index_rate", rows::INDEX_RATE, voice::VC_RVC_INDEX_RATE, None),
                        ("rvc_protect", rows::PROTECT, voice::VC_RVC_PROTECT, None),
                        ("rvc_filter_radius", rows::FILTER_RADIUS, voice::VC_RVC_FILTER_RADIUS, None),
                        ("rvc_rms_mix_rate", rows::RMS_MIX_RATE, voice::VC_RVC_RMS_MIX_RATE, None),
                    ] {
                        self.number_row(ui, theme, page, config, link, name, id, label, &saved, locked, saving, placeholder);
                    }
                    let device_words = Key::find(&format!("voice.vc_rvc_device_{}", saved["rvc_device"].as_str().unwrap_or("auto")))
                        .map_or_else(|| saved["rvc_device"].as_str().unwrap_or("auto").to_owned(), |key| key.to_string());
                    let threads = match saved["rvc_threads"].as_u64() {
                        Some(threads) if threads > 0 => threads.to_string(),
                        _ => voice_ui::RVC_THREADS_AUTO.to_string(),
                    };
                    let highpass = if saved["rvc_highpass"].as_bool().unwrap_or(true) { voice_ui::RVC_HIGHPASS_ON } else { voice_ui::RVC_HIGHPASS_OFF }.to_string();
                    status_readout(
                        ui,
                        theme,
                        ReadoutTone::Info,
                        &tr!(voice_ui::RVC_WORKER_STATUS, device = device_words.as_str(), threads = threads.as_str(), highpass = highpass.as_str()).to_string(),
                    );
                    let devices: Vec<(String, String)> = ["auto", "cuda", "directml", "cpu"]
                        .into_iter()
                        .filter(|device| *device != "directml" || cfg!(windows) || saved["rvc_device"] == "directml")
                        .map(|device| (device.to_owned(), Key::find(&format!("voice.vc_rvc_device_{device}")).map_or(device.to_owned(), |key| key.to_string())))
                        .collect();
                    let device = saved["rvc_device"].as_str().unwrap_or("auto").to_owned();
                    if let Some(picked) = choice_row(
                        ui,
                        theme,
                        page,
                        ChoiceRow { blocked: busy.then_some(feedback::STOP_CONVERSION), id: rows::DEVICE, label: voice::VC_RVC_DEVICE, description: None, value: &device, options: &devices, disabled: locked, refusal: None },
                    ) && let Some(link) = link
                    {
                        self.save(config, link, "rvc_device", json!(picked));
                    }
                    // 0 is automatic, but an empty field is refused and does not mean automatic,
                    // so the range is what the empty field says.
                    self.number_row(ui, theme, page, config, link, "rvc_threads", rows::THREADS, voice::VC_RVC_THREADS, &saved, locked, saving, Some(range_placeholder(0, MAX_THREADS)));
                    let label = voice::VC_RVC_HIGHPASS.to_string();
                    let on = saved["rvc_highpass"].as_bool().unwrap_or(true);
                    let mut switch_resp = None;
                    let reason = busy.then(|| feedback::STOP_CONVERSION.to_string());
                    if let Some(words) = &reason {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={words} />
                        });
                    }
                    let interaction = setting_toggle_row(ui, theme, &label, reason.as_deref(), |ui| {
                        let mut shown = on;
                        let response = scaled_switch(ui, theme, &mut shown, "", SwitchOptions { disabled: locked, name: Some(&label), description: reason.as_deref(), at_row_end: true, ..SwitchOptions::default() });
                        land(ui, page, rows::HIGHPASS, &response, locked);
                        let focused = response.focused();
                        switch_resp = Some(response);
                        focused
                    });
                    if switch_resp.as_ref().is_some_and(|switch| interaction.toggle_switch(ui, switch, locked))
                        && let Some(link) = link
                    {
                        self.save(config, link, "rvc_highpass", json!(!on));
                    }
                    // The block length is set on the advanced page.
                    let pointer = advanced_settings::rvc_block_ms::LABEL.to_string();
                    let description = voice_ui::RVC_BLOCK_MS_POINTER.to_string();
                    if page_pointer(ui, theme, page, &pointer, Some(&description), &voice_ui::RVC_BLOCK_MS_ACTION.to_string()) {
                        open = Some(PageId::AdvancedSettings);
                    }
                });
            });
        });
        open
    }

    /// Whether a text typed waits to be saved: one that its check did not refuse.
    fn texts_changed(&self) -> bool {
        [rows::RUNTIME, rows::MODEL, rows::INDEX, rows::PITCH, rows::INDEX_RATE, rows::PROTECT, rows::FILTER_RADIUS, rows::RMS_MIX_RATE, rows::THREADS]
            .iter()
            .any(|id| self.texts.is_changed(id) && self.texts.problem(id).is_none())
    }

    /// Whether a number typed is out of its range, and was not sent.
    fn texts_invalid(&self) -> bool {
        [rows::PITCH, rows::INDEX_RATE, rows::PROTECT, rows::FILTER_RADIUS, rows::RMS_MIX_RATE, rows::THREADS].iter().any(|id| self.texts.problem(id).is_some())
    }

    #[allow(clippy::too_many_arguments)]
    fn number_row(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        name: &str,
        id: &'static str,
        label: Key,
        saved: &Value,
        locked: bool,
        saving: bool,
        placeholder: Option<String>,
    ) {
        let hint = match id {
            rows::PROTECT => Some(voice::VC_RVC_PROTECT_HINT.to_string()),
            rows::FILTER_RADIUS => Some(voice::VC_RVC_FILTER_RADIUS_HINT.to_string()),
            rows::RMS_MIX_RATE => Some(voice::VC_RVC_RMS_MIX_RATE_HINT.to_string()),
            _ => None,
        };
        let label = label.to_string();
        let shown = match &saved[name] {
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        };
        let (mut focused, mut submitted) = (false, false);
        setting_row_with_focus(ui, theme, &label, hint.as_deref(), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let spec = TextSpec { blocked: self.busy().then_some(feedback::STOP_CONVERSION), range: (!matches!(id, rows::PROTECT | rows::RMS_MIX_RATE)).then(|| limits(id)), id, name: &label, description: hint.as_deref(), saved: &shown, placeholder: placeholder.as_deref(), width: Some(120.0), disabled: locked, pending: saving };
                        (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                        if id == rows::THREADS { ui.text(feedback::AUTOMATIC).text_color(theme.palette.secondary_text); }
                        said_under(ui, theme, None, self.texts.problem(id));
                    }
                </col>
            });
            focused
        });
        if let Some(typed) = self.texts.settle(id, &shown, focused, submitted)
            && let Some(link) = link
        {
            self.save_typed(config, link, id, &typed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_input_chosen_is_kept_after_it_leaves_the_list() {
        let a = Source { id: json!({ "kind": "mic", "name": "A" }), label: "A".into() };
        let b = Source { id: json!({ "kind": "mic", "name": "B" }), label: "B".into() };
        let mut page = RvcPage::new();
        assert_eq!(page.chosen_source(), None, "none chosen: the core's preferred one");
        page.set_for_test(json!({}), vec![a.clone(), b.clone()]);
        page.choose(b.key());
        assert_eq!(page.chosen_source(), Some(b.id.clone()));
        // The list read again without B (unplugged): B is still the one asked for; the core
        // checks it against its own list when the voice changer starts.
        page.set_for_test(json!({}), vec![a.clone()]);
        assert_eq!(page.chosen_source(), Some(b.id.clone()));
        // Picked again as it shows, "disconnected": still B.
        page.choose(b.key());
        assert_eq!(page.chosen_source(), Some(b.id.clone()));
        // "Select an input": none.
        page.choose(String::new());
        assert_eq!(page.chosen_source(), None);
    }

    #[test]
    fn the_status_line_says_what_the_conversion_does() {
        assert_eq!(Status::of(&json!({})), Status::Unknown);
        assert_eq!(Status::of(&json!({ "observation_id": "1" })), Status::Stopped);
        assert_eq!(Status::of(&json!({ "observation_id": "1", "error": "vc_failed" })), Status::Failed);
        assert_eq!(Status::of(&json!({ "observation_id": "1", "pending": true })), Status::Pending);
        assert_eq!(Status::of(&json!({ "observation_id": "1", "active": true, "mode": "passthrough" })), Status::Active);
        assert_eq!(Status::of(&json!({ "observation_id": "1", "active": true, "mode": "converted", "conversion_state": "idle" })), Status::Idle);
        assert_eq!(Status::of(&json!({ "observation_id": "1", "active": true, "mode": "converted" })), Status::Ready);
        assert_eq!(Status::of(&json!({ "observation_id": "1", "active": true, "mode": "converted", "conversion_verified": true })), Status::Converting);
    }

    #[test]
    fn a_conversion_is_complete_with_a_runtime_a_model_and_numbers_in_range() {
        let base = with_defaults(&json!({ "rvc_runtime": "C:/rvc", "rvc_model": "voice.PTH" }));
        assert!(complete(&base));
        assert!(!complete(&with_defaults(&json!({ "rvc_model": "voice.pth" }))), "no runtime");
        assert!(!complete(&with_defaults(&json!({ "rvc_runtime": "C:/rvc", "rvc_model": "voice.onnx" }))), "not a .pth");
        let mut blend = base.clone();
        blend["rvc_index_rate"] = json!(0.5);
        assert!(!complete(&blend), "a blend needs an index");
        blend["rvc_index"] = json!("voice.index");
        assert!(complete(&blend));
        let mut pitch = base.clone();
        pitch["rvc_pitch"] = json!(25);
        assert!(!numbers_valid(&pitch) && !complete(&pitch));
        pitch["rvc_pitch"] = json!(1.5);
        assert!(!numbers_valid(&pitch), "a whole number");
    }

    #[test]
    fn choosing_rvc_is_needed_until_converted_rvc_is_saved() {
        assert!(needs_selection(&json!({ "mode": "passthrough", "engine": "rvc" })));
        assert!(needs_selection(&json!({})));
        assert!(!needs_selection(&json!({ "mode": "converted", "engine": "rvc" })));
    }

    #[test]
    fn start_waits_for_the_first_thing_missing_in_the_shipping_apps_order() {
        let all = StartInputs {
            to_device: true,
            route_ready: true,
            input_chosen: true,
            complete: true,
            needs_selection: false,
            invalid: false,
            saving: false,
            state_known: true,
            inputs_failed: false,
            busy: false,
        };
        assert_eq!(blocked(all), None);
        assert_eq!(blocked(StartInputs { route_ready: false, input_chosen: false, ..all }), Some(Blocked::Output));
        assert_eq!(blocked(StartInputs { route_ready: false, to_device: false, ..all }), Some(Blocked::Mic));
        assert_eq!(blocked(StartInputs { input_chosen: false, complete: false, ..all }), Some(Blocked::Input));
        assert_eq!(blocked(StartInputs { complete: false, needs_selection: true, ..all }), Some(Blocked::Setup));
        assert_eq!(blocked(StartInputs { needs_selection: true, ..all }), Some(Blocked::Rvc));
        assert_eq!(blocked(StartInputs { invalid: true, saving: true, ..all }), Some(Blocked::Invalid), "a value to correct is not waited for");
        assert_eq!(blocked(StartInputs { saving: true, ..all }), Some(Blocked::Save));
        assert_eq!(blocked(StartInputs { state_known: false, ..all }), Some(Blocked::Route));
        assert_eq!(blocked(StartInputs { inputs_failed: true, ..all }), Some(Blocked::InputsUnavailable));
        assert_eq!(blocked(StartInputs { busy: true, ..all }), Some(Blocked::Running));
    }

    #[test]
    fn an_older_state_does_not_replace_a_newer_one() {
        let mut page = RvcPage::new();
        page.take_state(json!({ "observation_id": "5", "active": false }));
        page.take_state(json!({ "observation_id": "4", "active": true }));
        assert_eq!(page.state["active"], false, "the read sent before the stop answered after it");
        page.take_state(json!({ "observation_id": "6", "active": true }));
        assert_eq!(page.state["active"], true);
    }

    #[test]
    fn start_sends_the_saved_settings_as_the_workers_options() {
        let options = start_options(&with_defaults(&json!({ "rvc_runtime": "C:/rvc", "rvc_model": "v.pth", "rvc_pitch": 12, "rvc_device": "cuda" })));
        assert_eq!(options["engine"], "rvc");
        assert_eq!(options["pitch"], 12);
        assert_eq!(options["device"], "cuda");
        assert_eq!(options["threads"], 0);
        assert_eq!(options["highpass"], true);
    }
}


fn limits(id: &str) -> (i64, i64) {
    match id {
        rows::PITCH => (-24, 24),
        rows::INDEX_RATE | rows::RMS_MIX_RATE => (0, 1),
        rows::FILTER_RADIUS => (0, 7),
        _ => (0, MAX_THREADS),
    }
}
