//! Leaving the open workflow. Edits are saved or dropped at that moment, so every step out of a
//! workflow (another workflow, a settings page, the end of the app) passes through one question:
//! save, discard, or go back to the edits as they were.

use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
use astarot_i18n::keys::{io_flow as flow_text, node_graph as ng};
use astarot_i18n::tr;
use cpui::{IconName, Rect, Ui};
use segal_cpui::{ReadoutTone, danger_theme, dialog, focus_when_shown};

use super::edit_session::EditSession;
use super::{GraphToast, NodeGraphAction, NodeGraphContext, NodeGraphViewState};
use crate::io_flow::Projects;
use std::time::{Duration, Instant};

const LEAVE_DIALOG: &str = "node-graph-leave";

/// How soon the second press of a double click can follow.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// A step that takes the user out of the open workflow.
#[derive(Debug, Clone)]
pub(super) enum Leaving {
    Open(u64),
    /// Another workflow, to look at one of its nodes.
    OpenNode { id: u64, node: String },
    Create { name: String, template: WorkflowTemplate },
    /// A copy of another workflow, or with `None` of what is on the screen, edits included.
    Duplicate(Option<u64>),
    /// A new name for a workflow that is not open: it opens with the name as its first edit.
    Rename { id: u64, name: String },
    /// Something the host does: another page, or the end of the app.
    Host(Box<NodeGraphAction>),
}

impl Leaving {
    /// The words of the two buttons that go on: save first, or discard.
    fn labels(&self) -> (astarot_i18n::Key, astarot_i18n::Key) {
        use ng::leave::{discard, save};
        match self {
            Self::Open(_) | Self::OpenNode { .. } | Self::Rename { .. } => (save::SWITCH, discard::SWITCH),
            Self::Create { .. } => (save::CREATE, discard::CREATE),
            // The edits go into the copy either way: only their own workflow does without them.
            Self::Duplicate(None) => (save::DUPLICATE, discard::DUPLICATE_OPEN),
            Self::Duplicate(Some(_)) => (save::DUPLICATE, discard::DUPLICATE),
            Self::Host(step) => match **step {
                NodeGraphAction::Quit => (save::QUIT, discard::QUIT),
                NodeGraphAction::Restart => (save::RESTART, discard::RESTART),
                _ => (save::PAGE, discard::PAGE),
            },
        }
    }

    /// The saved workflow the step leads to.
    fn saved_target(&self) -> Option<u64> {
        match self {
            Self::Open(id) | Self::OpenNode { id, .. } | Self::Duplicate(Some(id)) | Self::Rename { id, .. } => Some(*id).filter(|id| *id != 0),
            Self::Create { .. } | Self::Duplicate(None) | Self::Host(_) => None,
        }
    }

    fn restarts(&self) -> bool {
        matches!(self, Self::Host(step) if **step == NodeGraphAction::Restart)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Not looked at yet: with nothing unsaved the step is taken without a question.
    Asked,
    Open,
    /// The host was asked to save. It does so in the same frame or not at all, and nothing is
    /// unsaved once it has.
    Saving,
    /// The user went back to the edits from outside the question.
    Withdrawn,
}

#[derive(Debug, Clone)]
pub(super) struct Question {
    leaving: Leaving,
    stage: Stage,
    /// Why the last save failed.
    save_failed: Option<astarot_i18n::Key>,
}

enum Answer {
    Stay,
    Discard,
    Save,
}

fn leaves_page(step: &NodeGraphAction) -> bool {
    matches!(step, NodeGraphAction::OpenSetting(_) | NodeGraphAction::OpenCommonSettings(_) | NodeGraphAction::OpenSettings(_))
}

impl NodeGraphViewState {
    /// Whether leaving now loses something of the user's. A change of a node's setting waits
    /// while the library is busy.
    fn leaving_loses_edits(&self) -> bool {
        self.settings.has_edits()
            || self.session.as_ref().is_some_and(|session| session.has_unsaved_edits() && !session.is_untouched())
    }

    /// As [`Self::leaving_loses_edits`], a name or a setting still being typed included.
    pub fn has_unsaved_changes(&self) -> bool {
        self.leaving_loses_edits() || self.settings.has_draft() || self.is_renaming()
    }

    /// Whether a new name for a node is being typed on the canvas.
    pub(super) fn is_renaming(&self) -> bool {
        self.canvas.inline_rename.as_ref().is_some_and(|rename| {
            let name = rename.text.trim();
            !name.is_empty() && name != rename.original
        })
    }

    /// Asks before the host takes `step`, which leaves the open workflow. Returns whether it can
    /// be taken now. Otherwise the question decides: [`super::NodeGraphView::show`] has to be
    /// drawn, and returns `step` if the user goes on.
    pub fn may_leave(&mut self, step: NodeGraphAction) -> bool {
        if self.has_unsaved_changes() {
            self.ask_to_leave(Leaving::Host(Box::new(step)));
            return false;
        }
        if leaves_page(&step) {
            self.end_page_visit();
        }
        true
    }

    /// Opens the workflow `id`, or the default as 0. Unsaved edits of another one are asked about
    /// first; the open one stays as it is, and a question about leaving it is taken back.
    pub fn open_workflow(&mut self, id: u64) {
        if id == self.current_plan_id() {
            self.close_sidebar_page();
            self.keep_editing();
        } else {
            self.ask_to_leave(Leaving::Open(id));
        }
    }

    /// Opens the workflow `id` at one of its nodes, asked about as [`Self::open_workflow`] is.
    pub(crate) fn open_node(&mut self, id: u64, node: String) {
        self.ask_to_leave(Leaving::OpenNode { id, node });
    }

    /// Takes the question back from outside it: the user goes on with the edits as they are.
    pub(crate) fn keep_editing(&mut self) {
        if let Some(question) = &mut self.leaving {
            question.stage = Stage::Withdrawn;
        }
    }

    /// The latest step wins: closing the app while the question is up asks about closing.
    pub(super) fn ask_to_leave(&mut self, leaving: Leaving) {
        if let Some(before) = self.leaving.take() {
            self.restart_put_off |= before.leaving.restarts() && !leaving.restarts();
        }
        self.leaving = Some(Question { leaving, stage: Stage::Asked, save_failed: None });
    }

    /// Takes a name or a setting still being typed as an edit. The canvas would drop the name once
    /// the question covers the page.
    pub(super) fn finish_typing_before_leaving(&mut self, projects: &Projects) {
        if self.leaving.as_ref().is_none_or(|question| question.stage != Stage::Asked) {
            return;
        }
        self.settings.settle();
        self.apply_node_edits(projects);
        let Some(rename) = self.canvas.inline_rename.take() else { return };
        let name = rename.text.trim();
        if name.is_empty() || name == rename.original {
            return;
        }
        let mut candidate = self.current_project(projects);
        if matches!(candidate.graph.rename_node(&rename.node_id, name), Ok(true)) {
            self.commit_candidate_edit(candidate, projects);
        }
    }

    /// The undo steps belong to the visit. Selection and camera stay for the next one.
    fn end_page_visit(&mut self) {
        self.session.take_if(|session| session.is_untouched());
        if let Some(session) = &mut self.session {
            session.forget_history();
        }
        self.retire_undo_toast();
    }

    /// Whether the question would only confuse: the copy takes every edit, and the file they
    /// began from can no longer be saved over.
    fn copy_keeps_everything(&self, leaving: &Leaving) -> bool {
        matches!(leaving, Leaving::Duplicate(None)) && self.session.as_ref().is_some_and(EditSession::has_lost_its_file)
    }

    /// Whether the workflow the step leads to went from the library. The edits have to stay then:
    /// there is nothing to leave them for.
    fn leads_nowhere(&self, leaving: &Leaving, projects: &Projects) -> bool {
        leaving.saved_target().is_some_and(|id| id != self.current_plan_id() && !projects.saved.iter().any(|p| p.id == id))
    }

    /// Takes the step out of the workflow, or draws the question about it.
    pub(crate) fn settle_leaving(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        unlocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        while let Some(at) = actions.iter().position(leaves_page) {
            let step = actions.remove(at);
            self.ask_to_leave(Leaving::Host(Box::new(step)));
        }
        self.finish_typing_before_leaving(cx.projects);
        if let Some(mut question) = self.leaving.take() {
            if question.stage == Stage::Saving {
                question.stage = Stage::Open;
                // Something else can have failed too, and be what the bar says.
                let reason = cx.projects.notice.filter(|key| matches!(*key, flow_text::SAVE_BUSY | flow_text::SAVE_FULL));
                question.save_failed = Some(reason.unwrap_or(ng::sidebar::SAVE_FAILED));
            }
            if question.stage == Stage::Withdrawn {
                self.go_back(ui, &question.leaving);
            } else if self.leads_nowhere(&question.leaving, cx.projects) {
                ui.close_dialog(LEAVE_DIALOG);
                self.close_sidebar_page();
                self.tell(GraphToast {
                    tone: ReadoutTone::Warning,
                    message: ng::leave::GONE.to_string(),
                    can_undo: false,
                    undo_target: None,
                });
                ui.request_repaint();
            } else if !self.leaving_loses_edits() || self.copy_keeps_everything(&question.leaving) {
                ui.close_dialog(LEAVE_DIALOG);
                self.leave(question.leaving, cx, actions);
                ui.request_repaint();
            } else {
                if question.stage == Stage::Asked {
                    ui.open_dialog(LEAVE_DIALOG);
                    question.stage = Stage::Open;
                }
                let refusal = self.save_refusal(ui, unlocked);
                let answer = self.leave_dialog(ui, cx, &question, refusal);
                if answer.is_some() && let Some((x, y)) = ui.input().pointer {
                    let now = ui.input().time.unwrap_or_else(Instant::now);
                    self.answered = Some((now, Rect::new(x - 8., y - 8., 16., 16.)));
                }
                match answer {
                    Some(Answer::Save) => {
                        actions.push(NodeGraphAction::SaveProject {
                            draft_id: self.current_plan_id(),
                            project: Box::new(self.current_project(cx.projects)),
                        });
                        question.stage = Stage::Saving;
                        self.leaving = Some(question);
                        ui.request_repaint();
                    }
                    Some(Answer::Discard) => {
                        ui.close_dialog(LEAVE_DIALOG);
                        // The other steps put another workflow in the place of this one.
                        if matches!(question.leaving, Leaving::Host(_)) {
                            self.discard_edits(cx.projects);
                        }
                        self.leave(question.leaving, cx, actions);
                        ui.request_repaint();
                    }
                    Some(Answer::Stay) => self.go_back(ui, &question.leaving),
                    None => self.leaving = Some(question),
                }
            }
        }
        if std::mem::take(&mut self.restart_put_off) {
            actions.push(NodeGraphAction::RestartPutOff);
        }
    }

    /// Where a press still belongs to the answer before it. The second one of a double click is
    /// not for the card that the question covered.
    pub(super) fn answered_place(&mut self, ui: &Ui<'_>) -> Option<Rect> {
        let now = ui.input().time.unwrap_or_else(Instant::now);
        self.answered.take_if(|(at, _)| now.saturating_duration_since(*at) >= DOUBLE_CLICK);
        self.answered.map(|(_, place)| place)
    }

    fn go_back(&mut self, ui: &mut Ui<'_>, leaving: &Leaving) {
        ui.close_dialog(LEAVE_DIALOG);
        self.restart_put_off |= leaving.restarts();
        ui.request_repaint();
    }

    fn leave(&mut self, leaving: Leaving, cx: &NodeGraphContext<'_>, actions: &mut Vec<NodeGraphAction>) {
        let projects = cx.projects;
        match leaving {
            Leaving::Open(id) => self.open_plan(id, projects),
            Leaving::OpenNode { id, node } => {
                self.open_plan(id, projects);
                if self.current_plan_id() == id && self.show_node(node, cx) {
                    actions.push(NodeGraphAction::NodeOpened);
                }
            }
            Leaving::Create { name, template } => self.create_workflow_from_template(name, template, projects),
            Leaving::Duplicate(None) => {
                let rescued = self.session.as_ref().filter(|session| session.has_lost_its_file());
                self.begin_copy(rescued.map_or_else(
                    || EditSession::new(Self::copy_of(&self.current_project(projects), projects)),
                    |session| session.copy_with_history(|step| Self::copy_of(step, projects)),
                ));
            }
            Leaving::Duplicate(Some(id)) => {
                self.open_plan(id, projects);
                self.open_copy(&self.current_project(projects), projects);
            }
            Leaving::Rename { id, name } => {
                self.open_plan(id, projects);
                self.rename_current_plan(name);
            }
            Leaving::Host(step) => {
                if leaves_page(&step) {
                    self.end_page_visit();
                }
                actions.push(*step);
                return;
            }
        }
        self.close_sidebar_page();
    }

    fn leave_dialog(
        &self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        question: &Question,
        refusal: Option<astarot_i18n::Key>,
    ) -> Option<Answer> {
        let theme = cx.theme;
        let name = self.current_project(cx.projects).name;
        let copies_open = matches!(question.leaving, Leaving::Duplicate(None));
        let (title, lost) = if self.session.as_ref().is_some_and(EditSession::is_new) {
            (tr!(ng::leave::TITLE_NEW, name = name), ng::leave::LOST_NEW)
        } else {
            (tr!(ng::leave::TITLE, name = name), if copies_open { ng::leave::LOST_ORIGINAL } else { ng::leave::LOST })
        };
        let (save, discard) = question.leaving.labels();
        let mut answer = None;
        dialog(ui, theme, LEAVE_DIALOG, &title.to_string(), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-md">
                    {
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-xs">
                                {
                                    if let Some(reason) = question.save_failed {
                                        segal_cpui::view!(ui, theme, {
                                            <status_readout tone={ReadoutTone::Failed} message={&reason.to_string()} />
                                        });
                                    }
                                    if let Some(reason) = refusal {
                                        segal_cpui::view!(ui, theme, {
                                            <status_readout tone={ReadoutTone::Warning} message={&reason.to_string()} />
                                        });
                                    }
                                    segal_cpui::view!(ui, theme, {
                                        <text class="w-full text-description">{lost.to_string()}</text>
                                    });
                                    if copies_open {
                                        segal_cpui::view!(ui, theme, {
                                            <text class="w-full text-description">{tr!(ng::leave::COPY)}</text>
                                        });
                                    }
                                }
                            </col>
                        });
                        crate::confirm::answers(ui, theme, |ui| {
                            let stay = ui.button(tr!(ng::leave::STAY)).outline().response();
                            focus_when_shown(ui, &stay);
                            if stay.clicked() {
                                answer = Some(Answer::Stay);
                            }
                            if ui.with_theme(danger_theme(&ui.theme(), theme), |ui| ui.button(discard.to_string()).outline().clicked()) {
                                answer = Some(Answer::Discard);
                            }
                            let can_save = refusal.is_none();
                            if ui.button(save.to_string()).icon(IconName::Save)
                                .when(can_save, |b| b.primary()).disabled(!can_save).clicked() && can_save {
                                answer = Some(Answer::Save);
                            }
                        });
                    }
                </col>
            });
        });
        // Escape, or a press outside.
        if answer.is_none() && !ui.is_dialog_open(LEAVE_DIALOG) {
            answer = Some(Answer::Stay);
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_graph::canvas::InlineRenameState;
    use crate::node_graph::card_frame::{TOGGLE_X, TOGGLE_Y};
    use crate::node_graph::node_settings::SettingId;
    use crate::node_graph::{DetailDrawer, LiveAudienceSummary, NodeGraphView, PendingConsent, is_unsaved_plan_id};
    use crate::settings_frame::PageId;
    use crate::voice_controls::VoiceState;
    use astarot_core::controller::messages::plan::Project;
    use cpui::accesskit::Role;
    use cpui::{App, Context, Key, Offscreen};
    use segal_cpui::SegalTheme;

    /// The host's part: it saves, unless `saves` is off, and keeps the other actions.
    struct Host {
        view: NodeGraphView,
        projects: Projects,
        saves: bool,
        /// A workflow the library no longer has once it is read again after a save.
        goes_with_a_save: Option<u64>,
        asked: Vec<NodeGraphAction>,
    }

    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let actions = self.view.show(ui, &NodeGraphContext {
                theme: &SegalTheme::lilac(), projects: &self.projects,
                voice: &VoiceState::default(), voice_ready: true,
                audience: &LiveAudienceSummary::default(), io: None, width: 1280., height: 720.,
            });
            for action in actions {
                match action {
                    NodeGraphAction::SaveProject { draft_id, mut project } => {
                        if self.saves {
                            project.id = if is_unsaved_plan_id(draft_id) { 9 } else { project.id };
                            project.revision += 1;
                            self.projects.saved.retain(|p| p.id != project.id);
                            self.projects.saved.push((*project).clone());
                            self.projects.saved.retain(|p| Some(p.id) != self.goes_with_a_save);
                            self.view.on_saved_project(draft_id, *project);
                        }
                    }
                    NodeGraphAction::PersistViewState(_) => {}
                    other => self.asked.push(other),
                }
            }
        }
    }

    struct Desk {
        host: Host,
        ctx: Context,
        target: Offscreen,
        _language: astarot_i18n::testing::LanguageGuard,
    }

    impl Desk {
        /// Plan A is open with one edit to keep and one undone.
        fn new() -> Self {
            let language = astarot_i18n::testing::use_language("en");
            let mut ctx = Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
            ctx.set_window_focused(true);
            let host = Host {
                view: NodeGraphView::new(),
                projects: crate::node_graph::tests::sample_projects(),
                saves: true,
                goes_with_a_save: None,
                asked: Vec::new(),
            };
            let mut desk = Self { host, ctx, target: Offscreen::new(1280., 720., 1.).unwrap(), _language: language };
            desk.host.view.open_plan(1, &desk.host.projects);
            desk.host.view.rename_current_plan("Edited".into());
            desk.host.view.rename_current_plan("Undone".into());
            assert!(desk.host.view.undo_current());
            desk.host.view.selected_node = Some("in.mic".into());
            desk.host.view.drawer = DetailDrawer::Node("in.mic".into());
            desk.frames();
            desk
        }

        fn frames(&mut self) {
            for _ in 0..3 {
                let _ = self.ctx.frame(&mut self.target, &mut self.host);
            }
        }

        fn ask(&mut self, leaving: Leaving) {
            self.host.view.ask_to_leave(leaving);
            self.frames();
        }

        fn button(&self, label: astarot_i18n::Key) -> Option<(f32, f32, bool)> {
            self.ctx.accessibility().nodes.iter().find_map(|(_, n)| {
                let found = n.role() == Role::Button && n.label() == Some(&label.to_string());
                let b = found.then(|| n.bounds())??;
                Some((((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32, n.is_disabled()))
            })
        }

        fn press(&mut self, label: astarot_i18n::Key) {
            let (x, y, _) = self.button(label).unwrap_or_else(|| panic!("no button {label}"));
            self.press_at(x, y);
        }

        fn press_at(&mut self, x: f32, y: f32) {
            self.ctx.input.pointer = Some((x, y));
            for (pressed, down, released) in [(false, false, false), (true, true, false), (false, false, true), (false, false, false)] {
                (self.ctx.input.pressed, self.ctx.input.down, self.ctx.input.released) = (pressed, down, released);
                let _ = self.ctx.frame(&mut self.target, &mut self.host);
            }
            self.frames();
        }

        fn key(&mut self, key: Key) {
            self.ctx.input.push_key(key);
            self.frames();
        }

        fn says(&self, text: &str) -> bool {
            self.ctx.accessibility().nodes.iter().any(|(_, n)| {
                n.label().is_some_and(|l| l.contains(text)) || n.value().is_some_and(|v| v.contains(text))
            })
        }

        fn asks(&self) -> bool {
            assert_eq!(self.host.view.leaving.is_some(), self.button(ng::leave::STAY).is_some());
            self.host.view.leaving.is_some()
        }

        fn open(&self) -> (u64, Project) {
            (self.host.view.current_plan_id(), self.host.view.current_project(&self.host.projects))
        }

        fn saved(&self, id: u64) -> Option<&Project> {
            self.host.projects.saved.iter().find(|p| p.id == id)
        }
    }

    fn steps() -> Vec<Leaving> {
        let host = |step| Leaving::Host(Box::new(step));
        vec![
            Leaving::Open(2),
            Leaving::Open(0),
            Leaving::OpenNode { id: 2, node: "in.mic".into() },
            Leaving::Create { name: "New".into(), template: WorkflowTemplate::Listening },
            Leaving::Duplicate(None),
            Leaving::Duplicate(Some(2)),
            Leaving::Rename { id: 2, name: "Renamed".into() },
            host(NodeGraphAction::OpenCommonSettings(Some(PageId::Tts))),
            host(NodeGraphAction::OpenSettings(Some(PageId::Hotkeys))),
            host(NodeGraphAction::OpenSetting("models.catalog")),
            host(NodeGraphAction::Quit),
            host(NodeGraphAction::Restart),
        ]
    }

    #[test]
    fn going_back_leaves_the_edits_as_they_were() {
        for leaving in steps() {
            // Escape, Enter on the button that has the focus first, and the press itself.
            for back in [Some(Key::Escape), Some(Key::Enter), None] {
                let mut desk = Desk::new();
                let before = desk.open();
                desk.ask(leaving.clone());
                assert!(desk.asks(), "{leaving:?}");
                assert_eq!(desk.open(), before);
                match back {
                    Some(key) => desk.key(key),
                    None => desk.press(ng::leave::STAY),
                }
                assert!(!desk.asks(), "{leaving:?}");
                assert_eq!(desk.open(), before, "{leaving:?}");
                assert_eq!(desk.saved(1).unwrap().name, "Plan A");
                assert_eq!(desk.host.view.selected_node_id(), Some("in.mic"));
                assert_eq!(desk.host.view.drawer, DetailDrawer::Node("in.mic".into()));
                let put_off = leaving.restarts().then_some(NodeGraphAction::RestartPutOff);
                assert_eq!(desk.host.asked, put_off.into_iter().collect::<Vec<_>>());
                assert!(desk.host.view.redo_current());
                assert_eq!(desk.open().1.name, "Undone");
                assert!(desk.host.view.undo_current() && desk.host.view.undo_current());
                assert_eq!(desk.open().1.name, "Plan A");
            }
        }
    }

    /// Where each of [`steps`] leads: the workflow open after it, and what the host is asked.
    fn arrived(desk: &Desk, leaving: &Leaving, saved: bool) {
        let kept = if saved { "Edited" } else { "Plan A" };
        assert!(!desk.asks(), "{leaving:?}");
        assert_eq!(desk.saved(1).unwrap().name, kept, "{leaving:?}");
        let (id, open) = desk.open();
        let expected = match leaving {
            Leaving::Open(0) => (0, "".to_owned()),
            Leaving::Open(_) | Leaving::OpenNode { .. } => (2, "Plan B".to_owned()),
            Leaving::Create { name, .. } => (u64::MAX, name.clone()),
            Leaving::Duplicate(None) => (u64::MAX, "Copy of Edited".to_owned()),
            Leaving::Duplicate(Some(_)) => (u64::MAX, "Copy of Plan B".to_owned()),
            Leaving::Rename { name, .. } => (2, name.clone()),
            Leaving::Host(step) => {
                assert_eq!(desk.host.asked, [(**step).clone()]);
                (1, kept.to_owned())
            }
        };
        assert_eq!((id, open.name), expected, "{leaving:?}");
        let shown = desk.host.view.selected_node_id().filter(|_| desk.host.view.drawer != DetailDrawer::Closed);
        if let Leaving::OpenNode { node, .. } = leaving {
            assert_eq!(shown, Some(node.as_str()));
            assert!(desk.host.asked.contains(&NodeGraphAction::NodeOpened));
        }
        // The app is over after the other two.
        if !matches!(leaving, Leaving::Host(step) if !leaves_page(step)) {
            assert!(!desk.host.view.session.as_ref().is_some_and(|open| open.can_redo()), "{leaving:?}");
        }
    }

    #[test]
    fn saving_or_discarding_goes_on_to_where_the_user_was_going() {
        for leaving in steps() {
            let (save, discard) = leaving.labels();
            for (label, saved) in [(save, true), (discard, false)] {
                let mut desk = Desk::new();
                desk.ask(leaving.clone());
                desk.press(label);
                arrived(&desk, &leaving, saved);
            }
        }
    }

    #[test]
    fn the_buttons_name_the_step_they_lead_to() {
        use ng::leave::{discard, save};
        let labels: Vec<_> = steps().iter().map(Leaving::labels).collect();
        assert_eq!(labels, [
            (save::SWITCH, discard::SWITCH), // another workflow
            (save::SWITCH, discard::SWITCH), // the default
            (save::SWITCH, discard::SWITCH), // a node of another workflow
            (save::CREATE, discard::CREATE),
            (save::DUPLICATE, discard::DUPLICATE_OPEN), // the edits go into the copy
            (save::DUPLICATE, discard::DUPLICATE),
            (save::SWITCH, discard::SWITCH), // a new name for another workflow
            (save::PAGE, discard::PAGE),
            (save::PAGE, discard::PAGE),
            (save::PAGE, discard::PAGE),
            (save::QUIT, discard::QUIT),
            (save::RESTART, discard::RESTART),
        ]);
    }

    #[test]
    fn a_second_press_in_the_same_place_saves_once_and_edits_nothing() {
        for save in [true, false] {
            let mut desk = Desk::new();
            let revision = desk.saved(1).unwrap().revision;
            desk.ask(Leaving::Open(2));
            let label = if save { ng::leave::save::SWITCH } else { ng::leave::discard::SWITCH };
            let (x, y, _) = desk.button(label).unwrap();
            let now = Instant::now();
            desk.ctx.input.time = Some(now);
            desk.press_at(x, y);
            assert!(!desk.asks());
            // The switch of a card stands where the button was.
            let card = desk.open().1.graph.nodes[0].xy;
            let canvas = &mut desk.host.view.canvas;
            let (left, top) = canvas.camera.graph_to_local(card[0] as f32 + TOGGLE_X + 21., card[1] as f32 + TOGGLE_Y + 12.);
            canvas.camera.pan_x += x - canvas.viewport.x - left;
            canvas.camera.pan_y += y - canvas.viewport.y - top;
            desk.frames();
            desk.press_at(x, y);
            assert_eq!(desk.saved(1).unwrap().revision, revision + u64::from(save));
            assert_eq!(desk.open().0, 2);
            assert!(!desk.host.view.has_unsaved_changes());
            // A press of its own reaches the switch again.
            desk.ctx.input.time = Some(now + DOUBLE_CLICK);
            desk.press_at(x, y);
            assert!(desk.host.view.has_unsaved_changes());
        }
    }

    #[test]
    fn nothing_unsaved_means_no_question() {
        for leaving in steps() {
            let mut desk = Desk::new();
            desk.host.view.discard_edits(&desk.host.projects);
            desk.host.view.rename_current_plan("Undone".into());
            assert!(desk.host.view.undo_current());
            if matches!(leaving, Leaving::Duplicate(None)) {
                desk.ask(leaving.clone());
                assert_eq!(desk.open().1.name, "Copy of Plan A");
                continue;
            }
            desk.ask(leaving.clone());
            arrived(&desk, &leaving, false);
        }
    }

    #[test]
    fn a_copy_made_for_an_edit_of_the_default_is_dropped_once_the_edit_is_undone() {
        for step in [Leaving::Open(2), Leaving::Host(Box::new(NodeGraphAction::OpenCommonSettings(None)))] {
            for asked_for in [false, true] {
                let mut desk = Desk::new();
                desk.host.view.open_plan(0, &desk.host.projects);
                if asked_for {
                    desk.host.view.open_copy(&desk.host.projects.default, &desk.host.projects);
                }
                desk.host.view.delete_node_in_draft("in.mic", &desk.host.projects);
                assert!(is_unsaved_plan_id(desk.open().0) && desk.host.view.has_unsaved_changes());
                assert!(desk.host.view.undo_current());
                assert_eq!(desk.host.view.has_unsaved_changes(), asked_for, "the user made the other copy");
                desk.ask(step.clone());
                assert_eq!(desk.asks(), asked_for);
                if !asked_for {
                    assert_eq!(desk.open().0, if matches!(step, Leaving::Open(_)) { 2 } else { 0 });
                }
            }
        }
    }

    /// The panel is a window of its own, so it can ask while a consent covers the graph.
    #[test]
    fn a_consent_still_being_read_does_not_follow_to_the_workflow_the_panel_opens() {
        for edited in [true, false] {
            let mut desk = Desk::new();
            if !edited {
                desk.host.view.discard_edits(&desk.host.projects);
            }
            let consent = PendingConsent {
                plugin: None,
                route: None,
                node_id: "out.chatbox".into(),
                node_kind: "core.chatbox".into(),
                node_name: "VRChat".into(),
                plan_name: "Plan A".into(),
                checks: vec![true; 3],
            };
            desk.host.view.pending_consent = Some(consent);
            // The open one is there already, and so is its consent.
            desk.host.view.open_workflow(1);
            desk.frames();
            assert!(!desk.asks() && desk.host.view.pending_consent.is_some());
            desk.host.view.open_workflow(2);
            desk.frames();
            assert_eq!(desk.asks(), edited);
            if edited {
                desk.press(ng::leave::discard::SWITCH);
            }
            let (id, open) = desk.open();
            assert_eq!((id, desk.host.view.pending_consent.is_some()), (2, false));
            assert_eq!(&open, desk.saved(2).unwrap());
        }
    }

    #[test]
    fn a_failed_save_stays_on_the_question_and_can_be_tried_again() {
        let mut desk = Desk::new();
        desk.host.saves = false;
        // The bar still says that a stop failed.
        desk.host.projects.notice = Some(flow_text::STOP_FAILED);
        desk.ask(Leaving::Open(2));
        assert!(!desk.says(&ng::sidebar::SAVE_FAILED.to_string()));
        desk.press(ng::leave::save::SWITCH);
        assert!(desk.asks());
        assert!(desk.says(&ng::sidebar::SAVE_FAILED.to_string()));
        assert_eq!(desk.open().1.name, "Edited");
        desk.host.saves = true;
        desk.press(ng::leave::save::SWITCH);
        assert_eq!(desk.open().0, 2);
        assert_eq!(desk.saved(1).unwrap().name, "Edited");
    }

    #[test]
    fn what_cannot_be_saved_says_why_and_can_still_be_left() {
        for (gone, reason) in [(true, ng::RELOAD_MISSING), (false, ng::CHANGED_ELSEWHERE)] {
            let mut desk = Desk::new();
            if gone {
                desk.host.projects.saved.remove(0);
            } else {
                desk.host.projects.saved[0].revision += 1;
            }
            desk.ask(Leaving::Host(Box::new(NodeGraphAction::Quit)));
            assert!(desk.says(&reason.to_string()));
            assert!(desk.button(ng::leave::save::QUIT).unwrap().2, "Save has to be disabled");
            desk.press(ng::leave::save::QUIT);
            assert!(desk.asks() && desk.host.asked.is_empty());

            desk.press(ng::leave::STAY);
            // The list keeps the row of a workflow whose file went, as long as it is open.
            assert_eq!(desk.says(&ng::sidebar::MISSING_SOURCE.to_string()), gone);
            assert!(desk.says(&format!("Edited  {} · ", ng::STATE_DRAFT)));
            // The way out that keeps the edits needs no question: the copy has them all.
            desk.ask(Leaving::Duplicate(None));
            assert!(!desk.asks());
            assert_eq!((desk.open().0, desk.open().1.name.as_str()), (u64::MAX, "Copy of Edited"));
            // One desk at a time: each holds the language.
            drop(desk);

            let mut desk = Desk::new();
            if gone {
                desk.host.projects.saved.remove(0);
            } else {
                desk.host.projects.saved[0].revision += 1;
            }
            desk.ask(Leaving::Host(Box::new(NodeGraphAction::Quit)));
            desk.press(ng::leave::discard::QUIT);
            assert_eq!(desk.host.asked, [NodeGraphAction::Quit]);
            assert_eq!(desk.open().0, if gone { 0 } else { 1 });
            assert!(!desk.host.view.has_unsaved_changes());
        }
    }

    #[test]
    fn a_new_workflow_is_asked_about_although_nothing_in_it_was_edited() {
        let mut desk = Desk::new();
        desk.host.view.open_plan(2, &desk.host.projects);
        desk.ask(Leaving::Duplicate(None));
        assert!(is_unsaved_plan_id(desk.open().0));
        desk.ask(Leaving::Open(1));
        assert!(desk.asks());
        assert!(desk.says(&tr!(ng::leave::TITLE_NEW, name = "Copy of Plan B").to_string()));
        assert!(desk.says(&ng::leave::LOST_NEW.to_string()) && !desk.says(&ng::leave::LOST.to_string()));
        desk.press(ng::leave::save::SWITCH);
        assert_eq!(desk.open().0, 1);
        assert_eq!(desk.saved(9).unwrap().name, "Copy of Plan B");
    }

    #[test]
    fn a_name_still_being_typed_is_an_edit() {
        let mut desk = Desk::new();
        desk.host.view.discard_edits(&desk.host.projects);
        let typed = |text: &str| Some(InlineRenameState {
            node_id: "in.mic".into(), original: "Microphone".into(), text: text.into(),
            needs_focus: false, was_focused: false,
        });
        for unchanged in ["Microphone", "  "] {
            desk.host.view.canvas.inline_rename = typed(unchanged);
            assert!(!desk.host.view.has_unsaved_changes(), "{unchanged:?}");
            let before = desk.open();
            desk.ask(Leaving::Host(Box::new(NodeGraphAction::OpenCommonSettings(None))));
            assert!(!desk.asks(), "{unchanged:?}");
            assert_eq!(desk.open(), before, "{unchanged:?}");
        }
        desk.host.asked.clear();
        desk.host.view.canvas.inline_rename = typed(" Desk mic ");
        assert!(!desk.host.view.may_leave(NodeGraphAction::Quit));
        desk.frames();
        assert!(desk.asks());
        desk.press(ng::leave::save::QUIT);
        assert_eq!(desk.host.asked, [NodeGraphAction::Quit]);
        let node = |p: &Project| p.graph.nodes.iter().find(|n| n.id == "in.mic").unwrap().custom_name().map(str::to_owned);
        assert_eq!(node(desk.saved(1).unwrap()).as_deref(), Some("Desk mic"));
    }

    #[test]
    fn a_newer_file_waits_for_the_name_still_being_typed() {
        let name = |p: &Project| p.graph.nodes.iter().find(|n| n.id == "in.mic").unwrap().custom_name().map(str::to_owned);
        for quits in [true, false] {
            let mut desk = Desk::new();
            desk.host.view.discard_edits(&desk.host.projects);
            desk.host.view.canvas.inline_rename = Some(InlineRenameState {
                node_id: "in.mic".into(), original: "Microphone".into(), text: "Desk mic".into(),
                needs_focus: true, was_focused: false,
            });
            if quits {
                assert!(!desk.host.view.may_leave(NodeGraphAction::Quit));
            }
            // Saved elsewhere before the next frame.
            desk.host.projects.saved[0].revision += 1;
            desk.host.projects.saved[0].name = "Newer".into();
            desk.frames();
            if quits {
                assert!(desk.asks() && desk.host.asked.is_empty());
                assert_eq!((desk.open().1.name.as_str(), name(&desk.open().1).as_deref()), ("Plan A", Some("Desk mic")));
                assert!(desk.says(&ng::CHANGED_ELSEWHERE.to_string()));
                continue;
            }
            assert_eq!(desk.host.view.canvas.inline_rename.as_ref().unwrap().text, "Desk mic");
            assert_eq!(desk.open().1.name, "Plan A");
            // Typed back to what it was, nothing holds the newer file back.
            desk.host.view.canvas.inline_rename.as_mut().unwrap().text = "Microphone".into();
            desk.frames();
            assert_eq!((desk.open().1.name.as_str(), name(&desk.open().1)), ("Newer", None));
        }
    }

    #[test]
    fn a_setting_still_being_typed_on_a_card_is_an_edit() {
        let pitch = |p: &Project| p.graph.nodes.iter().find(|n| n.id == "rvc.self").unwrap().own_pitch();
        let type_pitch = |desk: &mut Desk| desk.host.view.settings.type_number("rvc.self", SettingId::RvcPitch, 5.);
        let mut desk = Desk::new();
        desk.host.view.discard_edits(&desk.host.projects);
        // Going back keeps it as an edit, and discarding drops it.
        type_pitch(&mut desk);
        assert!(!desk.host.view.may_leave(NodeGraphAction::OpenCommonSettings(None)));
        desk.frames();
        assert!(desk.asks());
        desk.press(ng::leave::STAY);
        assert_eq!((desk.open().0, pitch(&desk.open().1)), (1, Some(5)));
        assert!(desk.host.view.undo_current() && pitch(&desk.open().1).is_none());
        type_pitch(&mut desk);
        desk.ask(Leaving::Host(Box::new(NodeGraphAction::OpenCommonSettings(None))));
        desk.press(ng::leave::discard::PAGE);
        assert_eq!((pitch(&desk.open().1), desk.host.view.has_unsaved_changes()), (None, false));
        assert_eq!(desk.host.asked, [NodeGraphAction::OpenCommonSettings(None)]);
        // Saving on the way out keeps it.
        type_pitch(&mut desk);
        desk.ask(Leaving::Open(2));
        desk.press(ng::leave::save::SWITCH);
        assert_eq!((desk.open().0, pitch(desk.saved(1).unwrap()), pitch(&desk.open().1)), (2, Some(5), None));
        // Typed in the default, it is in a copy that no file holds.
        desk.ask(Leaving::Open(0));
        assert!(!desk.asks());
        type_pitch(&mut desk);
        desk.ask(Leaving::Open(2));
        assert!(desk.asks() && is_unsaved_plan_id(desk.open().0) && pitch(&desk.open().1) == Some(5));
    }

    #[test]
    fn what_a_field_on_the_screen_holds_is_asked_about_as_the_app_is_quit() {
        let voice = |p: &Project| p.graph.nodes.iter().find(|n| n.id == "tts.self").unwrap().own_voice().map(str::to_owned);
        for keeps in [true, false] {
            let mut desk = Desk::new();
            desk.host.view.discard_edits(&desk.host.projects);
            desk.host.view.drawer = DetailDrawer::Closed;
            desk.host.view.settings.toggle_open("tts.self");
            desk.frames();
            let field = desk.ctx.accessibility().nodes.iter().find_map(|(_, n)| {
                let b = (n.role() == Role::TextInput && !n.is_disabled()).then(|| n.bounds())??;
                Some((((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32))
            });
            let (x, y) = field.expect("the voice is typed on the card");
            desk.press_at(x, y);
            desk.ctx.input.text = "Typed".into();
            desk.frames();
            assert!(desk.host.view.settings.has_draft() && voice(&desk.open().1).is_none(), "still being typed");
            // Quitting comes from outside, with the keyboard still in the field.
            assert!(!desk.host.view.may_leave(NodeGraphAction::Quit));
            desk.frames();
            assert!(desk.asks() && desk.host.asked.is_empty());
            desk.press(if keeps { ng::leave::save::QUIT } else { ng::leave::discard::QUIT });
            assert_eq!(voice(desk.saved(1).unwrap()).is_some_and(|name| name.contains("Typed")), keeps);
            assert_eq!(desk.host.asked, [NodeGraphAction::Quit]);
        }
    }

    #[test]
    fn a_change_that_waits_for_the_library_is_asked_about_and_taken_afterwards() {
        let pitch = |p: &Project| p.graph.nodes.iter().find(|n| n.id == "rvc.self").unwrap().own_pitch();
        let mut desk = Desk::new();
        desk.host.view.discard_edits(&desk.host.projects);
        desk.host.projects.busy = true;
        desk.host.view.settings.type_number("rvc.self", SettingId::RvcPitch, 5.);
        desk.ask(Leaving::Open(2));
        assert!(desk.asks() && pitch(&desk.open().1).is_none());
        assert!(desk.button(ng::leave::save::SWITCH).unwrap().2, "nothing is saved while the library is busy");
        desk.host.projects.busy = false;
        desk.frames();
        assert!(desk.asks());
        desk.press(ng::leave::save::SWITCH);
        assert_eq!((desk.open().0, pitch(desk.saved(1).unwrap())), (2, Some(5)));
        // Discarded while it waits, it does not come back once the library is free.
        desk.host.projects.busy = true;
        desk.host.view.settings.type_number("rvc.self", SettingId::RvcPitch, 7.);
        desk.ask(Leaving::Host(Box::new(NodeGraphAction::OpenCommonSettings(None))));
        desk.press(ng::leave::discard::PAGE);
        assert!(!desk.host.view.has_unsaved_changes());
        desk.host.projects.busy = false;
        desk.frames();
        assert_eq!((desk.open().0, pitch(&desk.open().1), desk.host.view.has_unsaved_changes()), (2, None, false));
    }

    #[test]
    fn a_change_that_waits_for_the_library_goes_into_the_copy() {
        let pitch = |p: &Project| p.graph.nodes.iter().find(|n| n.id == "rvc.self").unwrap().own_pitch();
        // The open workflow is saved, saved elsewhere since, or the default.
        for (id, changed) in [(1, false), (1, true), (0, false)] {
            let mut desk = Desk::new();
            desk.host.view.open_plan(id, &desk.host.projects);
            desk.host.projects.busy = true;
            desk.frames();
            desk.host.view.settings.type_number("rvc.self", SettingId::RvcPitch, 5.);
            desk.host.projects.saved[0].revision += u64::from(changed);
            desk.ask(Leaving::Duplicate(None));
            if desk.asks() {
                desk.press(ng::leave::discard::DUPLICATE_OPEN);
            }
            assert!(!desk.asks() && is_unsaved_plan_id(desk.open().0), "{id} {changed}");
            assert_eq!(pitch(&desk.open().1), None, "the library is still busy");
            desk.host.projects.busy = false;
            desk.frames();
            assert_eq!((desk.open().0, pitch(&desk.open().1)), (u64::MAX, Some(5)), "{id} {changed}");
            assert!(desk.host.view.undo_current() && pitch(&desk.open().1).is_none());
            assert!(desk.saved(1).is_some_and(|plan| pitch(plan).is_none()));
        }
    }

    #[test]
    fn a_copy_made_to_keep_the_edits_takes_the_undone_ones_too() {
        for gone in [true, false] {
            let mut desk = Desk::new();
            // Only undone edits are left when the file changes.
            assert!(desk.host.view.undo_current());
            assert_eq!(desk.open().1.name, "Plan A");
            if gone {
                desk.host.projects.saved.remove(0);
            } else {
                desk.host.projects.saved[0].revision += 1;
            }
            desk.frames();
            desk.ask(Leaving::Duplicate(None));
            assert!(!desk.asks());
            assert_eq!((desk.open().0, desk.open().1.name.as_str()), (u64::MAX, "Copy of Plan A"));
            for name in ["Copy of Edited", "Copy of Undone"] {
                assert!(desk.host.view.redo_current(), "{name}");
                assert_eq!(desk.open().1.name, name);
                assert_eq!((desk.open().1.id, desk.open().1.revision), (0, 0), "still no file's");
            }
            assert!(!desk.host.view.redo_current());
        }
    }

    #[test]
    fn a_step_to_a_workflow_that_went_leaves_the_edits_open() {
        let to_another: Vec<_> = steps().into_iter().filter(|leaving| leaving.saved_target() == Some(2)).collect();
        assert_eq!(to_another.len(), 4, "open, look at a node, duplicate and rename");
        for leaving in to_another {
            // It goes while the question is up, or the library finds out as the edits are saved.
            for saved in [false, true] {
                let mut desk = Desk::new();
                desk.ask(leaving.clone());
                assert!(desk.asks());
                if saved {
                    desk.host.goes_with_a_save = Some(2);
                    desk.press(leaving.labels().0);
                } else {
                    desk.host.projects.saved.retain(|p| p.id != 2);
                    desk.frames();
                }
                assert!(!desk.asks(), "{leaving:?}");
                assert!(desk.says(&ng::leave::GONE.to_string()), "{leaving:?}");
                assert_eq!((desk.open().0, desk.open().1.name.as_str()), (1, "Edited"), "{leaving:?}");
                assert_eq!(desk.saved(1).unwrap().name, if saved { "Edited" } else { "Plan A" });
                assert_eq!(desk.host.view.has_unsaved_changes(), !saved);
                assert_eq!(desk.host.view.redo_current(), !saved, "{leaving:?}");
            }
        }
    }

    #[test]
    fn closing_the_app_takes_over_a_question_that_is_already_up() {
        let mut desk = Desk::new();
        desk.ask(Leaving::Host(Box::new(NodeGraphAction::Restart)));
        assert!(!desk.host.view.may_leave(NodeGraphAction::Quit));
        desk.frames();
        assert_eq!(desk.host.asked, [NodeGraphAction::RestartPutOff]);
        desk.press(ng::leave::discard::QUIT);
        assert_eq!(desk.host.asked[1..], [NodeGraphAction::Quit]);
    }

    #[test]
    fn a_restart_is_put_off_only_when_another_step_replaces_it() {
        let host = |step| Leaving::Host(Box::new(step));
        for (first, second) in [
            (NodeGraphAction::Restart, NodeGraphAction::Restart),
            (NodeGraphAction::Quit, NodeGraphAction::Quit),
            (NodeGraphAction::Quit, NodeGraphAction::Restart),
        ] {
            let mut desk = Desk::new();
            desk.ask(host(first));
            desk.ask(host(second.clone()));
            assert!(desk.asks() && desk.host.asked.is_empty(), "{second:?}");
        }
    }

    #[test]
    fn opening_the_workflow_that_is_open_takes_the_question_back() {
        for leaving in steps() {
            let mut desk = Desk::new();
            let before = desk.open();
            desk.ask(leaving.clone());
            assert!(desk.asks(), "{leaving:?}");
            desk.host.view.open_workflow(before.0);
            desk.frames();
            assert!(!desk.asks(), "{leaving:?}");
            assert_eq!(desk.open(), before, "{leaving:?}");
            assert_eq!(desk.saved(1).unwrap().name, "Plan A");
            let put_off = leaving.restarts().then_some(NodeGraphAction::RestartPutOff);
            assert_eq!(desk.host.asked, put_off.into_iter().collect::<Vec<_>>());
            assert!(desk.host.view.redo_current() && desk.host.view.undo_current(), "{leaving:?}");
        }
    }

    #[test]
    fn a_copy_of_the_open_workflow_says_what_goes_into_it() {
        let mut desk = Desk::new();
        for (leaving, said) in [(Leaving::Duplicate(None), true), (Leaving::Duplicate(Some(2)), false), (Leaving::Open(2), false)] {
            desk.ask(leaving);
            assert_eq!(desk.says(&ng::leave::COPY.to_string()), said);
            assert_eq!(desk.says(&ng::leave::LOST_ORIGINAL.to_string()), said);
            assert_eq!(desk.says(&ng::leave::LOST.to_string()), !said);
            assert!(desk.says(&tr!(ng::leave::TITLE, name = "Edited").to_string()));
            desk.press(ng::leave::STAY);
        }
    }
}
