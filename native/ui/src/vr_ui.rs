//! The app inside VR: a launcher on the wrist, and the panel it opens with the workflows and their
//! switches. This is what they show and do. The overlay says where they hang and what the
//! controllers do on them ([`astarot_core::vr_overlay::panes`]).
//!
//! A workflow is started and stopped as on the desktop, with its questions and through the same
//! [`IoFlow`]: nothing here asks the core for more than a press on the sidebar does. What only the
//! desktop asks for, such as a consent, stays there.
mod canvas;
mod pages;

use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::controller::messages::plan::Project;
use astarot_core::vr_overlay::panes::{Pane, PaneEvent, PaneInput, PaneView, PanelView, Picture};
use astarot_i18n::Key;
use astarot_i18n::keys::{io_flow as flow_text, node_graph::sidebar as words};
use cpui::FontSet;
use segal_cpui::{ItemMark, SegalTheme};

use crate::feature_switches::{Block, Feature};
use crate::io_flow::{FLOW_EVERY, IoFlow, ProjectAction};
use crate::node_graph::LiveAudienceSummary;
use crate::node_graph::run_state::{Observed, RunState};
use crate::realtime::RealtimeController;
use canvas::Canvas;
use pages::{LAUNCHER_RADIUS, LAUNCHER_SIZE, LauncherPage, PANEL_RADIUS, PANEL_WIDTH, PanelPage, Press, panel_height};

/// How often the state is read while a page is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How often a workflow on its way on or off is carried on.
const SWITCH_EVERY: Duration = Duration::from_millis(30);
/// How long to wait for the controllers when there is nothing else to do. The app's end waits for
/// the turn that is under way.
const REST: Duration = Duration::from_millis(500);

/// A workflow in the panel.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: u64,
    name: String,
    run: RunState,
    can_switch: bool,
}

/// All the pages show. They are drawn again when it changes.
#[derive(Debug, Clone, Default, PartialEq)]
struct Shown {
    language: &'static str,
    rows: Vec<Row>,
    /// A start or a stop is on its way, from here or from the desktop.
    busy: bool,
    /// What there is to say under the rows.
    notices: Vec<Key>,
    applied: u64,
}

impl Shown {
    /// The workflow the shared icon stands for, as in the sidebar: the one that is on, or the
    /// applied one while it is not known whether that runs.
    fn lead(&self) -> Option<&Row> {
        self.rows.iter().find(|row| row.run.on)
            .or_else(|| self.rows.iter().find(|row| row.id == self.applied && row.run.mark == ItemMark::Failed))
    }
}

/// A question that waits to be asked on the panel.
#[derive(Debug, Default)]
struct Ask {
    stop: bool,
    switch: bool,
    /// The question before Stop all is on the panel. The one before a start is in the flow.
    stop_open: bool,
    /// Kept from the last look: the downloads cannot be read while they change.
    downloading: bool,
}

/// What [`VrUi::turn`] leaves for the overlay to do.
#[derive(Debug, Default)]
pub struct Turn {
    pub pictures: Vec<(Pane, Picture)>,
    /// Open the panel before the eyes, or close it.
    pub panel: Option<bool>,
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
    held: Vec<Feature>,
    files_read_at: Option<Instant>,
}

impl VrUi {
    pub fn new(controller: Arc<RealtimeController>, fonts: FontSet) -> Self {
        let theme = theme_of(&controller);
        let shown = Arc::new(Shown::default());
        let launcher = LauncherPage { theme, shown: Arc::clone(&shown), open: false, pressed: false };
        let panel = PanelPage { theme, shown, controller: Arc::clone(&controller), flow: IoFlow::new(), ask: Ask::default(), pressed: None };
        Self {
            controller, fonts, launcher, launcher_canvas: None, panel, panel_canvas: None,
            view: PaneView::default(), revision: 0,
            read_at: None, saved: Vec::new(), held: Vec::new(), files_read_at: None,
        }
    }

    /// Carries on what is under way and draws what changed. `view` is how the pages stand and
    /// `events` what the controllers did on them since the last turn.
    pub fn turn(&mut self, view: PaneView, events: &[PaneEvent], now: Instant) -> Turn {
        if self.panel.flow.switching() && !self.panel.flow.finish_switch(&self.controller) {
            self.look_again();
            self.controller.wake_windows();
        }
        let mut turn = Turn::default();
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
        if self.panel.flow.switching() {
            turn.wait = turn.wait.min(SWITCH_EVERY);
        }
        turn
    }

    fn look_again(&mut self) {
        self.read_at = None;
        self.files_read_at = None;
    }

    fn close_panel(&mut self) {
        if self.panel_canvas.take().is_some() {
            // A question that was not answered is taken back.
            self.panel.ask = Ask::default();
            self.panel.flow.forget_question();
        }
    }

    /// The panel is to be drawn on a new canvas, which knows no question that stood on the last.
    fn renew_panel(&mut self) {
        let page = &mut self.panel;
        page.ask.stop |= page.ask.stop_open;
        page.ask.switch |= page.flow.asks();
        self.panel_canvas = None;
    }

    // ---- what is so --------------------------------------------------------------------

    fn read(&mut self, now: Instant) {
        self.read_at = Some(now);
        let controller = Arc::clone(&self.controller);
        let core = controller.backend().core();
        let snap = controller.snapshot();
        let (active, running) = (core.active_features(), core.running_features());
        if self.files_read_at.is_none_or(|at| now.saturating_duration_since(at) >= FLOW_EVERY) {
            self.files_read_at = Some(now);
            self.saved = core.workflow_library().0;
            let readiness = core.feature_readiness();
            let held = |feature: &Feature| Block::parse(&readiness[feature.id()]).is_some_and(|block| block.budget.is_some());
            self.held = Feature::ALL.into_iter().filter(held).collect();
        }
        let (default, applied, runs) = (core.default_project(), core.active_project(), core.running_workflow());
        let files = core.file_status();
        let mut audience = LiveAudienceSummary::read(&controller, applied.as_ref().unwrap_or(&default), files.active);
        audience.tell_failures(&snap);
        (audience.starting, audience.budget_holds) = not_running(active, running, &self.held);
        let offline = snap.backend_exit_code.is_some();
        let last_stop = controller.last_stop().get();
        let stop_failed = last_stop.is_some_and(|(_, confirmed)| !confirmed);
        let observed = Observed {
            default: &default,
            applied: applied.as_ref(),
            running: runs.as_ref(),
            audience: &audience,
            offline,
            stop_failed,
            just_stopped: last_stop.is_some_and(|(_, confirmed)| confirmed) && !audience.any_live(),
        };
        let rows = std::iter::once(&default).chain(&self.saved).map(|project| Row {
            id: project.id,
            name: if project.id == 0 { words::DEFAULT_NAME.to_string() } else { project.name.clone() },
            run: observed.run_state(project.id, project, false),
            can_switch: !offline && project.unresolved.is_empty(),
        }).collect();
        let busy = files.stopping || self.panel.flow.switching();
        // A press that was refused does not hide that something may still be running.
        let notices = if busy {
            vec![flow_text::STOPPING]
        } else {
            let refused = self.panel.flow.refused().then_some(flow_text::INVALID_PROJECT);
            refused.into_iter().chain(stop_failed.then_some(flow_text::STOP_FAILED)).collect()
        };
        let shown = Shown {
            language: astarot_i18n::language(),
            rows,
            busy,
            notices,
            applied: observed.applied_id(),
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

    // ---- the pages ---------------------------------------------------------------------

    fn draw_launcher(&mut self, events: &[PaneEvent], now: Instant, turn: &mut Turn) {
        if self.launcher_canvas.is_none() {
            self.launcher_canvas = Canvas::new(LAUNCHER_SIZE, LAUNCHER_RADIUS, &self.launcher.theme, &self.fonts).ok();
        }
        let Some(canvas) = &mut self.launcher_canvas else { return };
        let page = &mut self.launcher;
        page.open = self.view.panel != PanelView::Closed;
        let mut drawn = canvas.is_due(self.revision, self.view.launcher, now);
        if drawn {
            canvas.draw(page, now);
        }
        for event in events.iter().filter(|event| event.pane == Pane::Launcher) {
            canvas.feed(page, event.input, now);
            drawn = true;
        }
        if drawn {
            // Left as it was while nobody looks, it is due at the next look.
            canvas.drawn = Some(self.revision);
        }
        if std::mem::take(&mut page.pressed) {
            // A panel the user turned away from comes back before the eyes.
            turn.panel = Some(self.view.panel != PanelView::Open { in_sight: true });
        }
        turn.pictures.extend(canvas.take_picture().map(|picture| (Pane::Launcher, picture)));
    }

    fn draw_panel(&mut self, events: &[PaneEvent], now: Instant, turn: &mut Turn) {
        let PanelView::Open { in_sight } = self.view.panel else { return };
        let size = (PANEL_WIDTH, panel_height(self.panel.shown.rows.len()));
        if self.panel_canvas.as_ref().is_none_or(|canvas| canvas.size() != size) {
            self.renew_panel();
            self.panel_canvas = Canvas::new(size, PANEL_RADIUS, &self.panel.theme, &self.fonts).ok();
        }
        let due = self.panel_canvas.as_ref().is_some_and(|canvas| canvas.is_due(self.revision, in_sight, now));
        let inputs = events.iter().filter(|event| event.pane == Pane::Panel).map(|event| Some(event.input));
        for input in due.then_some(None).into_iter().chain(inputs) {
            let switching = self.panel.flow.switching();
            let press = self.step_panel(input, now);
            if let Some(press) = press {
                self.pressed(press, turn);
            }
            if press.is_some() || self.panel.flow.switching() != switching {
                if turn.panel == Some(false) {
                    return;
                }
                self.look_again();
                self.read(now);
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

    fn pressed(&mut self, press: Press, turn: &mut Turn) {
        self.panel.flow.forget_question();
        match press {
            Press::Close => turn.panel = Some(false),
            // Turning one off stops everything, as on the desktop, so it asks first.
            Press::Switch(_, false) => self.panel.ask.stop = true,
            Press::Switch(id, true) => {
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
            Press::StopAll => self.panel.flow.switch(&self.controller, ProjectAction::StopAll),
        }
    }
}

/// The features that start, and those that safe mode holds back. `held` was read a moment before
/// the switches: a feature that is on by now is held no more.
fn not_running(active: [bool; 6], running: [bool; 6], held: &[Feature]) -> (Vec<Feature>, Vec<Feature>) {
    let which = |what: &dyn Fn(usize, Feature) -> bool| {
        Feature::ALL.into_iter().enumerate().filter(|&(index, feature)| what(index, feature)).map(|(_, feature)| feature).collect()
    };
    (which(&|index, _| active[index] && !running[index]), which(&|index, feature| !active[index] && held.contains(&feature)))
}

/// The theme of the desktop. The size of the UI set there is for its monitor: a page inside VR is
/// as large as it hangs.
fn theme_of(controller: &RealtimeController) -> SegalTheme {
    crate::settings::theme_from_config(&controller.config(), true).with_ui_scaling(100)
}

#[cfg(test)]
mod tests;
