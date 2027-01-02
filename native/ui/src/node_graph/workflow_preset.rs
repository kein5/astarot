//! The language preset of the whole workflow: a field at the right end of the bar over the canvas.
//! The translations that hold none of their own take it, and so do the inputs that go through no
//! translation.

use astarot_core::config::TABS;
use astarot_core::controller::messages::plan::Project;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::tr;
use cpui::{Align, Font, Response, Ui};
use segal_cpui::{SegalTheme, island_height};

use crate::language_settings::engine_label;
use crate::panel::{menu_field, menu_field_width};

/// The field with the number of the preset alone, at 100%.
pub(super) const NUMBER_WIDTH: f32 = 56.0;
/// The least room that still shows a language beside the number, at 100%.
const WORDS_WIDTH: f32 = 150.0;

/// What the user chose in the menu.
pub(super) enum Choice {
    /// Another preset than the one in use.
    Preset(&'static str),
    /// The languages of the settings, in every preset.
    CurrentLanguages,
}

/// Whether a choice can be made now, and what to say before it is.
#[derive(Clone, Copy)]
pub(super) struct Editing {
    pub can_edit: bool,
    /// The default workflow takes no change. One makes a copy of it.
    pub makes_copy: bool,
}

/// What the field shows in the room it has, and how wide it is.
#[derive(Debug, PartialEq)]
struct Fit {
    named: bool,
    /// The languages beside the number.
    languages: bool,
    width: f32,
}

/// Drops the name first, then the languages. `name` is the width of the name with the gap after
/// it, and `whole` the width of the field that cuts nothing.
fn fit(room: f32, name: f32, whole: f32, scale: f32) -> Fit {
    if room < whole.min(WORDS_WIDTH * scale) {
        return Fit { named: false, languages: false, width: NUMBER_WIDTH * scale };
    }
    Fit { named: name + whole <= room, languages: true, width: whole.min(room) }
}

fn words(project: &Project, tab: &str) -> String {
    format!("{tab} {}", crate::language_names::preset(&project.languages_of(tab)))
}

/// Draws the field and gives what [`show_menu`] opens from. It takes the room that the commands
/// before it leave, and goes to a line of its own once that does not hold the number.
pub(super) fn show_field(ui: &mut Ui<'_>, theme: &SegalTheme, project: &Project, editing: Editing) -> Response {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(1.0);
    let name = ng::workflow_preset::NAME.to_string();
    let shown = words(project, &project.tab);
    let said = format!("{name}: {shown}");
    // As high as the islands of the bar, and on the same ground.
    let mut base = ui.theme();
    base.control_height = island_height(theme);
    base.surface = theme.palette.surface;
    base.border = theme.palette.border;
    base.radius = theme.radii.control;
    let mut small = *theme;
    small.typography.body = theme.typography.description;
    // The widest of the three, so that a choice does not move the field.
    let whole = TABS.iter().map(|tab| menu_field_width(ui, &small, &words(project, tab))).fold(0.0, f32::max);
    let mut field = None;
    let (_, ground) = ui.column().w_fill().min_w(NUMBER_WIDTH * scale).h(base.control_height).children_with_response(|ui| {
        let fit = fit(ui.available_width(), ui.font_system().measure(Font::ui(small.typography.body), &name) + theme.spacing.small, whole, scale);
        // What stands here takes no room in the bar, which would otherwise break before it.
        ui.row().absolute().right(0).top(0).h(base.control_height).items_center().gap(theme.spacing.small).children(|ui| {
            if fit.named {
                ui.text(&name).text_size(small.typography.body).text_color(theme.palette.secondary_text);
            }
            let text = if fit.languages { &shown } else { &project.tab };
            ui.column().w(fit.width).children(|ui| {
                field = Some(ui.with_theme(base, |ui| menu_field(ui, &small, text, &said, editing.can_edit)));
            });
        });
    });
    let field = field.expect("the field is drawn");
    // A field that takes no press does not see the pointer; the space under it does.
    let under = if editing.can_edit { field } else { ground };
    if under.hovered() || field.focused() {
        let note = if !editing.can_edit { Some(ng::EDIT_LOCKED) } else { editing.makes_copy.then_some(ng::workflow_preset::MAKES_COPY) };
        segal_cpui::tooltip(ui, theme, &under, [Some(said), note.map(|note| note.to_string())].into_iter().flatten().collect::<Vec<_>>().join("\n"));
    }
    field
}

/// The menu of the field, declared after what floats over the canvas so that it opens over it.
/// Gives whether it is open, and what was chosen. `settings` is the default workflow.
pub(super) fn show_menu(ui: &mut Ui<'_>, project: &Project, settings: &Project, editing: Editing, field: &Response) -> (bool, Option<Choice>) {
    let mut chosen = None;
    let open = ui.popover(field).align(Align::End).children(|ui| {
        ui.column().gap(0).children(|ui| {
            ui.menu_label(ng::workflow_preset::NAME);
            for tab in TABS {
                let engine = tr!(ng::settings::TRANSLATOR, name = engine_label(project.engine_of(tab)));
                if ui.menu_item(words(project, tab)).description(engine).checked(tab == project.tab).clicked() {
                    chosen = Some(Choice::Preset(tab));
                }
            }
            ui.menu_separator();
            // The default workflow has the languages of the settings, and no node of it a preset.
            if editing.makes_copy {
                ui.menu_label(ng::workflow_preset::MAKES_COPY);
            } else {
                if match_item(ui, project, settings) {
                    chosen = Some(Choice::CurrentLanguages);
                }
                ui.menu_label(ng::workflow_preset::SETTINGS_LEAVE);
            }
            if project.has_node_presets() {
                ui.menu_label(ng::workflow_preset::NODES_KEEP);
            }
        });
        if chosen.is_some() {
            ui.close_popover();
        }
    });
    (open.is_some(), chosen.filter(|choice| !matches!(choice, Choice::Preset(tab) if *tab == project.tab)))
}

/// Gives the workflow the languages that the settings have now. It is off where that changes
/// nothing, and where the settings have another translator: such a workflow cannot be applied, and
/// its translator may not take these languages.
fn match_item(ui: &mut Ui<'_>, project: &Project, settings: &Project) -> bool {
    let (ready, note) = if project.has_languages_of(settings) {
        (false, ng::workflow_preset::MATCHED)
    } else if !project.provider_matches(settings) {
        (false, ng::workflow_preset::OTHER_TRANSLATOR)
    } else {
        (true, ng::workflow_preset::MATCH_EFFECT)
    };
    ui.menu_item(ng::workflow_preset::MATCH).description(note).disabled(!ready).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_goes_first_then_the_languages_and_the_number_stays() {
        let shown = |room| fit(room, 170.0, 165.0, 1.0);
        assert_eq!(shown(335.0), Fit { named: true, languages: true, width: 165.0 });
        assert_eq!(shown(334.0), Fit { named: false, languages: true, width: 165.0 });
        // The end of the languages is cut before all of them go.
        assert_eq!(shown(150.0), Fit { named: false, languages: true, width: 150.0 });
        assert_eq!(shown(149.0), Fit { named: false, languages: false, width: 56.0 });
        // Short languages need less, and a larger UI more.
        assert_eq!(fit(120.0, 170.0, 120.0, 1.0), Fit { named: false, languages: true, width: 120.0 });
        assert_eq!(fit(299.0, 340.0, 330.0, 2.0), Fit { named: false, languages: false, width: 112.0 });
        assert_eq!(fit(300.0, 340.0, 330.0, 2.0), Fit { named: false, languages: true, width: 300.0 });
    }
}
