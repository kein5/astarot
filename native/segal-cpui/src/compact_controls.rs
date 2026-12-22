//! Controls for a single line of tools or status information.
use crate::SegalTheme;
use cpui::{IconName, Response, Side, Ui};

/// Collect adjacent commands before opening a single tooltip. A mouse resting
/// on a command takes precedence over the previous keyboard focus.
#[derive(Default)]
pub struct IconTools {
    focused: Option<(Response, String)>,
    hovered: Option<(Response, String)>,
}

impl IconTools {
    fn record(&mut self, anchor: Response, response: Response, label: &str, reason: Option<&str>) -> Response {
        let hovering = response.hovered() || anchor.hovered();
        if hovering || response.focused() {
            let hint = reason.map_or_else(|| label.to_owned(), |r| format!("{label}\n{r}"));
            if hovering {
                self.hovered = Some((if anchor.hovered() { anchor } else { response }, hint));
            } else {
                self.focused = Some((response, hint));
            }
        }
        response
    }

    /// Give a reason to disable a command while keeping it reachable by Tab.
    pub fn command(&mut self, ui: &mut Ui<'_>, icon: IconName, label: &str, unavailable: Option<&str>) -> Response {
        // Set the square size explicitly. CPUI's icon_only attaches an independent
        // tooltip to each button, which overlaps the focused neighbour's hint.
        let mut style = ui.theme();
        style.spacing = 0.;
        // Disabled widgets cannot receive hover events. Their parent can.
        let (response, anchor) = ui.row().children_with_response(|ui| {
            ui.with_theme(style, |ui| {
                let button = ui.button("").w(style.control_height_sm).icon(icon).small().ghost().aria_label(label);
                if let Some(reason) = unavailable {
                    button.disabled(true).focusable_when_disabled(true).aria_description(reason).response()
                } else {
                    button.response()
                }
            })
        });
        self.record(anchor, response, label, unavailable)
    }

    /// Show a short value, such as a percentage, on the command that resets it. `name` is the
    /// accessible name and holds the value too, so the name covers the words on screen.
    pub fn value_command(&mut self, ui: &mut Ui<'_>, value: &str, name: &str, hint: &str) -> Response {
        let mut style = ui.theme();
        style.spacing = 0.;
        let response = ui.with_theme(style, |ui| {
            ui.button(value).w(style.control_height_sm).small().ghost().aria_label(name).response()
        });
        self.record(response, response, hint, None)
    }

    /// Keep a persistent choice visible when keyboard focus moves away.
    pub fn toggle(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        icon: IconName,
        label: &str,
        on: &mut bool,
    ) -> Response {
        let mut colors = ui.theme();
        colors.secondary = theme.palette.selected;
        colors.muted = theme.palette.secondary_hover;
        colors.muted_foreground = theme.palette.text;
        colors.spacing = 0.;
        // Stretch to the same square as a command. Keep one shared tooltip:
        // icon_only would show a second hint while another command is hovered.
        let (response, anchor) = ui.column().w(colors.control_height_sm).children_with_response(|ui| {
            ui.with_theme(colors, |ui| {
                ui.toggle(on, "").self_stretch().icon(icon).small().aria_label(label).response()
            })
        });
        self.record(anchor, response, label, None)
    }

    /// Call once after rendering all commands in this group.
    pub fn finish(self, ui: &mut Ui<'_>) {
        self.finish_beside(ui, Side::Bottom);
    }

    /// Call instead of [`Self::finish`] to open the hint on `side`, away from the neighbours of
    /// a command in a column.
    pub fn finish_beside(self, ui: &mut Ui<'_>, side: Side) {
        if let Some((response, text)) = self.hovered.or(self.focused) {
            ui.tooltip_with(&response, text).side(side);
        }
    }
}

/// Show a percentage and a linear slider in the width allocated by the caller.
/// Keep the value outside the slider so changes in its digits never move adjacent tools.
/// The label should name the quantity and unit. Use the response to distinguish a live
/// change from the end of a drag. Intended for non-negative percentages up to 999.
pub fn percent_slider(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
) -> Response {
    let size = theme.typography.description.min(20.);
    ui.row().w_fill().items_center().gap(6.).children(|ui| {
        let response = ui.slider(value, range).step(1).aria_label(label).response();
        ui.text(format!("{value:>3}%")).mono().text_size(size).w(3. * size);
        response
    })
}

/// Use a fixed footprint whether or not new messages have arrived. Supply a localized
/// accessible name including unread state. The caller owns the panel and its history.
pub fn notification_button(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, unread: bool, open: bool) -> Response {
    let mut colors = ui.theme();
    if unread {
        colors.foreground = theme.palette.primary_hover;
    }
    ui.with_theme(colors, |ui| {
        let button = ui.button("").icon(IconName::Bell).icon_only().aria_label(label);
        let response = if open { button } else { button.ghost() }.tooltip(label).response();
        if unread {
            let r = response.rect();
            ui.overlay(cpui::Place::At(r.x + r.w - 10., r.y + 4.))
                .w(7.)
                .h(7.)
                .rounded(4.)
                .bg(theme.palette.primary_hover)
                .children(|_| {});
        }
        response
    })
}

/// Title, result count and dismiss command shared by floating lists.
/// The caller supplies localized text and owns focus restoration.
pub fn list_header(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str, count: &str, close: &str) -> Response {
    ui.row().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
        ui.text(title).w_fill().text_size(theme.typography.body);
        ui.text(count).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
        ui.button("").small().ghost().icon(IconName::Close).icon_only().aria_label(close).tooltip(close).response()
    })
}

/// A list can filter an existing collection or name a new item.
pub fn list_input(ui: &mut Ui<'_>, value: &mut String, label: &str, hint: &str) -> Response {
    ui.text_input(value).w_fill().placeholder(hint).aria_label(label).response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Key, Offscreen, accesskit::Role};
    struct Demo(SegalTheme, i32, bool, bool);
    struct Tools(SegalTheme, bool, usize);
    impl App for Tools {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().fill().p(12.).children(|ui| {
                ui.row().gap(8.).children(|ui| {
                    let mut tools = IconTools::default();
                    tools.toggle(ui, &self.0, IconName::Search, "Search", &mut self.1);
                    tools.command(ui, IconName::Plus, "Add", None);
                    tools.command(ui, IconName::Undo, "Undo", None);
                    if tools.command(ui, IconName::Redo, "Redo", Some("No changes to redo")).clicked() {
                        self.2 += 1;
                    }
                    tools.finish(ui);
                });
            });
        }
    }

    #[test]
    fn tab_reaches_the_reason_but_cannot_activate_a_disabled_command() {
        for (scale, width) in [(100, 300.), (200, 360.), (100, 186.)] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(scale).with_reduced_motion(true);
            let mut app = Tools(theme, true, 0);
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(width, 180., 1.).unwrap();
            let mut now = std::time::Instant::now();
            let mut frame = |ctx: &mut Context, k: Option<Key>| {
                if let Some(k) = k {
                    ctx.input.keys.push(k);
                }
                for _ in 0..4 {
                    now += std::time::Duration::from_millis(40);
                    ctx.input.time = Some(now);
                    ctx.frame(&mut target, &mut app);
                }
            };
            frame(&mut ctx, None);
            for label in ["Search", "Add", "Undo", "Redo"] {
                frame(&mut ctx, Some(Key::Tab));
                let tree = ctx.accessibility();
                let button = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
                assert_eq!(button.label(), Some(label));
                assert!(button.bounds().unwrap().x1 <= width as f64);
                if label == "Search" {
                    let add = tree.nodes.iter().find(|(_, n)| n.label() == Some("Add")).unwrap().1.bounds().unwrap();
                    let search = button.bounds().unwrap();
                    assert_eq!(search.x1 - search.x0, add.x1 - add.x0);
                    assert_eq!(button.toggled(), Some(cpui::accesskit::Toggled::True));
                }
                if matches!(label, "Search" | "Add") {
                    for (target, hint) in [("Undo", "Undo"), ("Redo", "Redo\nNo changes to redo")] {
                        let rect =
                            tree.nodes.iter().find(|(_, n)| n.label() == Some(target)).unwrap().1.bounds().unwrap();
                        ctx.input.pointer = Some((rect.x0 as f32 + 10., rect.y0 as f32 + 10.));
                        frame(&mut ctx, None);
                        let nodes = ctx.accessibility().nodes;
                        assert_eq!(nodes.iter().filter(|(_, n)| n.role() == Role::Tooltip).count(), 1, "{target}");
                        assert!(nodes.iter().any(|(_, n)| n.value() == Some(hint)), "{hint}");
                    }
                    ctx.input.pointer = None;
                    frame(&mut ctx, None);
                }
                if label == "Redo" {
                    assert!(button.is_disabled());
                    assert_eq!(button.description(), Some("No changes to redo"));
                    assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Tooltip));
                    assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some("Redo\nNo changes to redo")));
                }
            }
            frame(&mut ctx, Some(Key::Enter));
            frame(&mut ctx, Some(Key::Space));
            assert_eq!(app.2, 0);
        }
    }
    impl App for Demo {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().w_fill().items_center().children(|ui| {
                let slider = percent_slider(ui, &self.0, "Scale (%)", &mut self.1, 22..=180);
                ui.focus(&slider);
                notification_button(ui, &self.0, if self.2 { "Unread" } else { "Messages" }, self.2, self.3);
            });
        }
    }

    #[test]
    fn keyboard_changes_the_readout_without_moving_the_bell() {
        for scale in [100, 200] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(scale);
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(300., 100., 1.).unwrap();
            let mut app = Demo(theme, 100, false, false);
            let mut bounds = None;
            for (key, expected, unread, open) in [
                (None, 100, false, false),
                (Some(Key::Right), 101, true, false),
                (Some(Key::Home), 22, false, true),
                (Some(Key::End), 180, false, false),
            ] {
                app.2 = unread;
                app.3 = open;
                if let Some(k) = key {
                    ctx.input.keys.push(k);
                }
                for _ in 0..4 {
                    ctx.frame(&mut target, &mut app);
                }
                let nodes = ctx.accessibility().nodes;
                let slider = nodes.iter().find(|(_, n)| n.role() == Role::Slider).unwrap();
                assert_eq!(slider.1.label(), Some("Scale (%)"));
                assert_eq!(slider.1.numeric_value(), Some(expected as f64));
                let bell = nodes.iter().find(|(_, n)| n.role() == Role::Button).unwrap();
                assert_eq!(bell.1.label(), Some(if unread { "Unread" } else { "Messages" }));
                let rect = bell.1.bounds().unwrap();
                assert_eq!(*bounds.get_or_insert(rect), rect);
                assert!(rect.x1 <= 300.);
                assert_eq!(app.1, expected);
            }
        }
    }
}
