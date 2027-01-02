//! What the tray says: the mark on its icon, the words over it and the lines of its menu. It is read
//! from the core and not from a window, for it is what there is to see while no window is.
use super::*;
use crate::feature_switches::SwitchView;
use crate::node_graph::run_state::{CoreState, WorkflowRow, held_back};
use crate::node_graph::{feature_kinds, uses};
use astarot_i18n::keys::{companion, node_graph::sidebar as words};
use astarot_platform::{MAX_TRAY_PLUGIN_ACTIONS, TrayMic, TrayPluginAction, TrayRun, TrayState, TrayWorkflow};
use segal_cpui::ItemMark;

/// How often it is read while a window draws. Without one the voice's clock wakes the app every
/// second.
const READ_EVERY: Duration = Duration::from_millis(500);
/// How long after Mic input was turned on from the menu a failure is taken as one of that start.
const STARTS_WITHIN: Duration = Duration::from_secs(30);
/// The most letters of a name in the menu, which is as wide as its longest line.
const LETTERS: usize = 40;

#[derive(Debug, Default)]
pub(super) struct Tray {
    read_at: Option<Instant>,
    voice: Option<TrayVoice>,
    said: Said,
    /// When Mic input was turned on from the menu, until it is on or did not start.
    mic_asked: Option<Instant>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Said {
    state: TrayState,
    tooltip: String,
    run: Option<TrayRun>,
}

/// The tray menu's words in the UI language. What is also in a window has its name there.
pub fn tray_labels() -> TrayLabels {
    use astarot_i18n::keys::{io_flow, voice_ui};
    TrayLabels {
        open_main: companion::MENU_MAIN.to_string(),
        open_settings: companion::MENU_SETTINGS.to_string(),
        open_panel: companion::MENU_PANEL.to_string(),
        stop_talk: companion::MENU_TALK_AI_STOP.to_string(),
        stop_proxy: companion::MENU_TALK_AI_PROXY_STOP.to_string(),
        stop_speech: voice_ui::TOPBAR_STOP.to_string(),
        mute: voice_ui::MUTE_ROW.to_string(),
        mic: Feature::MicInput.label().to_string(),
        stop_all: io_flow::STOP_ALL.to_string(),
        workflow: companion::TRAY_WORKFLOW.to_string(),
        plugin_actions: companion::TRAY_PLUGIN_ACTIONS.to_string(),
        quit: companion::MENU_QUIT.to_string(),
        confirm_quit: companion::MENU_CONFIRM_QUIT.to_string(),
    }
}

fn state_of(mark: ItemMark) -> TrayState {
    match mark {
        ItemMark::Off => TrayState::Off,
        ItemMark::Stopped => TrayState::Idle,
        ItemMark::Starting => TrayState::Starting,
        ItemMark::Running => TrayState::Running,
        ItemMark::Attention => TrayState::Attention,
        ItemMark::Failed => TrayState::Failed,
    }
}

/// The name of the workflow, and under it what needs the user, or what runs of it.
fn tooltip(row: &WorkflowRow) -> String {
    let run = &row.run;
    let state = match run.mark {
        ItemMark::Off => Some(companion::TRAY_OFF),
        ItemMark::Starting => Some(words::STARTING),
        _ => run.line.alert.map(|alert| alert.words),
    };
    let mut lines = vec![row.name.clone()];
    lines.extend(state.map(|words| words.to_string()));
    if run.mark != ItemMark::Starting {
        lines.extend(run.line.words_of_what_counts());
    }
    if lines.len() == 1 {
        lines.extend(run.short.clone().or_else(|| run.detail.lines().next().map(str::to_owned)));
    }
    lines.join("\n")
}

fn shortened(name: &str) -> String {
    if name.chars().count() <= LETTERS {
        return name.to_owned();
    }
    name.chars().take(LETTERS - 1).chain(['…']).collect()
}

impl SettingsApp {
    /// Tells the tray what changed since it was last told.
    pub(super) fn tell_tray(&mut self, mut voice: TrayVoice, now: Instant) {
        let Some(link) = self.core_link.clone() else { return };
        let talk = link.talk_ai();
        if talk.allows(TalkAction::Stop) {
            voice.talk = Some((talk.generation, talk.mode == Some(crate::core_link::talk_ai::Mode::Proxy)));
        }
        if self.tray.voice.replace(voice) != Some(voice) {
            self.platform.tray.set_voice(Some(voice));
        }
        let due = self.tray.read_at.is_none_or(|at| now.saturating_duration_since(at) >= READ_EVERY);
        if !due || !self.platform.tray.is_available() {
            return;
        }
        let Some(controller) = self.realtime.clone() else { return };
        self.tray.read_at = Some(now);
        let said = self.tray_says(&controller, link.is_ready(), now);
        let before = std::mem::replace(&mut self.tray.said, said.clone());
        let tray = &self.platform.tray;
        if said.state != before.state {
            tray.set_state(said.state);
        }
        if said.tooltip != before.tooltip {
            tray.set_tooltip(&said.tooltip);
        }
        if said.run != before.run {
            tray.set_run(said.run);
        }
    }

    fn tray_says(&mut self, controller: &Arc<RealtimeController>, ready: bool, now: Instant) -> Said {
        let snap = controller.snapshot();
        let ended = snap.backend_exit_code.is_some();
        if !ready && !ended {
            return Said::default();
        }
        let core = controller.backend().core();
        let mut state = CoreState::read(controller, &snap, &held_back(core));
        let mic = self.switches.view(Feature::MicInput, &SwitchInputs { realtime: Some(&snap), muted: self.voice.state().muted() }, now);
        self.tell_failed_mic(&mic, state.audience.failed.iter().any(|(feature, _)| *feature == Feature::MicInput), now);
        state.audience.failed.extend(self.switches.refusal().map(|refusal| (refusal.feature, refusal.words())));
        let projects = self.io_flow.projects(controller, !self.io_flow.has_library());
        let observed = state.observed();
        // The tray reports the current route even when its library entry was deleted.
        let rows = observed.rows(&projects.saved, false);
        let current = observed.current();
        let Some(row) = rows.iter().find(|row| row.id == current.id) else { return Said::default() };
        let (hold, mic_on) = (self.capture_hold(), self.mic_is_on(&mic));
        let plugin_actions: Vec<TrayPluginAction> = if ready {
            core.active_plugin_actions()
                .into_iter()
                .take(MAX_TRAY_PLUGIN_ACTIONS)
                .map(|a| TrayPluginAction {
                    node_id: a.node_id,
                    action_id: a.action_id,
                    label: shortened(&a.label),
                })
                .collect()
        } else {
            Vec::new()
        };
        let run = ready.then(|| TrayRun {
            workflow: row.run.on.then(|| TrayWorkflow {
                id: row.id,
                name: shortened(&row.name),
                mic: uses(current, feature_kinds(Feature::MicInput)).then(|| TrayMic {
                    on: mic_on,
                    can_switch: mic.pressable() && !(mic.starts_capture() && (hold.log_folder || hold.mic_model)),
                }),
            }),
            can_stop_all: !projects.stopping && (observed.stop_failed || row.run.on),
            plugin_actions,
        });
        Said { state: state_of(row.run.mark), tooltip: tooltip(row), run }
    }

    /// Whether Mic input is on, or on its way there: what the menu shows, and a press then turns it off.
    fn mic_is_on(&self, view: &SwitchView) -> bool {
        self.mic_waits() || if view.pending { view.starting } else { view.on }
    }

    fn mic_waits(&self) -> bool {
        self.input_starts.as_ref().is_some_and(|starts| starts.inputs.contains(&Feature::MicInput))
    }

    /// Turns Mic input on or off from the menu. It starts as the inputs of a workflow do that was just
    /// turned on, once the core has said again what it misses: nothing kept that up to date while no
    /// window showed it.
    pub(super) fn set_mic_from_tray(&mut self, on: bool) -> CommandEffect {
        let Some(controller) = self.realtime.clone().filter(|controller| controller.link().is_ready()) else { return CommandEffect::None };
        let (now, snap, core) = (Instant::now(), controller.snapshot(), controller.backend().core());
        let inputs = SwitchInputs { realtime: Some(&snap), muted: self.voice.state().muted() };
        let view = self.switches.view(Feature::MicInput, &inputs, now);
        // The menu may have been drawn a while ago. The microphone does not turn on without the
        // workflow that the line was there for.
        let has_mic = || core.running_workflow().is_some_and(|project| uses(&project, feature_kinds(Feature::MicInput)));
        if self.mic_is_on(&view) == on || (on && !has_mic()) {
            return CommandEffect::None;
        }
        (self.tray.read_at, self.tray.mic_asked) = (None, on.then_some(now));
        if on {
            self.switches.read_again();
            let epoch = core.delivery_epoch();
            let starts = self.input_starts.take().filter(|starts| starts.epoch == epoch);
            let mut starts = starts.unwrap_or(InputStarts { epoch, inputs: Vec::new() });
            starts.inputs.insert(0, Feature::MicInput);
            self.input_starts = Some(starts);
        } else {
            if let Some(starts) = &mut self.input_starts {
                starts.inputs.retain(|input| *input != Feature::MicInput);
            }
            if view.on || view.pending {
                self.press_switch_with(Feature::MicInput, controller.link(), &inputs, now);
            }
        }
        self.platform.commands.wake();
        CommandEffect::None
    }

    /// Whether the start of Mic input that something keeps from going through was asked for from the
    /// menu. The control panel then opens and says why: nothing else shows it for a press out here.
    pub(super) fn tell_blocked_mic(&mut self) -> bool {
        let asked = self.tray.mic_asked.take().is_some();
        if asked {
            self.switches.explain(Feature::MicInput);
            self.platform.commands.send(AppCommand::OpenControlPanel);
        }
        asked
    }

    /// The same for a start that went out and failed.
    fn tell_failed_mic(&mut self, view: &SwitchView, failed: bool, now: Instant) {
        let Some(at) = self.tray.mic_asked else { return };
        let goes_on = self.mic_waits() || view.pending;
        if goes_on && now.saturating_duration_since(at) < STARTS_WITHIN {
            return;
        }
        self.tray.mic_asked = None;
        if failed && !goes_on && !view.on {
            self.platform.commands.send(AppCommand::OpenControlPanel);
        }
    }
}
