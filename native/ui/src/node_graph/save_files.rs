//! The dialog of what the applied workflow saves to files: which files, the folder they go to, what
//! is under way, and what is wrong with those saved before. The control panel and the card of a
//! file open it.
//!
//! Nothing here ends a save: Stop all does, together with everything else (decided on 2026-12-23).
use super::*;
use crate::io_flow::{is_failure, saved_files};
use crate::path_picker::PathPicker;
use astarot_core::controller::messages::plan::files::WAV;
use astarot_platform::{MAIN_WINDOW_SCOPE, PickKind};
use flow_text as words;
use segal_cpui::dialog;

/// The folder stays when the dialog closes, so that it is not typed again.
#[derive(Debug)]
pub(super) struct SaveFiles {
    folder: PathPicker,
}

impl Default for SaveFiles {
    fn default() -> Self {
        Self { folder: PathPicker::new(MAIN_WINDOW_SCOPE, "record-folder") }
    }
}

impl SaveFiles {
    pub fn collect(&mut self, ui: &mut Ui<'_>) {
        self.folder.collect(ui);
    }

    /// Answers whether the dialog is done.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, key: &'static str, actions: &mut Vec<NodeGraphAction>) -> bool {
        let (theme, projects) = (cx.theme, cx.projects);
        let quiet = theme.palette.secondary_text;
        let free = cx.voice_ready && !projects.busy;
        let applied = projects.active.as_ref().filter(|project| project.has_files() && projects.saving.is_none());
        let answer = dialog(ui, theme, key, &words::STOP_FILES.to_string(), |ui| {
            let mut act = |action| actions.push(NodeGraphAction::Files(action));
            let mut updates = projects.file_updates.iter().chain(projects.file_finished.iter().filter(|_| projects.saving.is_none() && !projects.incomplete)).peekable();
            if projects.saving.is_some() || updates.peek().is_some() {
                ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(theme.palette.surface).rounded(theme.radii.control).children(|ui| {
                    if projects.saving.is_some() {
                        status_readout(ui, theme, ReadoutTone::Info, &words::FILE_LIVE.to_string());
                        ui.text(ng::save_files::ENDS.to_string()).w_fill().text_color(quiet);
                    }
                    for line in updates {
                        ui.text(line).w_fill();
                    }
                });
            }
            if let Some(notice) = projects.saving_notice {
                let background = if is_failure(notice) {
                    segal_cpui::tint_over(theme.palette.failed_tint, theme.palette.surface)
                } else {
                    theme.palette.surface
                };
                ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(background).rounded(theme.radii.control).children(|ui| {
                    status_readout(ui, theme, if is_failure(notice) { ReadoutTone::Failed } else { ReadoutTone::Info }, &notice.to_string());
                });
            }
            if !projects.file_problems.is_empty() || !projects.warning_ids.is_empty() {
                ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(segal_cpui::tint_over(theme.palette.warning_tint, theme.palette.surface)).rounded(theme.radii.control).children(|ui| {
                    ui.row().w_fill().flex_wrap().items_center().gap(theme.spacing.small).children(|ui| {
                        ui.text(format!("{} ({})", words::FILE_WARNINGS, projects.file_problems.len())).w_fill();
                        if !projects.warning_ids.is_empty()
                            && ui.key(("file-warnings", &projects.warning_ids), |ui| ui.button(words::FILE_ACK.to_string()).small().outline().clicked())
                        {
                            act(FileAction::Acknowledge(projects.warning_ids.clone()));
                        }
                    });
                    for line in &projects.file_problems {
                        ui.text(line).w_fill();
                    }
                });
            }
            let nothing_shown = projects.saving.is_none()
                && projects.file_updates.is_empty()
                && (projects.file_finished.is_none() || projects.incomplete)
                && projects.file_problems.is_empty()
                && projects.saving_notice.is_none();
            let mut start = None;
            if let Some(project) = applied {
                ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(theme.palette.surface).rounded(theme.radii.control).children(|ui| {
                    for (source, formats) in saved_files(project) {
                        ui.row().w_fill().items_center().flex_wrap().gap(theme.spacing.small).children(|ui| {
                            ui.text(&source).text_size(theme.typography.body);
                            for format in formats {
                                segal_cpui::components::state_chip(ui, theme, &format, ReadoutTone::Info);
                            }
                        });
                    }
                    // A saved chat answer is no part of the recording.
                    if project.files[1] & WAV != 0 {
                        ui.text(words::FILE_CHAT_SCOPE).text_size(theme.typography.description).w_fill().text_color(quiet);
                    }
                });
                let field = self.folder.show(ui, theme, None, words::FILE_FOLDER, words::PICK_FOLDER, PickKind::Folder, free);
                ui.focus_on_open(&field);
                start = Some(FileAction::Start(Box::new(project.clone()), self.folder.path.clone(), projects.epoch));
            } else if nothing_shown {
                status_readout(ui, theme, ReadoutTone::Info, &ng::save_files::NO_FILES.to_string());
            }
            let ready = free && self.folder.ready(ui);
            // Looked up and shown before anything is written.
            let checked = projects.prepared.as_ref().filter(|(pending, ..)| start.as_ref() == Some(pending));
            if let Some((_, path, _)) = checked {
                let shown_path = crate::path_picker::display_path(path);
                ui.column().w_fill().p(theme.spacing.small).rounded(theme.radii.control).bg(theme.palette.surface_elevated).children(|ui| {
                    ui.text(tr!(words::FILE_DESTINATION, path = shown_path.as_ref())).mono().w_fill();
                });
            }
            ui.row().w_fill().flex_wrap().items_center().gap(theme.spacing.small).children(|ui| {
            if applied.is_some()
                && ui.button(words::FILE_RECOVER.to_string()).small().link().disabled(!ready).clicked() && ready
            {
                act(FileAction::Recover(self.folder.path.clone()));
            }
            crate::confirm::answers(ui, theme, |ui| {
                let close = ui.button(ng::save_files::CLOSE.to_string()).outline().response();
                if applied.is_none() {
                    ui.focus_on_open(&close);
                }
                if let Some(start) = start {
                    let (label, action) = match checked {
                        Some((.., id)) => (words::FILE_START, FileAction::Confirm(*id)),
                        None => (words::FILE_CHECK, start),
                    };
                    if ui.button(label.to_string()).primary().disabled(!ready).clicked() {
                        act(action);
                    }
                }
                if close.clicked() && checked.is_some() {
                    act(FileAction::CancelDestination);
                }
                close.clicked()
            })
            })
        });
        answer == Some(true) || !ui.is_dialog_open(key)
    }
}

#[cfg(test)]
mod tests {
    use super::super::rail::tests::Shown;
    use super::*;
    use cpui::accesskit::Role;
    use cpui::{FileDialogKind, Offscreen};

    fn says(shown: &Shown, words: &str) -> bool {
        shown.1.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value()].into_iter().flatten().any(|text| text.contains(words)))
    }

    fn asked(shown: &mut Shown) -> Vec<FileAction> {
        std::mem::take(&mut shown.0.done).into_iter().filter_map(|action| match action {
            NodeGraphAction::Files(action) => Some(action),
            _ => None,
        }).collect()
    }

    fn folder(shown: &Shown) -> Option<String> {
        let name = words::FILE_FOLDER.to_string();
        shown.1.accessibility().nodes.iter().find(|(_, n)| n.role() == Role::TextInput && n.label() == Some(&name)).and_then(|(_, n)| n.value().map(str::to_owned))
    }

    /// A frame that the pickers it opens are told of.
    fn picker(shown: &mut Shown) -> Option<(cpui::Id, cpui::FileDialog)> {
        shown.1.frame(&mut Offscreen::new(870., 654., 1.).unwrap(), &mut shown.0).file_dialog
    }

    /// The dialog over the graph of an applied workflow that saves the audio of what is read aloud.
    fn opened() -> (Shown, Project) {
        let mut shown = Shown::new((870., 654.), 100);
        let mut project = shown.0.projects.saved[0].clone();
        project.files = [0, WAV, 0, 0];
        shown.0.projects.active = Some(project.clone());
        shown.0.projects.epoch = 7;
        shown.0.view.ask_for_files();
        shown.frames(3);
        (shown, project)
    }

    #[test]
    fn the_folder_is_chosen_and_shown_before_anything_is_written() {
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            let (mut shown, project) = opened();
            assert!(says(&shown, &words::FILE_CHAT_SCOPE.to_string()), "{language}: typed messages are saved too");
            assert!(shown.button(words::FILE_CHECK).unwrap().is_disabled(), "{language}: no folder yet");
            // The picker only fills the field, and one that is closed leaves it.
            for picked in [vec!["/tmp/録音".into()], vec![]] {
                let r = shown.place(words::PICK_FOLDER);
                shown.1.input.pointer = Some((r.x + r.w / 2., r.y + r.h / 2.));
                (shown.1.input.pressed, shown.1.input.down) = (true, true);
                shown.frames(1);
                (shown.1.input.pressed, shown.1.input.down, shown.1.input.released) = (false, false, true);
                let released = picker(&mut shown);
                shown.1.input.released = false;
                let (id, dialog) = released.or_else(|| picker(&mut shown)).expect("the picker");
                assert_eq!(dialog.kind, FileDialogKind::OpenFolder);
                shown.1.input.file_dialog = Some((id, picked));
                assert!(picker(&mut shown).is_none());
                shown.1.input.file_dialog = None;
                shown.frames(2);
                assert_eq!((folder(&shown).as_deref(), asked(&mut shown)), (Some("/tmp/録音"), vec![]), "{language}");
            }
            shown.click(words::FILE_CHECK);
            let start = FileAction::Start(Box::new(project), "/tmp/録音".into(), 7);
            assert_eq!(asked(&mut shown), std::slice::from_ref(&start), "{language}");
            // The folder as it was found is the one that is agreed to.
            shown.0.projects.prepared = Some((start, "/private/tmp".into(), 3));
            shown.frames(2);
            assert!(says(&shown, "/private/tmp"), "{language}");
            shown.click(words::FILE_START);
            assert_eq!(asked(&mut shown), [FileAction::Confirm(3)], "{language}");
        }
    }

    #[test]
    fn a_save_that_goes_on_says_what_ends_it_and_has_no_way_to_end_it_alone() {
        let _language = astarot_i18n::testing::use_language("ja");
        let (mut shown, _) = opened();
        shown.0.projects.saving = Some(1);
        shown.frames(2);
        assert!(says(&shown, &words::FILE_LIVE.to_string()) && says(&shown, &ng::save_files::ENDS.to_string()));
        assert!(shown.button(words::FILE_CHECK).is_none() && folder(&shown).is_none());
        shown.click(ng::save_files::CLOSE);
        assert_eq!(asked(&mut shown), []);
        assert!(!says(&shown, &words::FILE_LIVE.to_string()), "it closed");
        // Opened again, with the keyboard on the way out.
        shown.0.view.ask_for_files();
        shown.frames(3);
        assert!(says(&shown, &words::FILE_LIVE.to_string()));
    }

    #[test]
    fn what_went_wrong_shows_without_a_workflow_that_saves_and_is_put_away() {
        let _language = astarot_i18n::testing::use_language("en");
        let (mut shown, _) = opened();
        let projects = &mut shown.0.projects;
        (projects.active, projects.incomplete, projects.warning_ids) = (None, true, vec![1, 3]);
        projects.file_problems = vec!["A file has a gap.".into()];
        projects.saving_notice = Some(words::FILE_ERROR);
        projects.file_finished = Some("Saving finished (1)".into());
        shown.frames(2);
        assert!(says(&shown, "A file has a gap.") && says(&shown, &words::FILE_ERROR.to_string()));
        assert!(!says(&shown, "Saving finished (1)"), "not next to files that are incomplete");
        shown.click(words::FILE_ACK);
        assert_eq!(asked(&mut shown), [FileAction::Acknowledge(vec![1, 3])]);
    }

    /// What the dialog asked for goes when it closes: a folder that was looked up is not written to.
    #[test]
    fn closing_takes_back_the_folder_that_was_looked_up_and_keeps_what_was_typed() {
        let _language = astarot_i18n::testing::use_language("ja");
        let (mut shown, project) = opened();
        shown.1.input.text = "/tmp/a".into();
        shown.frames(1);
        shown.1.input.text.clear();
        shown.frames(2);
        let start = FileAction::Start(Box::new(project), "/tmp/a".into(), 7);
        shown.0.projects.prepared = Some((start, "/tmp/a".into(), 3));
        shown.frames(2);
        shown.click(ng::save_files::CLOSE);
        assert_eq!(asked(&mut shown), [FileAction::CancelDestination]);
        shown.0.projects.prepared = None;
        shown.0.view.ask_for_files();
        shown.frames(3);
        assert_eq!(folder(&shown).as_deref(), Some("/tmp/a"));
    }

    #[test]
    fn dialog_explains_when_no_file_input_is_applied_and_strips_verbatim_prefix() {
        let _language = astarot_i18n::testing::use_language("en");
        let (mut shown, mut project) = opened();
        project.files = [0; 4];
        shown.0.projects.active = Some(project);
        shown.frames(2);
        assert!(says(&shown, &ng::save_files::NO_FILES.to_string()), "modal must not be empty when no file input is active");

        let (mut shown, project) = opened();
        shown.1.input.text = r"C:\logs".into();
        shown.frames(1);
        shown.1.input.text.clear();
        shown.frames(2);
        let start = FileAction::Start(Box::new(project), r"C:\logs".into(), 7);
        shown.0.projects.prepared = Some((start, r"\\?\C:\logs".into(), 9));
        shown.frames(2);
        assert!(says(&shown, &tr!(words::FILE_DESTINATION, path = r"C:\logs").to_string()));
        assert!(!says(&shown, r"\\?\C:\logs"));
    }
}
