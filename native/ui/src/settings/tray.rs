//! What the tray says: the mark on its icon, the words over it and the lines of its menu. It is read
//! from the core and not from a window, for it is what there is to see while no window is.
use super::*;
use crate::node_graph::run_state::{CoreState, WorkflowRow, held_back};
use astarot_i18n::keys::{companion, node_graph::sidebar as words};
use astarot_platform::{TrayState, TrayWorkflow, TrayWorkflows};
use segal_cpui::ItemMark;

/// How often it is read while a window draws. Without one the voice's clock wakes the app every
/// second.
const READ_EVERY: Duration = Duration::from_millis(500);
/// How long after a workflow was turned on from the menu a failure is taken as one of that start.
const STARTS_WITHIN: Duration = Duration::from_secs(30);
/// The most workflows in the menu. The others are in the main window.
const LISTED: usize = 8;
/// The most letters of a name in the menu, which is as wide as its longest line.
const LETTERS: usize = 40;

#[derive(Debug, Default)]
pub(super) struct Tray {
    read_at: Option<Instant>,
    voice: Option<TrayVoice>,
    said: Said,
    /// When a workflow was turned on from the menu. What keeps a part of it from starting is told in
    /// a window, and one is opened for that.
    turned_on: Option<Instant>,
    /// The question before another workflow makes way is to be opened in the main window.
    pub asks: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Said {
    state: TrayState,
    tooltip: String,
    workflows: Option<TrayWorkflows>,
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
        stop_all: io_flow::STOP_ALL.to_string(),
        workflows: words::WORKFLOWS.to_string(),
        quit: companion::MENU_QUIT.to_string(),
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

/// The lines of the menu, in the order of the sidebar. The one that is on is always among them.
fn listed(rows: &[WorkflowRow], can_switch: impl Fn(&WorkflowRow) -> bool) -> Vec<TrayWorkflow> {
    let on = rows.iter().position(|row| row.run.on);
    let last = if on.is_some_and(|at| at >= LISTED) { LISTED - 1 } else { LISTED };
    rows.iter().enumerate().filter(|(at, _)| *at < last || Some(*at) == on).map(|(_, row)| TrayWorkflow {
        id: row.id,
        name: shortened(&row.name),
        on: row.run.on,
        can_switch: can_switch(row),
    }).collect()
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
        let said = self.tray_says(&controller, link.is_ready());
        let before = std::mem::replace(&mut self.tray.said, said.clone());
        if said.state == TrayState::Failed && !self.io_flow.switching() && self.input_starts.is_none() {
            self.tell_failed_start(now);
        }
        let tray = &self.platform.tray;
        if said.state != before.state {
            tray.set_state(said.state);
        }
        if said.tooltip != before.tooltip {
            tray.set_tooltip(&said.tooltip);
        }
        if said.workflows != before.workflows {
            tray.set_workflows(said.workflows);
        }
    }

    fn tray_says(&mut self, controller: &Arc<RealtimeController>, ready: bool) -> Said {
        let snap = controller.snapshot();
        let ended = snap.backend_exit_code.is_some();
        if !ready && !ended {
            return Said::default();
        }
        let core = controller.backend().core();
        let mut now = CoreState::read(controller, &snap, &held_back(core));
        now.audience.failed.extend(self.switches.refusal().map(|refusal| (refusal.feature, refusal.words())));
        let projects = self.io_flow.projects(controller, !self.io_flow.has_library());
        let observed = now.observed();
        let rows = observed.rows(&projects.saved);
        let Some(row) = rows.iter().find(|row| row.id == observed.current().id) else { return Said::default() };
        let can_switch = |row: &WorkflowRow| {
            let project = projects.saved.iter().find(|project| project.id == row.id);
            row.can_switch && !projects.busy && (row.run.on || project.is_none_or(|project| project.provider_matches(&now.default)))
        };
        let workflows = ready.then(|| TrayWorkflows {
            listed: listed(&rows, can_switch),
            can_stop_all: !projects.stopping && (observed.stop_failed || rows.iter().any(|row| row.run.on)),
        });
        Said { state: state_of(row.run.mark), tooltip: tooltip(row), workflows }
    }

    /// Turns on the workflow `id` from the menu, as its switch on the control panel does. What there
    /// is to ask or to tell of it is in a window, and one is opened for that.
    pub(super) fn turn_on_from_tray(&mut self, id: u64) -> CommandEffect {
        let Some(controller) = self.realtime.clone().filter(|controller| controller.link().is_ready()) else { return CommandEffect::None };
        // As its file is now: the menu may have been drawn a while ago.
        let projects = self.io_flow.projects(&controller, true);
        self.tray.read_at = None;
        let running = controller.backend().core().running_workflow();
        if projects.busy || running.is_some_and(|running| running.id == id) {
            return CommandEffect::None;
        }
        let project = if id == 0 { Some(projects.default) } else { projects.saved.into_iter().find(|project| project.id == id) };
        let Some(project) = project else { return CommandEffect::OpenControlPanel };
        self.io_flow.switch(&controller, ProjectAction::Apply(Box::new(project)));
        if self.io_flow.asks() {
            // One question at a time.
            self.node_graph.keep_editing();
            self.drop_stop_question(AskedIn::Main);
            self.tray.asks = true;
            return self.apply_command(AppCommand::ShowMainWindow);
        }
        if !self.io_flow.switching() {
            return CommandEffect::OpenControlPanel;
        }
        self.tray.turned_on = Some(Instant::now());
        self.platform.commands.wake();
        CommandEffect::None
    }

    /// Opens the control panel, which says why, where the start that did not go through was asked
    /// for from the menu.
    pub(super) fn tell_failed_start(&mut self, now: Instant) {
        if self.tray.turned_on.take().is_some_and(|at| now.saturating_duration_since(at) < STARTS_WITHIN) {
            self.platform.commands.send(AppCommand::OpenControlPanel);
        }
    }
}
