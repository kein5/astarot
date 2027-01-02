//! The dialogs that bring a workflow in from a file and write one to a file, in a form that holds
//! nothing of this PC.
use super::*;
use crate::io_flow::FileAction;
use crate::path_picker::PathPicker;
use astarot_core::config::{LanguageChoice, TABS};
use astarot_i18n::keys::main_page::LANGUAGE_PAIR;
use astarot_i18n::keys::vr_panel::language::PRESET_NUMBER;
use segal_cpui::dialog;
use astarot_platform::{MAIN_WINDOW_SCOPE, PickKind};
use ng::share as words;

/// The paths of the dialogs. They stay when a dialog closes, so that one that failed is not typed
/// again.
#[derive(Debug)]
pub(super) struct Share {
    import: PathPicker,
    export: PathPicker,
}

impl Default for Share {
    fn default() -> Self {
        let field = |name| PathPicker::new(MAIN_WINDOW_SCOPE, name);
        Self { import: field("import-workflow"), export: field("export-workflow") }
    }
}

impl Share {
    /// [`PathPicker::collect`] for both dialogs.
    pub fn collect(&mut self, ui: &mut Ui<'_>) {
        self.import.collect(ui);
        self.export.collect(ui);
    }

    /// Asks for the file to bring in. Answers whether the dialog is done.
    pub fn import(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, key: &'static str, actions: &mut Vec<NodeGraphAction>) -> bool {
        let free = !cx.projects.busy;
        let answer = dialog(ui, cx.theme, key, &words::IMPORT_TITLE.to_string(), |ui| {
            let field = self.import.show(ui, cx.theme, None, flow_text::SHARE_PATH, flow_text::PICK_IMPORT, PickKind::File, free);
            ui.focus_on_open(&field);
            let ready = free && self.import.ready(ui);
            crate::confirm::answers(ui, cx.theme, |ui| {
                let back = ui.button(ng::sidebar::CANCEL.to_string()).outline().clicked();
                let import = ui.button(words::IMPORT.to_string()).outline().disabled(!ready).clicked();
                if import {
                    actions.push(NodeGraphAction::Files(FileAction::Import(self.import.path.clone())));
                }
                back || import
            })
        });
        answer == Some(true) || !ui.is_dialog_open(key)
    }

    /// Shows what of `project` goes into the file, and asks where to. The folder is looked up and
    /// shown before anything is written. Answers whether the dialog is done.
    pub fn export(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, key: &'static str, project: &Project, edited: bool, actions: &mut Vec<NodeGraphAction>) -> bool {
        let (theme, projects) = (cx.theme, cx.projects);
        let quiet = theme.palette.secondary_text;
        let free = !projects.busy;
        let refused = projects.share_failed;
        let shown = projects.preview.as_ref().is_some_and(|(shown, _)| shown == project);
        if free && !shown && !refused {
            actions.push(NodeGraphAction::Files(FileAction::Preview(Box::new(project.clone()))));
        }
        let name = if project.name.trim().is_empty() { ng::sidebar::DEFAULT_NAME.to_string() } else { project.name.clone() };
        let answer = dialog(ui, theme, key, &tr!(words::EXPORT_TITLE, name = name).to_string(), |ui| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let p = theme.palette;
                let wide = ui.available_width() >= 390. * theme.ui_scaling_percent as f32 / 100.;
                let cards = if wide { ui.row().items_stretch() } else { ui.column() };
                cards.w_fill().gap(theme.spacing.small).children(|ui| {
                    for (title, icon, color, lines) in [
                        (words::EXPORT_IN, cpui::IconName::Success, p.success, [words::EXPORT_NODES, words::EXPORT_SETTINGS, words::EXPORT_LANGUAGES]),
                        (words::EXPORT_OUT, cpui::IconName::ShieldCheck, p.primary, [words::EXPORT_DEVICES, words::EXPORT_RECORDINGS, words::EXPORT_PLUGINS]),
                    ] {
                        ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).rounded(theme.radii.control)
                            .bg(p.surface).border(1., color.alpha(0.3)).children(|ui| {
                                ui.row().w_fill().items_center().gap(theme.spacing.xsmall).children(|ui| {
                                    ui.icon(icon).size(theme.typography.body).text_color(color);
                                    ui.text(title.to_string()).w_fill().text_color(color).font_weight(FontWeight::SEMIBOLD);
                                });
                                for line in lines {
                                    ui.text(line.to_string()).w_fill().text_size(theme.typography.description);
                                }
                            });
                    }
                });
                if edited {
                    ui.text(words::EXPORT_SAVED.to_string()).w_fill().text_color(quiet);
                }
            });
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                // What the user wrote into the workflow, before it goes to another person.
                let names: Vec<_> = project.graph.nodes.iter().filter_map(|node| node.custom_name()).collect();
                if !names.is_empty() {
                    fact(ui, theme, &words::NODE_NAMES.to_string(), "", &[names.join(&flow_text::LIST_SEPARATOR.to_string())]);
                }
                // Compare all slots, including disabled languages that do not appear in the summary.
                let common = TABS.iter().all(|tab| project.shared_preset(tab) == project.shared_preset(TABS[0]));
                for tab in TABS {
                    let (own, targets, engine) = project.shared_preset(tab);
                    let from = languages(own.iter().map(|(_, language)| language));
                    let to = languages(targets.iter().map(|(_, language)| language));
                    let engine = crate::language_settings::engine_label(engine);
                    let label = if common { words::COMMON_PRESETS.to_string() } else { tr!(PRESET_NUMBER, n = tab).to_string() };
                    ui.column().w_fill().p(theme.spacing.small).rounded(theme.radii.control).bg(theme.palette.surface).children(|ui| {
                        fact(ui, theme, &label, &engine, &[tr!(LANGUAGE_PAIR, from = from, to = to).to_string()]);
                    });
                    if common { break; }
                }
            });
            ui.text(words::EXPORT_DESTINATION.to_string()).text_size(theme.typography.description);
            let field = self.export.show(ui, theme, None, flow_text::SHARE_PATH, flow_text::PICK_EXPORT, PickKind::Save, free);
            ui.focus_on_open(&field);
            if refused {
                status_readout(ui, theme, ReadoutTone::Failed, &flow_text::SHARE_FAILED.to_string());
            }
            let export = FileAction::Export(self.export.path.clone());
            let checked = projects.prepared.as_ref().filter(|(pending, ..)| *pending == export);
            if let Some((_, path, _)) = checked {
                let shown_path = crate::path_picker::display_path(path);
                ui.text(tr!(flow_text::FILE_DESTINATION, path = shown_path.as_ref())).w_fill();
            }
            let ready = free && shown && self.export.ready(ui);
            crate::confirm::answers(ui, theme, |ui| {
                let back = ui.button(ng::sidebar::CANCEL.to_string()).outline().clicked();
                let (label, action) = match checked {
                    Some((.., id)) => (words::EXPORT, FileAction::Confirm(*id)),
                    None => (flow_text::FILE_CHECK, export),
                };
                let next = ui.button(label.to_string()).outline().disabled(!ready).clicked();
                if next {
                    actions.push(NodeGraphAction::Files(action));
                } else if back && checked.is_some() {
                    actions.push(NodeGraphAction::Files(FileAction::CancelDestination));
                }
                back || next && checked.is_some()
            })
        });
        answer == Some(true) || !ui.is_dialog_open(key)
    }
}

/// The languages of one side of a preset that are on.
fn languages<'a>(list: impl Iterator<Item = &'a LanguageChoice>) -> String {
    list.filter(|language| language.enable)
        .map(|language| crate::language_names::with_country(&language.language, &language.country))
        .collect::<Vec<_>>()
        .join(&flow_text::LIST_SEPARATOR.to_string())
}

/// A name with what stands beside it and under it.
fn fact(ui: &mut Ui<'_>, theme: &SegalTheme, name: &str, beside: &str, lines: &[String]) {
    segal_cpui::view!(ui, theme, {
        <col class="w-full">
            {
                ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                    segal_cpui::view!(ui, theme, {
                        <text class="font-semibold">{name}</text>
                        <text class="text-secondary">{beside}</text>
                    });
                });
                for line in lines {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full text-secondary">{line}</text>
                    });
                }
            }
        </col>
    });
}

#[cfg(test)]
mod tests {
    use super::super::rail::tests::Shown;
    use super::*;
    use cpui::accesskit::Role;

    fn chosen(shown: &mut Shown, entry: astarot_i18n::Key) {
        let label = entry.to_string();
        let nodes = shown.1.accessibility().nodes;
        let r = nodes.iter().find(|(_, n)| n.role() == Role::MenuItem && n.label() == Some(&label)).and_then(|(_, n)| n.bounds()).expect("the entry");
        shown.click_at((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.);
        shown.frames(3);
    }

    fn menu_at(shown: &mut Shown, x: f32, y: f32) {
        shown.1.input.pointer = Some((x, y));
        shown.1.input.secondary = true;
        shown.frames(1);
        shown.1.input.secondary = false;
        shown.frames(2);
    }

    fn says(shown: &Shown, words: &str) -> bool {
        shown.1.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value()].into_iter().flatten().any(|text| text.contains(words)))
    }

    fn type_path(shown: &mut Shown, path: &str) {
        shown.1.input.text = path.into();
        shown.frames(1);
        shown.1.input.text.clear();
        shown.frames(2);
    }

    fn files(shown: &mut Shown) -> Vec<FileAction> {
        std::mem::take(&mut shown.0.done).into_iter().filter_map(|action| match action {
            NodeGraphAction::Files(action) => Some(action),
            _ => None,
        }).collect()
    }

    #[test]
    fn a_file_is_brought_in_from_the_menu_of_the_list_by_its_path() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1280., 720.), 100);
        shown.open();
        let heading = shown.place(ng::sidebar::FOLD_LIST);
        menu_at(&mut shown, heading.x + 4., heading.y + heading.h / 2.);
        chosen(&mut shown, words::IMPORT_ITEM);
        let ready = |shown: &Shown| !shown.button(words::IMPORT).expect("the answer").is_disabled();
        assert!(!ready(&shown), "no path yet");
        // The keyboard starts in the field. What is still being composed is no path.
        type_path(&mut shown, "/tmp/会話");
        shown.1.input.preedit = "かいわ".into();
        shown.frames(1);
        assert!(!ready(&shown));
        shown.1.input.preedit.clear();
        shown.frames(2);
        shown.click(words::IMPORT);
        assert_eq!(files(&mut shown), [FileAction::Import("/tmp/会話".into())]);
        shown.frames(2);
        assert!(shown.button(words::IMPORT).is_none(), "the bar says how it went");
    }

    #[test]
    fn a_workflow_is_written_after_what_it_holds_and_its_folder_were_shown() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1280., 720.), 100);
        shown.open();
        let first = shown.0.projects.saved[0].clone();
        let nodes = shown.1.accessibility().nodes;
        let row = nodes.iter().find(|(_, n)| n.label().is_some_and(|label| label.starts_with("2 / "))).and_then(|(_, n)| n.bounds()).expect("its row");
        menu_at(&mut shown, row.x0 as f32 + 60., (row.y0 + row.y1) as f32 / 2.);
        chosen(&mut shown, words::EXPORT_ITEM);
        let asked = files(&mut shown);
        assert!(!asked.is_empty() && asked.iter().all(|action| *action == FileAction::Preview(Box::new(first.clone()))), "{asked:?}");
        let json = r#"{"format":"astarot-workflow-1"}"#;
        shown.0.projects.preview = Some((first.clone(), json.into()));
        shown.frames(2);
        assert!(says(&shown, &words::EXPORT_IN.to_string()) && says(&shown, &words::EXPORT_OUT.to_string()));
        assert!(says(&shown, &words::EXPORT_PLUGINS.to_string()) && !says(&shown, json));
        let common = TABS.iter().all(|tab| first.shared_preset(tab) == first.shared_preset(TABS[0]));
        assert_eq!(says(&shown, &words::COMMON_PRESETS.to_string()), common);
        assert!(!says(&shown, &words::EXPORT_SAVED.to_string()));
        assert!(!says(&shown, &words::NODE_NAMES.to_string()), "no node has a name of its own");
        type_path(&mut shown, "/tmp/out.json");
        assert_eq!(files(&mut shown), []);
        shown.click(flow_text::FILE_CHECK);
        let export = FileAction::Export("/tmp/out.json".into());
        assert_eq!(files(&mut shown), std::slice::from_ref(&export));
        // The folder as it was found is the one that is agreed to.
        shown.0.projects.prepared = Some((export, "/private/tmp".into(), 5));
        shown.frames(2);
        assert!(says(&shown, "/private/tmp"));
        shown.click(words::EXPORT);
        assert_eq!(files(&mut shown), [FileAction::Confirm(5)]);
        shown.frames(2);
        assert!(!says(&shown, &words::EXPORT_IN.to_string()));

        // A failure is said where the path can be changed, which is still there.
        shown.0.projects.preview = Some((first.clone(), json.into()));
        shown.0.projects.prepared = None;
        menu_at(&mut shown, row.x0 as f32 + 60., (row.y0 + row.y1) as f32 / 2.);
        chosen(&mut shown, words::EXPORT_ITEM);
        // Also while the bar has a stop to tell of.
        shown.0.projects.notice = Some(flow_text::STOP_FAILED);
        shown.0.projects.share_failed = true;
        shown.frames(2);
        assert!(says(&shown, &flow_text::SHARE_FAILED.to_string()) && says(&shown, "/tmp/out.json"));
        assert!(!shown.button(flow_text::FILE_CHECK).expect("the answer").is_disabled());
    }

    #[test]
    fn the_names_given_to_nodes_are_shown_before_they_go_into_a_file() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1280., 720.), 100);
        shown.open();
        for (id, name) in [("in.mic", "配信用のマイク"), ("asr.mic", "聞き取り")] {
            shown.0.projects.saved[0].graph.rename_node(id, name).unwrap();
        }
        shown.frames(2);
        let nodes = shown.1.accessibility().nodes;
        let row = nodes.iter().find(|(_, n)| n.label().is_some_and(|label| label.starts_with("2 / "))).and_then(|(_, n)| n.bounds()).expect("its row");
        menu_at(&mut shown, row.x0 as f32 + 60., (row.y0 + row.y1) as f32 / 2.);
        chosen(&mut shown, words::EXPORT_ITEM);
        shown.frames(2);
        assert!(says(&shown, &words::NODE_NAMES.to_string()) && says(&shown, "配信用のマイク、聞き取り"));
    }
}
