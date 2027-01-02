//! The section of the Translation page with the languages and the translator that the default
//! workflow and new ones use. A saved workflow keeps its own, which are changed in the graph.
use super::*;
use crate::panel::menu_field;
use crate::setting_rows::{ChoiceRow, choice_row, combo_field, found_choice_row, land, said_under};
use crate::settings_frame::{PageUi, sections};
use astarot_i18n::keys::cpui::settings::translation as own_text;
use astarot_i18n::keys::io_flow::LANGUAGE_PRESET;
use astarot_i18n::keys::main_page as text;
use astarot_i18n::keys::vr_panel::language::PRESET_NUMBER;
use astarot_i18n::tr;
use cpui::{IconName, Ui};
use segal_cpui::{SegalTheme, setting_row_with_focus};

const PRESET: &str = "translation.preset";
const YOURS: &str = "translation.your_language";
const TARGETS: &str = "translation.target_language";
const TRANSLATOR: &str = "translation.translator";

impl LanguageSettings {
    /// Draws the section and asks the core for what was changed: one change at a time, as the
    /// controls take none while an answer is on its way.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        // Before the choices are in, the rows keep their places.
        let view = self.view().unwrap_or_default();
        let locked = !ready || view.busy || !self.is_loaded();
        let mut changed = false;
        page.section(ui, sections::TRANSLATION_LANGUAGES, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&own_text::LANGUAGES_TITLE.to_string()}>
                    {
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description text-muted">{own_text::LANGUAGES_DESCRIPTION}</text>
                        });
                        let presets: Vec<(String, String)> = PRESETS.iter().enumerate()
                            .map(|(at, id)| ((*id).to_owned(), tr!(PRESET_NUMBER, n = at + 1).to_string())).collect();
                        let row = ChoiceRow { blocked: None, id: PRESET, label: LANGUAGE_PRESET, description: None, value: PRESETS[view.preset], options: &presets, disabled: locked, refusal: None };
                        if let (Some(chosen), Some(link)) = (choice_row(ui, theme, page, row), link)
                            && let Some(preset) = PRESETS.iter().position(|id| *id == chosen)
                        {
                            changed |= self.set_preset(link, preset);
                        }
                        let row = ChoiceRow {
                            blocked: None, id: YOURS, label: text::YOUR_LANGUAGE, description: Some(text::YOUR_LANGUAGE_HINT),
                            value: &view.yours, options: &view.languages, disabled: locked, refusal: None,
                        };
                        if let (Some(chosen), Some(link)) = (found_choice_row(ui, theme, page, row), link) {
                            changed |= self.set_yours(link, &chosen);
                        }
                        changed |= self.targets(ui, theme, page, link, &view, locked);
                        changed |= self.translator(ui, theme, page, link, &view, locked);
                    }
                </setting_group>
            });
        });
        if changed {
            ui.request_repaint();
        }
    }

    /// The languages to translate into, and what changes how many there are.
    fn targets(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>, view: &LanguageView, locked: bool) -> bool {
        let label = text::TARGET_LANGUAGE.to_string();
        let hint = text::TARGET_LANGUAGE_HINT.to_string();
        let mut used: Vec<&str> = view.targets.iter().enumerate().filter(|(at, (_, used))| *at == 0 || *used).map(|(_, (key, _))| key.as_str()).collect();
        if used.is_empty() {
            // The choices are not in yet: the row keeps its field.
            used.push("");
        }
        let mut changed = false;
        page.row(ui, TARGETS, 0.0, |ui, page| {
            setting_row_with_focus(ui, theme, &label, Some(&hint), |ui| {
                let mut focused = false;
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-xs">
                        {
                            for (at, key) in used.iter().enumerate() {
                                ui.key(("target-language", at), |ui| ui.row().w_fill().gap(theme.spacing.xsmall).items_center().children(|ui| {
                                    // i18n-exempt: the name of the setting and a number
                                    let said = if used.len() > 1 { format!("{label} {}", at + 1) } else { label.clone() };
                                    let (field, chosen) = combo_field(ui, &said, Some(&hint), key, &view.languages, locked);
                                    if at == 0 {
                                        land(ui, page, TARGETS, &field, locked);
                                    } else if !locked {
                                        page.tab_stop(&field);
                                    }
                                    focused |= field.focused();
                                    if let (Some(chosen), Some(link)) = (chosen, link) {
                                        changed |= self.set_target(link, at, &chosen);
                                    }
                                    // They are added and removed in order.
                                    if at > 0 && at + 1 == used.len() {
                                        let words = text::REMOVE_TARGET_LANGUAGE.to_string();
                                        let (style, side) = crate::icon_square(ui, true);
                                        let remove = ui.with_theme(style, |ui| {
                                            ui.button("").w(side).icon(IconName::Close).ghost().small().disabled(locked).aria_label(&words).response()
                                        });
                                        segal_cpui::tooltip(ui, theme, &remove, &words);
                                        if !locked {
                                            page.tab_stop(&remove);
                                        }
                                        if let (true, Some(link)) = (remove.clicked(), link) {
                                            changed |= self.set_target_count(link, false);
                                        }
                                    }
                                }));
                            }
                            ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                                let swap = ui.button(text::SWAP_BUTTON_LABEL.to_string()).small().ghost().disabled(locked).response();
                                let no_more = locked || !view.can_add_target();
                                let add = ui.button(text::ADD_TARGET_LANGUAGE.to_string()).small().ghost().disabled(no_more).response();
                                for (button, off) in [(&swap, locked), (&add, no_more)] {
                                    if !off {
                                        page.tab_stop(button);
                                    }
                                }
                                if let Some(link) = link {
                                    if swap.clicked() {
                                        changed |= self.swap(link);
                                    } else if add.clicked() {
                                        changed |= self.set_target_count(link, true);
                                    }
                                }
                            });
                        }
                    </col>
                });
                focused
            });
        });
        changed
    }

    /// The translator of the preset. A select cannot grey one of its options, so this is a menu:
    /// the ones that cannot be chosen now are in it and take no press.
    fn translator(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>, view: &LanguageView, locked: bool) -> bool {
        let label = text::TRANSLATOR.to_string();
        let mut chosen = None;
        page.row(ui, TRANSLATOR, 0.0, |ui, page| {
            setting_row_with_focus(ui, theme, &label, None, |ui| {
                let mut focused = false;
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-xs">
                        {
                            let in_use = view.engine_name();
                            let field = menu_field(ui, theme, &in_use, &[label.as_str(), in_use.as_str()].join(": "), !locked);
                            land(ui, page, TRANSLATOR, &field, locked);
                            focused = field.focused();
                            ui.dropdown_menu(&field).children(|ui| {
                                for choice in &view.engines {
                                    let current = choice.id == view.engine;
                                    let enabled = view.can_choose(choice);
                                    let item = ui.menu_item(&choice.name).checked(current).disabled(!enabled).response();
                                    if item.clicked() && enabled && !current {
                                        chosen = Some(choice.id.clone());
                                    }
                                }
                            });
                            if !view.engines.iter().any(|e| e.available) {
                                segal_cpui::view!(ui, theme, {
                                    <text class="w-full text-description text-muted">{own_text::TRANSLATOR_SETUP}</text>
                                });
                            } else if view.some_engines_unavailable() {
                                segal_cpui::view!(ui, theme, {
                                    <text class="w-full text-description text-muted">{own_text::TRANSLATOR_UNAVAILABLE}</text>
                                });
                            }
                            said_under(ui, theme, None, self.refusal());
                        }
                    </col>
                });
                focused
            });
        });
        match (chosen, link) {
            (Some(id), Some(link)) => self.set_engine(link, &id),
            _ => false,
        }
    }
}
