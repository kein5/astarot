//! The app inside VR: a launcher on the wrist with the inputs and the outputs, and the panel it
//! opens with the pages of the desktop's sidebar. This is what they show and do. The overlay says
//! where they hang and what the controllers do on them ([`astarot_core::vr_overlay::panes`]).
//!
//! Workflows and inputs are turned on and off as on the desktop, with its questions and through the
//! same [`IoFlow`] and [`FeatureSwitches`]: nothing here asks the core for more than a press on the
//! desktop does. What only the desktop asks for, such as a consent, stays there: what was not
//! agreed to yet is not turned on from here ([`io::chat`]).
mod canvas;
mod io;
mod launcher;
mod pages;
mod readouts;
mod tune;

use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::keys;
use astarot_core::controller::messages::plan::Project;
use astarot_core::plugin::PluginActionInfo;
use astarot_core::vr_overlay::panes::{Pane, PaneEvent, PaneInput, PaneView, PanelView, Picture};
use astarot_i18n::Key;
use astarot_i18n::keys::{companion, io_flow as flow_text, node_graph as ng, node_graph::sidebar as words};
use astarot_i18n::tr;
use cpui::{FontSet, IconName};
use segal_cpui::{ItemMark, SegalTheme};

use crate::caption_look::Log;
use crate::feature_switches::{Feature, FeatureSwitches, SwitchInputs};
use crate::io_flow::{FLOW_EVERY, InputStarts, IoFlow, ProjectAction};
use crate::io_log::IoLog;
use crate::node_graph::run_state::{CoreState, WorkflowRow, held_back};
use crate::notices::{Notice, NoticeTone, Notices};
use crate::realtime::RealtimeController;
use crate::resources_page::{ResourcesPage, ResourcesSnapshot};
use crate::setting_rows::Writes;
use crate::settings::stop_question::{CONFIRM_GUARD, armed_progress, what_stops};
use canvas::Canvas;
use io::{Io, IoView};
use launcher::{LauncherPage, LauncherPress};
use pages::{PANEL_RADIUS, PANEL_WIDTH, PanelPage, Press, panel_height};
use readouts::{LogRow, NoticeList, NoticeRow};
use tune::{Change, Tune};

/// How often the state is read while a page is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How often a workflow on its way on or off is carried on.
const SWITCH_EVERY: Duration = Duration::from_millis(30);
/// How long to wait for the controllers when there is nothing else to do. The app's end waits for
/// the turn that is under way.
const REST: Duration = Duration::from_millis(500);

/// The pages of the panel: those of the desktop's sidebar, and the notifications of its bottom bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Workflows,
    Log,
    Resources,
    Settings,
    Notices,
    /// Bounded, parameterless safe actions marked `vr_menu: true` by active resident plugins
    /// (ADR-034, Issue #2793). Registration, consent, update and removal remain desktop-only.
    PluginActions,
}

impl Page {
    const ALL: [Self; 5] = [Self::Workflows, Self::Log, Self::Resources, Self::Settings, Self::Notices];

    fn name(self) -> Key {
        match self {
            Self::Workflows => words::WORKFLOWS,
            Self::Log => words::LOG,
            Self::Resources => words::RESOURCES,
            Self::Settings => words::SETTINGS,
            Self::Notices => ng::NOTIFICATIONS,
            Self::PluginActions => words::PLUGIN_ACTIONS,
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Workflows => IconName::List,
            Self::Log => IconName::History,
            Self::Resources => IconName::Layers,
            Self::Settings => IconName::Settings,
            Self::Notices => IconName::Bell,
            Self::PluginActions => IconName::Code,
        }
    }
}

/// What the panel's page shows. The workflows are always there: the launcher has their mark.
#[derive(Debug, Clone, Default, PartialEq)]
enum Content {
    #[default]
    Workflows,
    Log(Vec<LogRow>),
    /// The readings are in [`PanelPage::memory`].
    Resources,
    Settings(Box<Tune>),
    Notices(Vec<NoticeRow>),
    PluginActions(Vec<PluginActionInfo>),
}

impl Content {
    fn page(&self) -> Page {
        match self {
            Self::Workflows => Page::Workflows,
            Self::Log(_) => Page::Log,
            Self::Resources => Page::Resources,
            Self::Settings(_) => Page::Settings,
            Self::Notices(_) => Page::Notices,
            Self::PluginActions(_) => Page::PluginActions,
        }
    }
}

/// All the pages show. They are drawn again when it changes.
#[derive(Debug, Clone, Default, PartialEq)]
struct Shown {
    language: &'static str,
    rows: Vec<WorkflowRow>,
    /// A start or a stop is on its way, from here or from the desktop.
    busy: bool,
    /// What there is to say under the rows.
    notices: Vec<Key>,
    applied: u64,
    /// The inputs, and then the outputs.
    ios: Vec<IoView>,
    /// The core does not run.
    offline: bool,
    /// A notification came since that page was last looked at.
    unread: bool,
    /// Active resident plugin actions explicitly marked `vr_menu: true` (Issue #2793).
    plugin_actions: Vec<PluginActionInfo>,
    content: Content,
}

impl Shown {
    /// The workflow the shared icon stands for, as in the sidebar: the one that is on, or the
    /// applied one while it is not known whether that runs.
    fn lead(&self) -> Option<&WorkflowRow> {
        self.rows.iter().find(|row| row.run.on)
            .or_else(|| self.rows.iter().find(|row| row.id == self.applied && row.run.mark == ItemMark::Failed))
    }
}

/// A question that waits to be asked on the panel (switching between two workflows).
#[derive(Debug, Default)]
struct Ask {
    switch: bool,
}

/// Where an inline 5-second Stop all confirmation is armed inside VR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArmedStopTarget {
    Launcher,
    WorkflowRow(u64),
}

/// Active inline 5-second Stop all confirmation inside VR.
#[derive(Debug, Clone)]
struct VrArmedStop {
    target: ArmedStopTarget,
    armed_at: Instant,
    /// Kept from the last look: the downloads cannot be read while they change.
    downloading: bool,
}

/// Snapshot drawn on the launcher's Stop all button or a workflow row while armed.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ArmedStopView {
    pub remaining: f32,
    pub confirmable: bool,
    pub next_repaint: Duration,
    /// First line of `what_stops(...)` (what will be stopped).
    pub targets: String,
    /// Optional second-line notice when file saving will end (`STOP_FILES_END`).
    pub file_notice: Option<String>,
    /// Press-again confirmation hint (`STOP_AGAIN_HINT`).
    pub hint: String,
    /// Full combined text for accessibility description and tooltips.
    pub detail: String,
}

/// What [`VrUi::turn`] leaves for the overlay to do.
#[derive(Debug, Default)]
pub struct Turn {
    pub pictures: Vec<(Pane, Picture)>,
    /// Open the panel before the eyes, or close it.
    pub panel: Option<bool>,
    /// Hide the captions for now, or show them again.
    pub captions_hidden: Option<bool>,
    /// How long until the next turn, unless a controller does something.
    pub wait: Duration,
}

pub struct VrUi {
    controller: Arc<RealtimeController>,
    fonts: FontSet,
    launcher: LauncherPage,
    launcher_canvas: Option<Canvas>,
    panel: PanelPage,
    panel_canvas: Option<Canvas>,
    view: PaneView,
    /// Counts what makes the pages look different.
    revision: u64,
    read_at: Option<Instant>,
    saved: Vec<Project>,
    default_deleted: bool,
    held: Vec<Feature>,
    files_read_at: Option<Instant>,
    /// The page the panel is on, or opens with.
    page: Page,
    /// Active inline 5-second confirmation for Stop all (launcher button or a workflow row).
    armed_stop: Option<VrArmedStop>,
    switches: FeatureSwitches,
    /// The inputs that wait for the core's answers since a workflow was turned on here.
    starts: Option<InputStarts>,
    epoch: u64,
    log: IoLog,
    heard: Notices,
    notices: NoticeList,
    plugin_action_notices: Arc<std::sync::Mutex<Vec<Notice>>>,
    resources: ResourcesPage,
    writes: Writes,
    /// Which captions the settings are about, once that was chosen.
    log_edited: Option<Log>,
}

impl VrUi {
    pub fn new(controller: Arc<RealtimeController>, fonts: FontSet) -> Self {
        let theme = theme_of(&controller);
        let shown = Arc::new(Shown::default());
        let launcher = LauncherPage::new(theme, Arc::clone(&shown));
        let memory = ResourcesSnapshot::default();
        let panel = PanelPage { theme, shown, memory, controller: Arc::clone(&controller), flow: IoFlow::new(), ask: Ask::default(), armed_stop: None, pressed: None };
        Self {
            controller, fonts, launcher, launcher_canvas: None, panel, panel_canvas: None,
            view: PaneView::default(), revision: 0,
            read_at: None, saved: Vec::new(), default_deleted: false, held: Vec::new(), files_read_at: None,
            page: Page::default(), armed_stop: None, switches: FeatureSwitches::new(), starts: None, epoch: 0,
            log: IoLog::default(), heard: Notices::new(), notices: NoticeList::default(),
            plugin_action_notices: Arc::new(std::sync::Mutex::new(Vec::new())),
            resources: ResourcesPage::new(), writes: Writes::new(), log_edited: None,
        }
    }

    /// Carries on what is under way and draws what changed. `view` is how the pages stand and
    /// `events` what the controllers did on them since the last turn.
    pub fn turn(&mut self, view: PaneView, events: &[PaneEvent], now: Instant) -> Turn {
        if self.panel.flow.switching() && !self.panel.flow.finish_switch(&self.controller) {
            self.starts = self.panel.flow.take_starts();
            self.look_again();
            self.controller.wake_windows();
        }
        let mut turn = Turn::default();
        self.listen();
        // Also while nobody looks at the settings: a change that was answered is no longer waited for.
        if self.writes.poll(self.controller.link()) {
            self.look_again();
        }
        self.press_waiting(now, &mut turn);
        self.start_inputs(now, &mut turn);
        let before = std::mem::replace(&mut self.view, view);
        if (before.panel == PanelView::Closed) != (view.panel == PanelView::Closed) {
            self.revision += 1;
        }
        if view.panel == PanelView::Closed {
            self.close_panel();
        }
        if view.connected {
            let looked_at = |view: PaneView| view.launcher || view.panel == PanelView::Open { in_sight: true };
            if looked_at(view) && !looked_at(before) {
                self.look_again();
            }
            // The launcher has a picture before it is looked at for the first time.
            if (looked_at(view) || self.launcher_canvas.is_none()) && self.read_at.is_none_or(|at| now.saturating_duration_since(at) >= LOOK_EVERY) {
                self.read(now);
            }
            self.sync_armed_stop(now);
            self.draw_launcher(events, now, &mut turn);
            self.draw_panel(events, now, &mut turn);
            turn.wait = if looked_at(view) { LOOK_EVERY } else { REST };
            // A page that nobody looks at is not drawn, so its time does not count.
            let pages = [(view.launcher, &self.launcher_canvas), (view.panel == PanelView::Open { in_sight: true }, &self.panel_canvas)];
            for wake in pages.into_iter().filter(|(looked_at, _)| *looked_at).filter_map(|(_, canvas)| canvas.as_ref()?.wake()) {
                turn.wait = turn.wait.min(wake.saturating_duration_since(now));
            }
        } else {
            self.launcher_canvas = None;
            turn.wait = REST;
        }
        if self.panel.flow.switching() || self.starts.is_some() || self.switches.is_waiting() || self.writes.has_pending() {
            turn.wait = turn.wait.min(SWITCH_EVERY);
        }
        turn
    }

    /// Reads what the core said since, also while nobody looks: the log and the notifications are
    /// there with the time they came once somebody does.
    fn listen(&mut self) {
        let link = self.controller.link();
        self.heard.poll(link);
        let said: Vec<_> = self.heard.take_history().collect();
        self.log.poll(link, self.heard.seq(), &said);
        self.log.speech_stopped(self.controller.last_stop().silent_from());
        self.notices.add(self.heard.take());
        let drained: Vec<Notice> = self
            .plugin_action_notices
            .lock()
            .map(|mut pending| pending.drain(..).collect())
            .unwrap_or_default();
        if !drained.is_empty() {
            self.notices.add(drained);
            self.look_again();
        }
    }

    fn look_again(&mut self) {
        self.read_at = None;
        self.files_read_at = None;
    }

    fn close_panel(&mut self) {
        if self.panel_canvas.take().is_some() {
            // A question that was not answered is taken back.
            self.drop_question();
            self.disarm_stop_if(|target| matches!(target, ArmedStopTarget::WorkflowRow(_)));
            self.resources.left();
        }
    }

    fn drop_question(&mut self) {
        self.panel.ask = Ask::default();
        self.panel.flow.forget_question();
    }

    /// The panel is to be drawn on a new canvas, which knows no question that stood on the last.
    fn renew_panel(&mut self) {
        let page = &mut self.panel;
        page.ask.switch |= page.flow.asks();
        self.panel_canvas = None;
    }

    fn disarm_stop(&mut self) {
        if self.armed_stop.take().is_some() || self.launcher.armed_stop.is_some() || self.panel.armed_stop.is_some() {
            self.launcher.armed_stop = None;
            self.panel.armed_stop = None;
            self.revision += 1;
        }
    }

    fn disarm_stop_if(&mut self, pred: impl FnOnce(ArmedStopTarget) -> bool) {
        if self.armed_stop.as_ref().is_some_and(|armed| pred(armed.target)) {
            self.disarm_stop();
        }
    }

    fn arm_stop(&mut self, target: ArmedStopTarget, now: Instant) {
        if self.panel.shown.offline || self.panel.shown.busy {
            return;
        }
        self.drop_question();
        let downloading = self.controller.backend().core().workflow_downloads_idle().is_some_and(|idle| !idle);
        self.armed_stop = Some(VrArmedStop { target, armed_at: now, downloading });
        self.revision += 1;
        self.sync_armed_stop(now);
    }

    fn sync_armed_stop(&mut self, now: Instant) {
        let Some(mut armed) = self.armed_stop.take() else {
            self.launcher.armed_stop = None;
            self.panel.armed_stop = None;
            return;
        };
        let invalid_target = match armed.target {
            ArmedStopTarget::Launcher => false,
            ArmedStopTarget::WorkflowRow(id) => {
                self.view.panel == PanelView::Closed
                    || self.page != Page::Workflows
                    || !self.panel.shown.rows.iter().any(|row| row.id == id)
            }
        };
        if self.panel.shown.offline || self.panel.shown.busy || invalid_target {
            self.launcher.armed_stop = None;
            self.panel.armed_stop = None;
            self.revision += 1;
            return;
        }
        let Some(progress) = armed_progress(now, armed.armed_at, self.panel.theme.motion.reduced) else {
            self.launcher.armed_stop = None;
            self.panel.armed_stop = None;
            self.revision += 1;
            return;
        };
        let core = self.controller.backend().core();
        if let Some(idle) = core.workflow_downloads_idle() {
            armed.downloading = !idle;
        }
        let detail = what_stops(core, armed.downloading);
        let mut lines = detail.lines();
        let targets = lines.next().unwrap_or_default().to_owned();
        let file_notice = {
            let rest: Vec<&str> = lines.collect();
            (!rest.is_empty()).then(|| rest.join("\n"))
        };
        let hint = astarot_i18n::keys::vr_pages::STOP_AGAIN_HINT.to_string();
        let vr_detail = if detail.is_empty() {
            hint.clone()
        } else {
            format!("{detail}\n{hint}")
        };
        let view = ArmedStopView {
            remaining: progress.remaining,
            confirmable: progress.confirmable,
            next_repaint: progress.next_repaint,
            targets,
            file_notice,
            hint,
            detail: vr_detail,
        };
        match armed.target {
            ArmedStopTarget::Launcher => {
                self.launcher.armed_stop = Some(view);
                self.panel.armed_stop = None;
            }
            ArmedStopTarget::WorkflowRow(id) => {
                self.launcher.armed_stop = None;
                self.panel.armed_stop = Some((id, view));
            }
        }
        self.armed_stop = Some(armed);
    }

    fn confirm_armed_stop(&mut self, target: ArmedStopTarget, now: Instant) {
        let past_guard = self.armed_stop.as_ref().is_some_and(|armed| {
            armed.target == target && now.saturating_duration_since(armed.armed_at) >= CONFIRM_GUARD
        });
        if !past_guard {
            return;
        }
        self.disarm_stop();
        if self.panel.shown.offline || self.panel.shown.busy {
            return;
        }
        self.panel.flow.switch(&self.controller, ProjectAction::StopAll);
        self.controller.wake_windows();
    }

    // ---- what is so --------------------------------------------------------------------

    fn read(&mut self, now: Instant) {
        self.read_at = Some(now);
        let controller = Arc::clone(&self.controller);
        let core = controller.backend().core();
        let snap = controller.snapshot();
        if self.files_read_at.is_none_or(|at| now.saturating_duration_since(at) >= FLOW_EVERY) {
            self.files_read_at = Some(now);
            self.saved = core.workflow_library().0;
            self.default_deleted = core.default_workflow_deleted(0);
            self.held = held_back(core);
        }
        let state = CoreState::read(&controller, &snap, &self.held);
        let observed = state.observed();
        let (offline, stop_failed) = (observed.offline, observed.stop_failed);
        let ios = {
            let inputs = SwitchInputs { realtime: Some(&snap), muted: false };
            {
                let _no_stop = controller.hold_stops();
                self.poll_switches(&inputs, now);
            }
            let (switches, writes, audience, captions_hidden) = (&self.switches, &self.writes, observed.audience, self.view.captions_hidden);
            let chat = io::chat(core.config(), observed.default, observed.applied.unwrap_or(observed.default));
            io::Reading { controller: &controller, switches, inputs: &inputs, audience, writes, chat, captions_hidden, offline, now }.all()
        };
        let rows = observed.rows(&self.saved, self.default_deleted);
        let busy = state.files.stopping || self.panel.flow.switching();
        // A press that was refused does not hide that something may still be running.
        let notices = if busy {
            vec![flow_text::STOPPING]
        } else {
            let refused = self.panel.flow.refused().then_some(flow_text::INVALID_PROJECT);
            refused.into_iter().chain(stop_failed.then_some(flow_text::STOP_FAILED)).collect()
        };
        let plugin_actions: Vec<PluginActionInfo> = if offline {
            Vec::new()
        } else {
            core.active_plugin_actions()
                .into_iter()
                .filter(|action| action.vr_menu)
                .collect()
        };
        let shown = Shown {
            language: astarot_i18n::language(),
            rows,
            busy,
            notices,
            applied: observed.applied_id(),
            ios,
            offline,
            content: self.content(now, &plugin_actions),
            unread: self.notices.unread,
            plugin_actions,
        };
        let theme = theme_of(&controller);
        if theme != self.panel.theme {
            (self.launcher.theme, self.panel.theme) = (theme, theme);
            self.launcher_canvas = None;
            self.renew_panel();
        }
        if shown != *self.panel.shown {
            self.panel.shown = Arc::new(shown);
            self.launcher.shown = Arc::clone(&self.panel.shown);
            self.revision += 1;
        }
    }

    /// What the open page shows. The workflows are read for the launcher too.
    fn content(&mut self, now: Instant, plugin_actions: &[PluginActionInfo]) -> Content {
        let looked_at = self.view.panel == PanelView::Open { in_sight: true };
        let link = Arc::clone(self.controller.link());
        match self.page {
            Page::Workflows => Content::Workflows,
            Page::Log => Content::Log(readouts::log_rows(&self.log, now)),
            Page::Resources => {
                if looked_at {
                    self.resources.poll(&link, now);
                }
                self.panel.memory = self.resources.snapshot(&self.controller.config(), Some(&link));
                // The readings have no number of their own. Drawn the same, they make no picture.
                self.revision += 1;
                Content::Resources
            }
            Page::Settings => {
                let core = self.controller.backend().core();
                let log = self.log_edited.unwrap_or_else(|| tune::first_log(core.config()));
                Content::Settings(Box::new(Tune::read(core, log, &self.writes)))
            }
            Page::Notices => {
                self.notices.unread &= !looked_at;
                Content::Notices(self.notices.rows())
            }
            Page::PluginActions => Content::PluginActions(plugin_actions.to_vec()),
        }
    }

    // ---- the inputs and the outputs ----------------------------------------------------

    /// A press on an input or an output of the launcher.
    fn press_io(&mut self, io: Io, now: Instant, turn: &mut Turn) {
        if io == Io::Captions {
            let config = self.controller.config();
            if config.read(keys::OVERLAY_SMALL_LOG) || config.read(keys::OVERLAY_LARGE_LOG) {
                turn.captions_hidden = Some(!self.view.captions_hidden);
                self.view.captions_hidden = !self.view.captions_hidden;
            } else {
                // There is nothing to hide: the settings turn them on.
                self.open_page(Page::Settings, turn);
            }
        } else if let Some(feature) = io.feature() {
            let controller = Arc::clone(&self.controller);
            let _no_stop = controller.hold_stops();
            self.press_switch(feature, now, turn);
        } else {
            self.press_chat(turn);
        }
    }

    /// Whether messages go to VRChat is a setting, the same as on the desktop.
    fn press_chat(&mut self, turn: &mut Turn) {
        let core = self.controller.backend().core();
        let (default, applied) = (core.default_project(), core.active_project());
        match io::chat(core.config(), &default, applied.as_ref().unwrap_or(&default)) {
            Ok(on) => {
                let on = !self.writes.switch_value(io::CHAT, on);
                self.writes.send_command(
                    self.controller.link(),
                    io::CHAT,
                    astarot_core::dispatch::CoreCommand::SetSwitch {
                        switch: astarot_core::dispatch::CoreSwitch::SendMessageToVrc,
                        enabled: on,
                    },
                );
            }
            Err(why) => self.tell_why("switch_blocked:chatbox".to_owned(), why, turn),
        }
    }

    /// Why a press did not turn something on, on the page of the notifications.
    fn tell_why(&mut self, key: String, text: String, turn: &mut Turn) {
        self.notices.add([Notice { tone: NoticeTone::Warning, text, key, sticky: false, replaces: None }]);
        self.open_page(Page::Notices, turn);
    }

    /// Takes the core's answers. The voice changer starts in two steps, and the second goes out
    /// here when the first is answered: the caller holds the stops, so that one from the desktop
    /// comes before this and takes the start back, or after it.
    fn poll_switches(&mut self, inputs: &SwitchInputs<'_>, now: Instant) {
        let epoch = self.controller.backend().core().delivery_epoch();
        if self.epoch != epoch {
            self.epoch = epoch;
            self.switches.cancel_project_starts();
        }
        self.switches.poll(self.controller.link(), now, inputs);
    }

    /// The same press as on the control panel's switch, with its rules. The caller holds the stops.
    fn press_switch(&mut self, feature: Feature, now: Instant, turn: &mut Turn) {
        let controller = Arc::clone(&self.controller);
        let snap = controller.snapshot();
        let inputs = SwitchInputs { realtime: Some(&snap), muted: false };
        self.poll_switches(&inputs, now);
        let view = self.switches.view(feature, &inputs, now);
        let hold = controller.capture_hold();
        let why = if let Some(block) = view.block.as_ref().filter(|_| self.switches.is_known()) {
            Some(block.words())
        } else if !view.starts_capture() {
            None
        } else if hold.mic_model && feature == Feature::MicInput {
            Some(astarot_i18n::keys::cpui::settings::translation::APPLYING.to_string())
        } else {
            hold.log_folder.then(|| astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string())
        };
        if let Some(text) = why {
            self.tell_why(format!("switch_blocked:{}", feature.id()), text, turn);
        } else {
            self.switches.press(feature, controller.link(), Some(&controller), &inputs, now);
            controller.wake_windows();
        }
    }

    /// Makes the presses that waited for the core's first answers, unless everything was stopped
    /// since.
    fn press_waiting(&mut self, now: Instant, turn: &mut Turn) {
        // A stop from the desktop comes before what is read here or after what is started below,
        // never between them.
        let controller = Arc::clone(&self.controller);
        let _no_stop = controller.hold_stops();
        if !self.switches.is_waiting() {
            return;
        }
        let snap = controller.snapshot();
        let inputs = SwitchInputs { realtime: Some(&snap), muted: false };
        self.poll_switches(&inputs, now);
        for feature in self.switches.take_queued(&inputs, now) {
            self.press_switch(feature, now, turn);
        }
        self.look_again();
    }

    /// Starts the inputs of the workflow that was turned on here, as the desktop does for one of
    /// its own, once the core has said what each of them misses.
    fn start_inputs(&mut self, now: Instant, turn: &mut Turn) {
        if self.starts.is_none() {
            return;
        }
        // A stop from the desktop comes before the check of the epoch or after the starts.
        let controller = Arc::clone(&self.controller);
        let _no_stop = controller.hold_stops();
        let snap = controller.snapshot();
        let inputs = SwitchInputs { realtime: Some(&snap), muted: false };
        self.poll_switches(&inputs, now);
        let core = controller.backend().core();
        let can_ask = InputStarts::can_ask(core, &self.switches);
        let Some(wanted) = InputStarts::due(&mut self.starts, core.delivery_epoch(), can_ask) else { return };
        let (start, blocked) = self.switches.startable(&wanted, &inputs, now);
        for feature in start {
            self.press_switch(feature, now, turn);
        }
        // The workflow is on, so its page stays. The dot on the button of the notifications tells
        // that there is something to read.
        self.notices.add(blocked.into_iter().map(|(feature, text)| Notice {
            tone: NoticeTone::Warning, text, key: format!("switch_blocked:{}", feature.id()), sticky: false, replaces: None,
        }).collect::<Vec<_>>());
        self.look_again();
    }

    // ---- the pages ---------------------------------------------------------------------

    fn is_seen(&self) -> bool {
        self.view.panel == PanelView::Open { in_sight: true }
    }

    /// A page's button: the one that is open closes the panel.
    fn press_page(&mut self, page: Page, turn: &mut Turn) {
        if self.is_seen() && self.page == page {
            turn.panel = Some(false);
        } else {
            self.open_page(page, turn);
        }
    }

    /// Shows `page` where the panel hangs. One the user turned away from comes back before the
    /// eyes.
    fn open_page(&mut self, page: Page, turn: &mut Turn) {
        if self.page != page {
            if self.page == Page::Resources {
                self.resources.left();
            }
            self.page = page;
            self.drop_question();
            self.disarm_stop_if(|target| matches!(target, ArmedStopTarget::WorkflowRow(_)));
            self.panel_canvas = None;
        }
        if !self.is_seen() {
            turn.panel = Some(true);
        }
    }

    fn draw_launcher(&mut self, events: &[PaneEvent], now: Instant, turn: &mut Turn) {
        if self.launcher_canvas.is_none() {
            self.launcher_canvas = Canvas::new(launcher::SIZE, 0., &self.launcher.theme, &self.fonts).ok();
        }
        let due = self.launcher_canvas.as_ref().is_some_and(|canvas| canvas.is_due(self.revision, self.view.launcher, now));
        let inputs = events.iter().filter(|event| event.pane == Pane::Launcher).map(|event| Some(event.input));
        for input in due.then_some(None).into_iter().chain(inputs) {
            let Some(press) = self.step_launcher(input, now) else { continue };
            match press {
                LauncherPress::Page(page) => {
                    self.disarm_stop();
                    self.press_page(page, turn);
                }
                LauncherPress::StopAll => self.arm_stop(ArmedStopTarget::Launcher, now),
                LauncherPress::ConfirmStopAll => self.confirm_armed_stop(ArmedStopTarget::Launcher, now),
                LauncherPress::Io(io) => {
                    self.disarm_stop();
                    self.press_io(io, now, turn);
                }
            }
            self.look_again();
            self.read(now);
            self.sync_armed_stop(now);
            self.step_launcher(None, now);
        }
        turn.pictures.extend(self.launcher_canvas.as_mut().and_then(Canvas::take_picture).map(|picture| (Pane::Launcher, picture)));
    }

    fn step_launcher(&mut self, input: Option<PaneInput>, now: Instant) -> Option<LauncherPress> {
        self.launcher.open = (self.view.panel != PanelView::Closed).then_some(self.page);
        let canvas = self.launcher_canvas.as_mut()?;
        match input {
            Some(input) => canvas.feed(&mut self.launcher, input, now),
            None => canvas.draw(&mut self.launcher, now),
        }
        canvas.drawn = Some(self.revision);
        self.launcher.pressed.take()
    }

    fn draw_panel(&mut self, events: &[PaneEvent], now: Instant, turn: &mut Turn) {
        let PanelView::Open { in_sight } = self.view.panel else { return };
        let size = (PANEL_WIDTH, panel_height(self.page, self.panel.shown.rows.len()));
        if self.panel_canvas.as_ref().is_none_or(|canvas| canvas.size() != size) {
            self.renew_panel();
            self.panel_canvas = Canvas::new(size, PANEL_RADIUS, &self.panel.theme, &self.fonts).ok();
        }
        let due = self.panel_canvas.as_ref().is_some_and(|canvas| canvas.is_due(self.revision, in_sight, now));
        let inputs = events.iter().filter(|event| event.pane == Pane::Panel).map(|event| Some(event.input));
        for input in due.then_some(None).into_iter().chain(inputs) {
            let switching = self.panel.flow.switching();
            let press = self.step_panel(input, now);
            let did_press = press.is_some();
            if let Some(press) = press {
                self.pressed(press, now, turn);
            }
            if did_press || self.panel.flow.switching() != switching {
                if turn.panel == Some(false) {
                    return;
                }
                self.look_again();
                self.read(now);
                self.sync_armed_stop(now);
                self.step_panel(None, now);
                self.controller.wake_windows();
            }
        }
        turn.pictures.extend(self.panel_canvas.as_mut().and_then(Canvas::take_picture).map(|picture| (Pane::Panel, picture)));
    }

    fn step_panel(&mut self, input: Option<PaneInput>, now: Instant) -> Option<Press> {
        let canvas = self.panel_canvas.as_mut()?;
        match input {
            Some(input) => canvas.feed(&mut self.panel, input, now),
            None => canvas.draw(&mut self.panel, now),
        }
        canvas.drawn = Some(self.revision);
        self.panel.pressed.take()
    }

    fn pressed(&mut self, press: Press, now: Instant, turn: &mut Turn) {
        self.panel.flow.forget_question();
        match press {
            Press::Close => {
                self.disarm_stop_if(|target| matches!(target, ArmedStopTarget::WorkflowRow(_)));
                turn.panel = Some(false);
            }
            Press::Change(Change::Edit(log)) => self.log_edited = Some(log),
            Press::Change(change) => {
                if Tune::send(change, self.controller.link(), &mut self.writes) && self.view.captions_hidden {
                    // What was changed is to be seen.
                    turn.captions_hidden = Some(false);
                }
            }
            // Turning one off stops everything, as on the desktop, so it arms inline 5s confirmation.
            Press::Switch(id, false) => self.arm_stop(ArmedStopTarget::WorkflowRow(id), now),
            Press::ConfirmStopAll(id) => self.confirm_armed_stop(ArmedStopTarget::WorkflowRow(id), now),
            Press::Switch(id, true) => {
                self.disarm_stop();
                let project = if id == 0 {
                    Some(self.controller.backend().core().default_project())
                } else {
                    self.saved.iter().find(|project| project.id == id).cloned()
                };
                if let Some(project) = project {
                    self.panel.flow.switch(&self.controller, ProjectAction::Apply(Box::new(project)));
                    // Unless it starts or was refused, something else runs that is stopped first.
                    self.panel.ask.switch = !self.panel.flow.switching();
                }
            }
            Press::PluginAction(action) => {
                self.disarm_stop();
                let core = Arc::clone(self.controller.backend().core());
                let inbox = Arc::clone(&self.plugin_action_notices);
                let _ = std::thread::Builder::new().spawn(move || {
                    let PluginActionInfo { node_id, action_id, label, .. } = &action;
                    let notice = match core.trigger_vr_plugin_action(&action) {
                        Ok(Some(message)) => Notice {
                            tone: NoticeTone::Info,
                            text: message,
                            key: format!("plugin_action:{node_id}:{action_id}"),
                            sticky: false,
                            replaces: None,
                        },
                        Ok(None) => Notice {
                            tone: NoticeTone::Success,
                            text: tr!(companion::PLUGIN_ACTION_DONE, label = label.as_str()).to_string(),
                            key: format!("plugin_action:{node_id}:{action_id}"),
                            sticky: false,
                            replaces: None,
                        },
                        Err(_) => Notice {
                            tone: NoticeTone::Warning,
                            text: tr!(companion::PLUGIN_ACTION_FAILED, label = label.as_str()).to_string(),
                            key: format!("plugin_action:{node_id}:{action_id}"),
                            sticky: false,
                            replaces: None,
                        },
                    };
                    if let Ok(mut queue) = inbox.lock() {
                        queue.push(notice);
                    }
                });
            }
        }
    }
}

/// The theme of the desktop. The size of the UI set there is for its monitor: a page inside VR is
/// as large as it hangs.
fn theme_of(controller: &RealtimeController) -> SegalTheme {
    crate::settings::theme_from_config(&controller.config(), true).with_ui_scaling(100)
}

#[cfg(test)]
mod tests;
