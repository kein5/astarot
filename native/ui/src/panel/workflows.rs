//! The workflows on the panel: the one that is on, with a switch for each feature its nodes use,
//! what is on beside it, and the other workflows.
use super::*;
use crate::io_flow::{Projects, saved_files};
use crate::language_names;
use crate::node_graph::run_state::{Observed, WorkflowRow};
use crate::node_graph::{LiveAudienceSummary, catalog, feature_kinds};
use crate::path_picker::PathPicker;
use astarot_core::controller::messages::plan::files::WAV;
use astarot_i18n::Key as Label;
use flow_text as words;

/// The switches in the order of a message's way: the inputs, what works on them, the outputs.
const ORDER: [Feature; 6] = [Feature::MicInput, Feature::Listening, Feature::ChatReading, Feature::Translation, Feature::Tts, Feature::Rvc];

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
}

/// Whether `project` has a node of these kinds that is on. The default workflow is what the
/// settings are, so all of its nodes count.
fn uses(project: &Project, kinds: &[&str]) -> bool {
    project.graph.nodes.iter()
        .any(|node| kinds.contains(&node.kind.as_str()) && (project.id == 0 || project.graph.node_is_enabled_in_graph(&node.id)))
}

/// What tells the nodes behind a switch from others of their kind: a name of the user's own, or the
/// program that runs them.
fn node_names(project: &Project, feature: Feature) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    for node in project.graph.nodes.iter().filter(|node| feature_kinds(feature).contains(&node.kind.as_str())) {
        if project.id != 0 && !project.graph.node_is_enabled_in_graph(&node.id) {
            continue;
        }
        let name = node.custom_name().map(str::to_owned).or_else(|| catalog::runtime_label(&node.kind));
        names.extend(name.filter(|name| !names.contains(name)));
    }
    (!names.is_empty()).then(|| names.join(&words::LIST_SEPARATOR.to_string()))
}

/// What the panel keeps of its workflows.
#[derive(Debug)]
pub(super) struct Workflows {
    others_open: bool,
    files_open: bool,
    folder: PathPicker,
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

impl Default for Workflows {
    fn default() -> Self {
        Self { others_open: false, files_open: false, folder: PathPicker::new("panel", "record-folder"), followed: None }
    }
}

impl Workflows {
    /// Ends a frame of the panel, after all of its controls. `keyboard` is the one that has the
    /// keyboard.
    pub fn end(&mut self, ui: &mut Ui<'_>, keyboard: Option<&Response>) {
        self.folder.collect(ui);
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
    /// The workflow that is on: its row, a switch for each feature its nodes use, the files it saves
    /// and its languages. Then what is on beside it, and the other workflows.
    pub(super) fn switches(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let mut switches: Vec<&SwitchView> = cx.switches.iter().collect();
        switches.sort_by_key(|switch| ORDER.iter().position(|feature| *feature == switch.feature));
        let current = cx.workflows.map(WorkflowsView::current);
        // Before the workflows are read, every switch keeps its place.
        let (inside, outside): (Vec<_>, Vec<_>) = switches.into_iter()
            .partition(|switch| current.is_none_or(|project| uses(project, feature_kinds(switch.feature))));
        // A feature that no node uses has no place here, unless it is on or there is something to say of it.
        let outside: Vec<_> = outside.into_iter().filter(|switch| {
            let feature = Some(switch.feature);
            switch.on || switch.pending || cx.explained == feature || cx.switch_refusal.is_some_and(|refusal| refusal.feature == feature)
        }).collect();
        ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
            if let Some(view) = cx.talk.as_ref().filter(|v| crate::settings::talk_ai::visible(v)) {
                ui.key(("talk", view.generation), |ui| {
                    card(ui, theme, |ui| card_body(ui, theme, theme.spacing.small, |ui| self.talk_controls(ui, cx, view, actions)));
                });
            }
            // Above the switches, where a low panel shows it without scrolling.
            if let Some(refusal) = cx.switch_refusal.filter(|refusal| !cx.switches.iter().any(|switch| Some(switch.feature) == refusal.feature)) {
                ui.key("refusal", |ui| ui.column().w_fill().gap(theme.spacing.small).children(|ui| self.refusal(ui, theme, refusal, actions)));
            }
            if let Some(view) = cx.workflows {
                ui.key("notice", |ui| self.notice(ui, theme, view, actions));
            }
            if !inside.is_empty() || cx.workflows.is_some() || cx.languages.is_some() {
                // By its name: what comes or goes above leaves the keyboard on its switch.
                ui.key("switches", |ui| card(ui, theme, |ui| {
                    if let Some(view) = cx.workflows {
                        let rows = view.observed().rows(&view.projects.saved);
                        if let Some(row) = rows.iter().find(|row| row.id == view.current().id) {
                            self.workflow_row(ui, cx, view, row, true, actions);
                        }
                    }
                    for switch in inside {
                        // Each row by its feature: a reason that opens or closes under one switch
                        // leaves the identity of the others, and the keyboard on the switch it was on.
                        let names = current.and_then(|project| node_names(project, switch.feature));
                        ui.key(("switch", switch.feature.id()), |ui| self.switch_row(ui, cx, switch, names, actions));
                    }
                    if current.is_some_and(|project| uses(project, &["core.caption"])) && let Some(shown) = cx.caption_overlay {
                        ui.key("captions", |ui| self.captions_row(ui, cx, shown, actions));
                    }
                    if let Some(view) = cx.workflows {
                        ui.key("files", |ui| self.files(ui, cx, view, actions));
                    }
                    match current.filter(|project| project.id != 0) {
                        // They are changed in the graph, where the workflow keeps them.
                        Some(project) => words_row(ui, theme, &workflow_preset::NAME.to_string(), &language_names::preset(&project.languages())),
                        None => ui.key("languages", |ui| self.language_settings(ui, cx, true, actions)),
                    }
                }));
            }
            if !outside.is_empty() {
                let heading = companion::OUTSIDE.to_string();
                ui.key("outside", |ui| group(ui, Style::default().w_fill().gap(theme.spacing.xsmall), &heading, |ui| {
                    ui.text(&heading).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                    card(ui, theme, |ui| for switch in outside {
                        ui.key(("switch", switch.feature.id()), |ui| self.switch_row(ui, cx, switch, None, actions));
                    });
                }));
            }
            if let Some(view) = cx.workflows {
                ui.key("others", |ui| self.others(ui, cx, view, actions));
            }
        });
    }

    /// What is told of a start or a stop, until the user closes it. How one went well shows in the
    /// switches.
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
                    actions.push(PanelAction::Files(FileAction::DismissNotice));
                }
            }
        });
    }

    /// A workflow: its name, its inputs and outputs as in the sidebar, the way to it in the graph,
    /// and its switch, which turns it on or stops everything.
    fn workflow_row(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &WorkflowsView, row: &WorkflowRow, current: bool, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let (projects, project) = (&view.projects, view.project(row.id));
        let translator = projects.translator_words(project).map(|told| told.to_string());
        let ready = cx.ready && row.can_switch && !projects.busy && !projects.stopping;
        let disabled = !ready || !row.run.on && !project.provider_matches(&projects.default);
        let mut on = row.run.on;
        let mut open = None;
        let line = (!row.run.line.is_empty()).then_some(&row.run.line);
        let apart = narrower_than(PAIRED_MIN_WIDTH, ui.window_size().0, theme);
        let face = RowWords { strong: current, line, hint: Some(&row.run.detail), apart, ..RowWords::new(&row.name) };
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
            if let Some(followed) = self.workflows.followed.as_mut().filter(|followed| followed.id == row.id) {
                followed.switch = Some(switch.clone());
            }
        }
        if switch.changed() {
            self.workflows.followed = (switch.focused() && !switch.clicked() && !row.run.on).then(|| Followed { id: row.id, switch: Some(switch.clone()) });
            actions.push(if row.run.on { PanelAction::StopAll } else { PanelAction::ApplyProject(Box::new(project.clone())) });
        }
        if let Some(told) = translator {
            card_body(ui, theme, theme.spacing.small, |ui| status_readout(ui, theme, ReadoutTone::Warning, &told));
        }
    }

    fn captions_row(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, shown: bool, actions: &mut Vec<PanelAction>) {
        let name = route_text::CAPTION_OVERLAY.to_string();
        let mut on = shown;
        let switch = switch_row(ui, cx.theme, RowWords::new(&name), &mut on, Said { name: &name, detail: None }, !cx.ready, |_| ());
        if cx.ready {
            self.stops.add(&switch);
        }
        if switch.changed() {
            actions.push(PanelAction::ToggleCaptionOverlay);
        }
    }

    /// The files the applied workflow saves: whether they are being saved, and under an arrow where
    /// to, and what is wrong with those saved before.
    fn files(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &WorkflowsView, actions: &mut Vec<PanelAction>) {
        let (theme, projects) = (cx.theme, &view.projects);
        let saves = projects.active.as_ref().filter(|project| project.has_files());
        let notice = projects.saving_notice;
        if saves.is_none() && projects.saving.is_none() && projects.file_updates.is_empty()
            && projects.file_problems.is_empty() && projects.warning_ids.is_empty() && notice.is_none()
        {
            return;
        }
        let lines: Vec<String> = [
            projects.saving.map(|_| words::FILE_LIVE.to_string()),
            projects.incomplete.then(|| words::FILE_INCOMPLETE.to_string()),
            projects.file_updates.first().or(projects.file_finished.as_ref().filter(|_| projects.saving.is_none() && !projects.incomplete)).cloned(),
        ].into_iter().flatten().collect();
        let name = words::STOP_FILES.to_string();
        let note = lines.join("\n");
        let face = RowWords { note: (!note.is_empty()).then_some(note.as_str()), ..RowWords::new(&name) };
        fold_row(ui, theme, &mut self.stops, face, &name, &mut self.workflows.files_open);
        if !self.workflows.files_open {
            return;
        }
        card_body(ui, theme, theme.spacing.small, |ui| {
            for line in projects.file_updates.iter().skip(1) {
                status_readout(ui, theme, ReadoutTone::Info, line);
            }
            for line in &projects.file_problems {
                status_readout(ui, theme, ReadoutTone::Warning, line);
            }
            if !projects.warning_ids.is_empty()
                && ui.key(("file-warnings", &projects.warning_ids), |ui| self.small_button(ui, words::FILE_ACK, true))
            {
                actions.push(PanelAction::Files(FileAction::Acknowledge(projects.warning_ids.clone())));
            }
            if let Some(notice) = notice {
                self.dismissible(ui, theme, notice, actions);
            }
            if let Some(project) = saves.filter(|_| projects.saving.is_none()) {
                self.save_files(ui, cx, view, project, actions);
            }
        });
    }

    /// Where the files of `project` go. Its folder is looked up and shown before anything is written.
    fn save_files(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &WorkflowsView, project: &Project, actions: &mut Vec<PanelAction>) {
        let (theme, projects) = (cx.theme, &view.projects);
        let quiet = theme.palette.secondary_text;
        for file in saved_files(project) {
            ui.text(file).w_fill().text_size(theme.typography.description).text_color(quiet);
        }
        // A saved chat answer is no part of the recording.
        if project.files[1] & WAV != 0 {
            ui.text(words::FILE_CHAT_SCOPE).w_fill().text_size(theme.typography.description).text_color(quiet);
        }
        let free = cx.ready && !projects.busy;
        self.workflows.folder.show(ui, Some(&mut self.stops), words::FILE_FOLDER, words::PICK_FOLDER, PickKind::Folder, free);
        let ready = free && self.workflows.folder.ready(ui);
        let folder = self.workflows.folder.path.clone();
        let start = FileAction::Start(Box::new(project.clone()), folder.clone(), projects.epoch);
        if let Some((_, path, id)) = projects.prepared.as_ref().filter(|(pending, ..)| *pending == start) {
            ui.text(tr!(words::FILE_DESTINATION, path = path.clone())).w_fill();
            if ui.key(("confirm-folder", *id), |ui| self.small_button(ui, words::FILE_START, ready)) {
                actions.push(PanelAction::Files(FileAction::Confirm(*id)));
            }
            if self.small_button(ui, words::FILE_CANCEL, ready) {
                actions.push(PanelAction::Files(FileAction::CancelDestination));
            }
        } else if self.small_button(ui, words::FILE_CHECK, ready) {
            actions.push(PanelAction::Files(start));
        }
        if self.small_button(ui, words::FILE_RECOVER, ready) {
            actions.push(PanelAction::Files(FileAction::Recover(folder)));
        }
    }

    fn small_button(&mut self, ui: &mut Ui<'_>, label: Label, enabled: bool) -> bool {
        let button = ui.button(label.to_string()).small().outline().self_stretch().disabled(!enabled).response();
        if enabled {
            self.stops.add(&button);
        }
        button.clicked()
    }

    /// The workflows that are not on, under an arrow, and the languages of the default one while it
    /// is among them.
    fn others(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &WorkflowsView, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let current = view.current().id;
        let rows = view.observed().rows(&view.projects.saved);
        if rows.iter().all(|row| row.id == current) {
            return;
        }
        card(ui, theme, |ui| {
            let name = companion::OTHERS.to_string();
            fold_row(ui, theme, &mut self.stops, RowWords::new(&name), &name, &mut self.workflows.others_open);
            if self.workflows.others_open {
                for row in rows.iter().filter(|row| row.id != current) {
                    ui.key(("workflow", row.id), |ui| self.workflow_row(ui, cx, view, row, false, actions));
                }
            }
            if current != 0 {
                ui.key("languages", |ui| self.language_settings(ui, cx, false, actions));
            }
        });
    }
}
