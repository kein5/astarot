//! Controls for a single line of tools or status information.
use crate::SegalTheme;
use cpui::{Color, Font, IconName, Painter, Rect, Response, Side, Theme, Ui};
use std::time::{Duration, Instant};

/// The widest value a square command shows. Every value takes its size, so a change of digits
/// does not change the size of the text.
const WIDEST_VALUE: &str = "000%";

/// The largest size from `size` down, in whole steps, at which the text is at most `room` wide.
fn size_within(mut size: f32, room: f32, width: impl Fn(f32) -> f32) -> f32 {
    while size > 1. && width(size) > room {
        size -= 1.;
    }
    size
}

/// How often a held command acts again.
const REPEAT_EVERY: Duration = Duration::from_millis(100);

/// A press on a repeating command.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hold {
    None,
    /// Acts again at this time.
    Until(Instant),
    /// The pointer left the command. It takes a new press to go on.
    Left,
}

impl Hold {
    /// Whether the command acts this frame, and what is left of the press.
    fn step(self, pressed: bool, over: bool, clicked: bool, now: Instant) -> (bool, Self) {
        match self {
            // The click that ends a press the command acted on is that press.
            _ if !pressed => (clicked && self == Self::None, Self::None),
            Self::None => (true, Self::Until(now + REPEAT_EVERY)),
            Self::Left => (false, Self::Left),
            Self::Until(_) if !over => (false, Self::Left),
            Self::Until(at) if now < at => (false, self),
            // On the beat, or from now on after a slow frame: no burst to catch up.
            Self::Until(at) if now < at + REPEAT_EVERY => (true, Self::Until(at + REPEAT_EVERY)),
            Self::Until(_) => (true, Self::Until(now + REPEAT_EVERY)),
        }
    }
}

/// Collect adjacent commands before opening a single tooltip. A mouse resting
/// on a command takes precedence over the previous keyboard focus.
#[derive(Default)]
pub struct IconTools {
    focused: Option<(Response, String)>,
    hovered: Option<(Response, String)>,
    locked: bool,
}

impl IconTools {
    /// Draw every command in this group disabled while a dialog covers the screen.
    pub fn lock(&mut self, locked: bool) {
        self.locked = locked;
    }

    fn record(&mut self, anchor: Response, response: Response, label: &str, reason: Option<&str>) -> Response {
        if self.locked {
            return response;
        }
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
        self.told_command(ui, icon, label, unavailable.unwrap_or_default(), unavailable.is_none())
    }

    /// The same for a command whose `words` say more under its name: what a press does, or why it
    /// does nothing while it is not `available`.
    pub fn told_command(&mut self, ui: &mut Ui<'_>, icon: IconName, label: &str, words: &str, available: bool) -> Response {
        // Set the square size explicitly. CPUI's icon_only attaches an independent
        // tooltip to each button, which overlaps the focused neighbour's hint.
        let mut style = ui.theme();
        style.spacing = 0.;
        let words = (!words.is_empty()).then_some(words);
        // Disabled widgets cannot receive hover events. Their parent can.
        let (response, anchor) = ui.row().children_with_response(|ui| {
            ui.with_theme(style, |ui| {
                let button = ui.button("").w(style.control_height_sm).icon(icon).small().ghost().aria_label(label);
                let button = if let Some(words) = words { button.aria_description(words) } else { button };
                // The keyboard keeps its place when a press leaves the command with nothing to do.
                let disabled = !available || self.locked;
                button.disabled(disabled).focusable_when_disabled(!available && !self.locked).response()
            })
        });
        self.record(anchor, response, label, words)
    }

    /// A command for small steps, such as a zoom. It acts as the press starts and again every
    /// 100 ms until the press ends or leaves it. The keyboard and a touch act once.
    /// Returns whether to take a step this frame.
    pub fn repeat_command(
        &mut self,
        ui: &mut Ui<'_>,
        icon: IconName,
        label: &str,
        unavailable: Option<&str>,
    ) -> bool {
        let response = self.command(ui, icon, label, unavailable);
        if self.locked {
            return false;
        }
        if ui.input().touch {
            // A finger acts as it lifts.
            return response.clicked();
        }
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let (acts, hold) = ui.local_mut(("repeat", label), || Hold::None, |hold| {
            let (acts, next) = hold.step(response.pressed(), response.hovered(), response.clicked(), now);
            *hold = next;
            (acts, next)
        });
        if let Hold::Until(at) = hold {
            ui.request_repaint_after(at.saturating_duration_since(now));
        }
        acts
    }

    /// Show a short value, such as a percentage, on the command that resets it. Three digits and
    /// a percent sign fit in the command in any font. `name` is the accessible name and holds the
    /// value too, so the name covers the words on screen.
    pub fn value_command(&mut self, ui: &mut Ui<'_>, value: &str, name: &str, hint: &str) -> Response {
        let mut style = ui.theme();
        style.spacing = 0.;
        let side = style.control_height_sm;
        style.font_size_sm = size_within(style.font_size_sm, side - 4., |size| {
            ui.font_system().measure(Font::ui(size), WIDEST_VALUE)
        });
        let response = ui.with_theme(style, |ui| {
            ui.button(value).w(side).small().ghost().disabled(self.locked).aria_label(name).response()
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
        let colors = toggle_colors(ui, theme);
        // Stretch to the same square as a command. Keep one shared tooltip:
        // icon_only would show a second hint while another command is hovered.
        let (response, anchor) = ui.column().w(colors.control_height_sm).children_with_response(|ui| {
            ui.with_theme(colors, |ui| {
                ui.toggle(on, "").self_stretch().icon(icon).small().disabled(self.locked).aria_label(label).response()
            })
        });
        self.record(anchor, response, label, None)
    }

    /// [`Self::toggle`] with an icon that is not in CPUI's set. `icon` paints it in the square and
    /// the color it is given, which are those of the icon of any other toggle.
    pub fn drawn_toggle(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        icon: impl FnOnce(&mut Painter<'_>, Rect, Color),
        label: &str,
        on: &mut bool,
    ) -> Response {
        let colors = toggle_colors(ui, theme);
        let (side, size) = (colors.control_height_sm, colors.font_size_sm + 2.);
        let at = (side - size) / 2.;
        let ink = if self.locked { theme.palette.text.alpha(colors.disabled_opacity) } else { theme.palette.text };
        let (response, anchor) = ui.stack().w(side).h(side).children_with_response(|ui| {
            let response = ui.with_theme(colors, |ui| {
                ui.column().w_fill().children(|ui| ui.toggle(on, "").self_stretch().small().disabled(self.locked).aria_label(label).response())
            });
            ui.canvas(side, side).pointer_events_none().paint(|p| icon(p, Rect::new(at, at, size, size), ink));
            response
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

/// The colors of a toggle among commands: its icon has one color, and its ground says what it is.
fn toggle_colors(ui: &Ui<'_>, theme: &SegalTheme) -> Theme {
    Theme {
        secondary: theme.palette.selected,
        muted: theme.palette.secondary_hover,
        muted_foreground: theme.palette.text,
        spacing: 0.,
        ..ui.theme()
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
pub fn notification_button(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, unread: bool, open: bool, disabled: bool) -> Response {
    let mut colors = ui.theme();
    if unread {
        colors.foreground = theme.palette.primary_hover;
    }
    let dot_color = if disabled {
        theme.palette.primary_hover.alpha(colors.disabled_opacity)
    } else {
        theme.palette.primary_hover
    };
    ui.with_theme(colors, |ui| {
        let button = ui.button("").icon(IconName::Bell).icon_only().disabled(disabled).aria_label(label);
        let response = if open { button } else { button.ghost() }.tooltip(label).response();
        if unread {
            let r = response.rect();
            ui.overlay(cpui::Place::At(r.x + r.w - 10., r.y + 4.))
                .w(7.)
                .h(7.)
                .rounded(4.)
                .bg(dot_color)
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

    /// Counts the steps of a repeating command that ends at `limit`.
    struct Steps {
        taken: u32,
        limit: u32,
    }
    impl App for Steps {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().p(20.).children(|ui| {
                let mut tools = IconTools::default();
                let end = (self.taken >= self.limit).then_some("At the most");
                self.taken += u32::from(tools.repeat_command(ui, IconName::Plus, "More", end));
                tools.finish(ui);
            });
        }
    }

    #[test]
    fn a_value_shrinks_only_as_far_as_its_font_needs() {
        // The width of the text at a size of 1, and the size that fits in 52.
        for (width, size) in [(2., 20.), (2.6, 20.), (2.61, 19.), (2.86, 18.), (60., 1.)] {
            assert_eq!(size_within(20., 52., |size| size * width), size, "{width}");
        }
    }

    #[test]
    fn a_held_command_repeats_until_the_press_ends_or_leaves_it() {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(200., 120., 1.).unwrap();
        let mut app = Steps { taken: 0, limit: 100 };
        let start = Instant::now();
        // The milliseconds, where the pointer is, whether its button is down, and the steps so far.
        let mut frame = |ctx: &mut Context, app: &mut Steps, ms: u64, over: bool, down: bool, steps: u32| {
            ctx.input.time = Some(start + Duration::from_millis(ms));
            ctx.input.pointer = Some(if over { (32., 32.) } else { (150., 90.) });
            ctx.input.pressed = down && !ctx.input.down;
            ctx.input.released = !down && ctx.input.down;
            ctx.input.down = down;
            let wake = ctx.frame(&mut target, app).wake;
            assert_eq!(app.taken, steps, "at {ms} ms");
            wake.map(|at| at.saturating_duration_since(start).as_millis())
        };
        frame(&mut ctx, &mut app, 0, true, false, 0);
        // The press itself steps. The click that ends it does not step again.
        assert_eq!(frame(&mut ctx, &mut app, 1000, true, true, 1), Some(1100));
        frame(&mut ctx, &mut app, 1099, true, true, 1);
        frame(&mut ctx, &mut app, 1100, true, true, 2);
        frame(&mut ctx, &mut app, 1230, true, true, 3);
        // The beat stays even. After a stall it starts again, without a burst.
        assert_eq!(frame(&mut ctx, &mut app, 1300, true, true, 4), Some(1400));
        assert_eq!(frame(&mut ctx, &mut app, 1900, true, true, 5), Some(2000));
        frame(&mut ctx, &mut app, 1990, true, false, 5);
        frame(&mut ctx, &mut app, 3000, true, false, 5);
        // Two quick presses are two steps.
        for (ms, steps) in [(3010, 6), (3030, 7)] {
            frame(&mut ctx, &mut app, ms, true, true, steps);
            frame(&mut ctx, &mut app, ms + 10, true, false, steps);
        }
        // A press that leaves the command is over, also when it comes back.
        frame(&mut ctx, &mut app, 4000, true, true, 8);
        frame(&mut ctx, &mut app, 4050, false, true, 8);
        assert_eq!(frame(&mut ctx, &mut app, 4500, false, true, 8), None);
        frame(&mut ctx, &mut app, 4600, true, true, 8);
        frame(&mut ctx, &mut app, 4900, true, true, 8);
        frame(&mut ctx, &mut app, 4910, true, false, 8);
        // It stops at the end of its range, where it gives the reason.
        app.limit = 10;
        for (ms, steps) in [(6000, 9), (6100, 10), (6200, 10), (6300, 10)] {
            frame(&mut ctx, &mut app, ms, true, true, steps);
        }
        frame(&mut ctx, &mut app, 6400, true, false, 10);

        // The keyboard and a finger step once a press. A finger steps as it lifts.
        app.limit = 100;
        for _ in 0..2 {
            ctx.input.keys.push(Key::Tab);
            frame(&mut ctx, &mut app, 7000, false, false, 10);
        }
        ctx.input.keys.push(Key::Enter);
        frame(&mut ctx, &mut app, 7100, false, false, 11);
        frame(&mut ctx, &mut app, 7500, false, false, 11);
        ctx.input.touch = true;
        frame(&mut ctx, &mut app, 8000, true, true, 11);
        frame(&mut ctx, &mut app, 8300, true, true, 11);
        frame(&mut ctx, &mut app, 8310, true, false, 12);
        frame(&mut ctx, &mut app, 8700, true, false, 12);
    }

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
            let theme = SegalTheme::lilac().with_ui_scaling(scale).with_reduced_motion(true);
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
                notification_button(ui, &self.0, if self.2 { "Unread" } else { "Messages" }, self.2, self.3, false);
            });
        }
    }

    #[test]
    fn keyboard_changes_the_readout_without_moving_the_bell() {
        for scale in [100, 200] {
            let theme = SegalTheme::lilac().with_ui_scaling(scale);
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

    #[test]
    fn locked_tools_and_disabled_bell_report_disabled_and_ignore_presses() {
        struct LockedDemo {
            theme: SegalTheme,
            locked: bool,
            on: bool,
            clicks: u32,
        }
        impl App for LockedDemo {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.row().p(12.).gap(4.).children(|ui| {
                    let mut tools = IconTools::default();
                    tools.lock(self.locked);
                    if tools.command(ui, IconName::Plus, "Zoom in", None).clicked() {
                        self.clicks += 1;
                    }
                    if tools.value_command(ui, "100%", "100% · Reset", "Reset").clicked() {
                        self.clicks += 1;
                    }
                    if tools.toggle(ui, &self.theme, IconName::Search, "Search", &mut self.on).changed() {
                        self.clicks += 1;
                    }
                    tools.finish(ui);
                    if notification_button(ui, &self.theme, "Notifications", true, false, self.locked).clicked() {
                        self.clicks += 1;
                    }
                });
            }
        }
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(320., 80., 1.).unwrap();
        let mut app = LockedDemo { theme, locked: true, on: false, clicks: 0 };
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let buttons: Vec<_> = ctx.accessibility().nodes.iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .map(|(_, n)| (n.label().unwrap_or_default().to_owned(), n.is_disabled(), n.bounds().unwrap()))
            .collect();
        assert_eq!(buttons.len(), 4, "{buttons:?}");
        assert!(buttons.iter().all(|(_, disabled, _)| *disabled), "{buttons:?}");
        for (_, _, r) in &buttons {
            let at = (((r.x0 + r.x1) * 0.5) as f32, ((r.y0 + r.y1) * 0.5) as f32);
            ctx.input.pointer = Some(at);
            let _ = ctx.frame(&mut target, &mut app);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            let _ = ctx.frame(&mut target, &mut app);
            (ctx.input.pressed, ctx.input.released, ctx.input.down) = (false, true, false);
            let _ = ctx.frame(&mut target, &mut app);
            ctx.input.released = false;
        }
        assert_eq!((app.clicks, app.on), (0, false));
        app.locked = false;
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(ctx.accessibility().nodes.iter().filter(|(_, n)| n.role() == Role::Button).all(|(_, n)| !n.is_disabled()));
    }
}
