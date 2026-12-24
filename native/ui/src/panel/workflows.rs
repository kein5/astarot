//! The workflows on the panel: the one that is on, with its inputs and outputs, and the others.
use super::*;
use crate::io_flow::Projects;
use crate::io_switch::{IoState, on_or_off};
use crate::node_graph::LiveAudienceSummary;
use crate::node_graph::run_line::RunLine;
use crate::node_graph::run_state::{Observed, WorkflowRow};
use astarot_i18n::Key as Label;
use flow_text as words;

/// The workflows and what runs of them.
#[derive(Debug, Clone)]
pub struct WorkflowsView {
    pub projects: Projects,
    pub audience: LiveAudienceSummary,
    /// The workflow that runs, as the core has it.
    pub running: Option<Project>,
    /// The core has ended, so nothing about it is known.
    pub offline: bool,
}

impl WorkflowsView {
    fn observed(&self) -> Observed<'_> {
        let last = self.projects.last_stop;
        Observed {
            default: &self.projects.default,
            applied: self.projects.active.as_ref(),
            running: self.running.as_ref(),
            audience: &self.audience,
            offline: self.offline,
            stop_failed: last.is_some_and(|(_, confirmed)| !confirmed),
            just_stopped: last.is_some_and(|(_, confirmed)| confirmed) && !self.audience.any_live(),
        }
    }

    /// The workflow that the panel follows: the one that runs, or the applied one.
    fn current(&self) -> &Project {
        self.running.as_ref().or(self.projects.active.as_ref()).unwrap_or(&self.projects.default)
    }

    fn project(&self, id: u64) -> &Project {
        let current = self.current();
        self.projects.saved.iter().find(|project| project.id == id)
            .unwrap_or(if id == current.id { current } else { &self.projects.default })
    }

    /// The files that the applied workflow saves, and what is told of those saved before. Nothing
    /// where there are none.
    pub(super) fn files(&self) -> Option<(IoState, String)> {
        let projects = &self.projects;
        if projects.saving.is_some() {
            return Some((IoState::On, words::FILE_LIVE.to_string()));
        }
        let failed = projects.file_problems.first().cloned()
            .or_else(|| projects.incomplete.then(|| words::FILE_INCOMPLETE.to_string()))
            .or_else(|| projects.saving_notice.filter(|notice| is_failure(*notice)).map(|notice| notice.to_string()));
        if let Some(why) = failed {
            return Some((IoState::Failed, why));
        }
        if let Some(update) = projects.file_updates.first() {
            return Some((IoState::Off, update.clone()));
        }
        projects.active.as_ref().filter(|project| project.has_files())
            .map(|_| (on_or_off(false).0, companion::FILES_OFF.to_string()))
    }
}

/// Whether `project` has a node of these kinds that is on. The default workflow is what the
/// settings are, so all of its nodes count.
pub(super) fn uses(project: &Project, kinds: &[&str]) -> bool {
    project.graph.nodes.iter()
        .any(|node| kinds.contains(&node.kind.as_str()) && (project.id == 0 || project.graph.node_is_enabled_in_graph(&node.id)))
}

/// The line under the name of a workflow. The icons of the `current` one are the buttons under its
/// row, so its line has only the words.
fn quiet_line(line: &RunLine, current: bool) -> Option<RunLine> {
    let line = if current { RunLine { parts: vec![], alert: line.alert } } else { line.clone() };
    (!line.is_empty()).then_some(line)
}

/// What the panel keeps of its workflows.
#[derive(Debug, Default)]
pub(super) struct Kept {
    others_open: bool,
    /// The workflow that the keyboard turned on. Its row moves up when it starts, and its switch
    /// waits until then, so the keyboard would be on nothing.
    followed: Option<Followed>,
}

#[derive(Debug)]
struct Followed {
    id: u64,
    /// Its switch, in the frames that it takes the keyboard in.
    switch: Option<Response>,
}

impl Kept {
    /// Ends a frame of the panel, after all of its controls. `keyboard` is the one that has the
    /// keyboard.
    pub fn end(&mut self, ui: &mut Ui<'_>, keyboard: Option<&Response>) {
        let Some(followed) = &mut self.followed else { return };
        let switch = followed.switch.take();
        match (keyboard, switch) {
            (None, Some(switch)) if !ui.input().pressed => {
                ui.focus(&switch);
                ui.request_repaint();
            }
            // The user went on, with the keyboard or the pointer.
            (Some(on), Some(switch)) if on.id() != switch.id() => self.followed = None,
            (Some(_), None) => self.followed = None,
            _ if ui.input().pressed => self.followed = None,
            _ => {}
        }
    }
}

impl ControlPanel {
    /// The workflow that is on: its row, and its inputs and outputs. Then the other workflows.
    pub(super) fn workflows(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let current = cx.workflows.map(WorkflowsView::current);
        ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
            if let Some(view) = cx.talk.as_ref().filter(|v| crate::settings::talk_ai::visible(v)) {
                ui.key(("talk", view.generation), |ui| {
                    card(ui, theme, |ui| card_body(ui, theme, theme.spacing.small, |ui| self.talk_controls(ui, cx, view, actions)));
                });
            }
            // Above the icons, where a low panel shows it without scrolling.
            if let Some(refusal) = cx.switch_refusal.filter(|refusal| !cx.switches.iter().any(|switch| Some(switch.feature) == refusal.feature)) {
                ui.key("refusal", |ui| ui.column().w_fill().gap(theme.spacing.small).children(|ui| self.refusal(ui, theme, refusal, actions)));
            }
            if let Some(view) = cx.workflows {
                ui.key("notice", |ui| self.notice(ui, theme, view, actions));
            }
            if !cx.switches.is_empty() || cx.workflows.is_some() {
                // By its name: what comes or goes above leaves the keyboard on its button.
                ui.key("current", |ui| card(ui, theme, |ui| {
                    if let Some(view) = cx.workflows {
                        let rows = view.observed().rows(&view.projects.saved);
                        if let Some(row) = rows.iter().find(|row| row.id == view.current().id) {
                            self.workflow_row(ui, cx, view, row, true, actions);
                        }
                    }
                    self.strip(ui, cx, current, actions);
                }));
            }
            if let Some(view) = cx.workflows {
                ui.key("others", |ui| self.others(ui, cx, view, actions));
            }
        });
    }

    /// What is told of a start or a stop, until the user closes it. How one went well shows in the
    /// icons.
    fn notice(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, view: &WorkflowsView, actions: &mut Vec<PanelAction>) {
        let told = view.projects.notice.filter(|notice| matches!(*notice, words::STOPPING | words::STOP_FAILED | words::INVALID_PROJECT));
        if let Some(notice) = told {
            self.dismissible(ui, theme, notice, actions);
        }
    }

    fn dismissible(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, notice: Label, actions: &mut Vec<PanelAction>) {
        ui.row().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            ui.column().w_fill().children(|ui| {
                let tone = if is_failure(notice) { ReadoutTone::Failed } else { ReadoutTone::Info };
                status_readout(ui, theme, tone, &notice.to_string());
            });
            // It goes by itself once the stop has ended.
            if notice != words::STOPPING {
                let close = icon_button(ui, IconName::Close, &words::DISMISS_NOTICE.to_string(), None);
                self.stops.add(&close);
                if close.clicked() {
                    actions.push(PanelAction::DismissNotice);
                }
            }
        });
    }

    /// A workflow: its name, the way to it in the graph, and its switch, which turns it on or stops
    /// everything. What needs the user is said under the name.
    fn workflow_row(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &WorkflowsView, row: &WorkflowRow, current: bool, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let (projects, project) = (&view.projects, view.project(row.id));
        let translator = projects.translator_words(project).map(|told| told.to_string());
        let ready = cx.ready && row.can_switch && !projects.busy && !projects.stopping;
        let disabled = !ready || !row.run.on && !project.provider_matches(&projects.default);
        let mut on = row.run.on;
        let mut open = None;
        let line = quiet_line(&row.run.line, current);
        let apart = narrower_than(PAIRED_MIN_WIDTH, ui.window_size().0, theme);
        let face = RowWords { strong: current, line: line.as_ref(), hint: row.run.line.alert.map(|_| row.run.detail.as_str()), apart, ..RowWords::new(&row.name) };
        let switch = switch_row(ui, theme, face, &mut on, Said { name: &row.name, detail: Some(&row.run.detail) }, disabled, |ui| {
            // i18n-exempt: the name is the user's own
            let said = format!("{} · {}", words::OPEN_IN_GRAPH, row.name);
            open = Some(icon_button(ui, IconName::ExternalLink, &words::OPEN_IN_GRAPH.to_string(), Some(&said)));
        });
        if let Some(open) = open {
            self.stops.add(&open);
            if open.clicked() {
                actions.push(PanelAction::OpenInGraph(row.id));
            }
        }
        if !disabled {
            self.stops.add(&switch);
            if let Some(followed) = self.kept.followed.as_mut().filter(|followed| followed.id == row.id) {
                followed.switch = Some(switch.clone());
            }
        }
        if switch.changed() {
            self.kept.followed = (switch.focused() && !switch.clicked() && !row.run.on).then(|| Followed { id: row.id, switch: Some(switch.clone()) });
            actions.push(if row.run.on { PanelAction::StopAll } else { PanelAction::ApplyProject(Box::new(project.clone())) });
        }
        if let Some(told) = translator {
            card_body(ui, theme, theme.spacing.small, |ui| status_readout(ui, theme, ReadoutTone::Warning, &told));
        }
    }

    /// The workflows that are not on, under an arrow.
    fn others(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &WorkflowsView, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let current = view.current().id;
        let rows = view.observed().rows(&view.projects.saved);
        if rows.iter().all(|row| row.id == current) {
            return;
        }
        card(ui, theme, |ui| {
            let name = companion::OTHERS.to_string();
            fold_row(ui, theme, &mut self.stops, RowWords::new(&name), &name, &mut self.kept.others_open);
            if self.kept.others_open {
                for row in rows.iter().filter(|row| row.id != current) {
                    ui.key(("workflow", row.id), |ui| self.workflow_row(ui, cx, view, row, false, actions));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_graph::run_line::{Alert, Part, PartState};

    #[test]
    fn the_inputs_and_outputs_of_the_current_workflow_are_drawn_once() {
        let icons = RunLine { parts: vec![Part { kind: "core.speaker", state: PartState::Failed }], alert: None };
        let failed = RunLine { alert: Some(Alert { words: words::STOP_FAILED, failed: true }), ..icons.clone() };
        assert_eq!(quiet_line(&failed, true), Some(RunLine { parts: vec![], alert: failed.alert }));
        assert_eq!(quiet_line(&icons, true), None);
        for line in [&failed, &icons] {
            assert_eq!(quiet_line(line, false).as_ref(), Some(line));
        }
    }
}
