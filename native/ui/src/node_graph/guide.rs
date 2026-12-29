//! What the graph says at the foot of the canvas while a step is under way, such as placing a node:
//! what is being done, and the keys that go on with it or end it.

use astarot_i18n::Key;
use astarot_i18n::keys::node_graph::stage2 as words;
use cpui::accesskit::Role;
use cpui::{Font, FontWeight, Ui};
use segal_cpui::SegalTheme;

/// The key that ends the step, as it stands on the keyboard.
const ESCAPE: &str = "Esc"; // i18n-exempt: the name of a key

/// The step under way.
pub(super) struct Guide {
    /// What is being done.
    pub(super) words: String,
    /// What to do next, or how far it has come.
    pub(super) more: Option<String>,
    /// The keys that go on with it, beside Escape, which ends it.
    pub(super) keys: Vec<(&'static [&'static str], Key)>,
}

impl Guide {
    fn size(theme: &SegalTheme) -> f32 {
        theme.typography.description.max(12.)
    }

    /// The width that holds all of it in one line.
    pub(super) fn width(&self, ui: &Ui<'_>, theme: &SegalTheme) -> f32 {
        let (gap, near) = (theme.spacing.medium, theme.spacing.xsmall);
        let small = ui.theme().font_size_sm;
        let text = |words: &str, size: f32| ui.font_system().measure(Font::ui(size).weight(FontWeight::MEDIUM), words).ceil();
        // As CPUI draws a key: at least as wide as it is high.
        let mut width = text(&self.words, Self::size(theme)) + gap + near;
        width += self.more.as_ref().map_or(0., |more| gap + text(more, Self::size(theme)));
        for (caps, does) in &self.keys {
            width += gap + text(&does.to_string(), Self::size(theme));
            width += caps.iter().map(|cap| (text(cap, small) + 10.).max(small + 8.) + near).sum::<f32>();
        }
        width + gap + text(ESCAPE, small) + 10. + text(&words::STEP_CANCEL.to_string(), small) + 24.
    }

    /// Draws it in one line, or in two where `room` is less than that takes. Answers whether the
    /// step is to end.
    pub(super) fn show(&self, ui: &mut Ui<'_>, theme: &SegalTheme, room: f32) -> bool {
        let p = theme.palette;
        let one_line = self.width(ui, theme) <= room;
        let shape = if one_line { ui.row().items_center().gap(theme.spacing.medium) } else { ui.column().gap(2.) };
        shape.max_w(room).pl(theme.spacing.medium).pr(theme.spacing.xsmall).py(theme.spacing.xsmall)
            .bg(p.surface_elevated).rounded(theme.radii.control)
            .children(|ui| {
                self.say(ui, theme);
                self.show_keys(ui, theme)
            })
    }

    fn say(&self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        let size = Self::size(theme);
        segal_cpui::view!(ui, theme, {
            <row class="gap-md items-center">
                {
                    let said = ui.text(&self.words).text_size(size).font_weight(FontWeight::MEDIUM).truncate()
                        .aria_role(Role::Status).aria_label(&self.words);
                    if let Some(more) = &self.more {
                        said.aria_description(more);
                        ui.text(more).text_size(size).text_color(theme.palette.secondary_text).truncate();
                    }
                }
            </row>
        });
    }

    /// Each key stays beside what it does, however narrow the canvas is.
    fn show_keys(&self, ui: &mut Ui<'_>, theme: &SegalTheme) -> bool {
        let mut ended = false;
        ui.flow().gap(theme.spacing.medium).gap_y(2.).items_center().children(|ui| {
            for (caps, does) in &self.keys {
                segal_cpui::view!(ui, theme, {
                    <row class="gap-xs items-center">
                        {
                            for cap in *caps {
                                ui.kbd(cap);
                            }
                            ui.text(does).text_size(Self::size(theme)).text_color(theme.palette.secondary_text).truncate();
                        }
                    </row>
                });
            }
            segal_cpui::view!(ui, theme, {
                <row class="items-center">
                    {
                        ui.kbd(ESCAPE);
                        ended = ui.button(words::STEP_CANCEL.to_string()).small().ghost().clicked();
                    }
                </row>
            });
        });
        ended
    }
}
