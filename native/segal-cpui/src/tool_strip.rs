//! Groups of tools for a work area: a strip floating over it, such as the view commands of a graph,
//! and an island in the row above it, such as Undo, Redo and Search.
use crate::{IconTools, SegalTheme};
use cpui::{IconName, Place, Rect, Response, Side, Ui};

/// The space between the edge of the strip and its tools. A focus ring fits in it.
const PADDING: f32 = 4.;
/// The smallest side of a tool. A shorter column would crowd the targets.
const MIN_CELL: f32 = 32.;
/// The largest side of a tool, so that a column fits beside enlarged text.
const MAX_CELL: f32 = 56.;
/// The room of the line between two groups of tools.
const DIVIDER: f32 = 9.;

/// Where a strip stands and the size of its square tools.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolStrip {
    rect: Rect,
    cell: f32,
    column: bool,
}

impl ToolStrip {
    /// Lays out square tools in the lower left corner of `area`, `margin` away from its edges,
    /// as many in each group as `groups` says. The tools stand in one column. They shrink in a low
    /// area, and lie in one row where the column has no room at the smallest size. Returns `None`
    /// where the row has none either. The caller draws a [`Self::divider`] between two groups.
    pub fn lower_left(theme: &SegalTheme, area: Rect, margin: f32, groups: &[usize]) -> Option<Self> {
        let count = groups.iter().sum::<usize>() as f32;
        let dividers = groups.len().saturating_sub(1) as f32 * DIVIDER;
        let (across_w, across_h) = (area.w - 2. * (margin + PADDING), area.h - 2. * (margin + PADDING));
        let (room_w, room_h) = (across_w - dividers, across_h - dividers);
        let full = (36. * theme.ui_scaling_percent as f32 / 100.).clamp(MIN_CELL, MAX_CELL);
        let column = room_h >= count * MIN_CELL;
        let (along, across) = if column { (room_h, across_w) } else { (room_w, across_h) };
        // Even sizes keep centered text off half pixels.
        let cell = (full.min(along / count).min(across) / 2.).floor() * 2.;
        if cell < MIN_CELL {
            return None;
        }
        let (long, short) = (count * cell + dividers + 2. * PADDING, cell + 2. * PADDING);
        let (w, h) = if column { (short, long) } else { (long, short) };
        let rect = Rect::new(area.x + margin, area.y + area.h - margin - h, w, h);
        Some(Self { rect, cell, column })
    }

    /// The area the strip covers, in window logical pixels. Keep pointer input there from
    /// reaching what lies under it.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// The line between two groups of tools.
    pub fn divider(self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        let (w, h) = if self.column { (self.cell, DIVIDER) } else { (DIVIDER, self.cell) };
        ui.canvas(w, h).pointer_events_none().paint(|p| {
            let line = if self.column { Rect::new(6., 4., w - 12., 1.) } else { Rect::new(4., 6., 1., h - 12.) };
            p.rect(line, theme.palette.border);
        });
    }

    /// Draws the strip above what is already there. The caller declares as many tools as it laid
    /// out. Hints open beside the strip, never over a neighbouring tool.
    pub fn show(self, ui: &mut Ui<'_>, theme: &SegalTheme, tools: impl FnOnce(&mut Ui<'_>, &mut IconTools)) {
        let mut colors = ui.theme();
        colors.control_height_sm = self.cell;
        // The icons follow this size and keep space around them.
        colors.font_size_sm = theme.typography.description.min(self.cell / 2.8).floor();
        // The corners of the tools run parallel to the corners of the strip.
        colors.radius = theme.radii.control - PADDING;
        ui.overlay(Place::At(self.rect.x, self.rect.y))
            .w(self.rect.w)
            .h(self.rect.h)
            .p(PADDING)
            .bg(theme.palette.surface_elevated)
            .border(1., theme.palette.border)
            .rounded(theme.radii.control)
            .shadow_md()
            .children(|ui| {
                let strip = if self.column { ui.column() } else { ui.row() };
                strip.children(|ui| {
                    ui.with_theme(colors, |ui| {
                        let mut hints = IconTools::default();
                        tools(ui, &mut hints);
                        hints.finish_beside(ui, if self.column { Side::Right } else { Side::Top });
                    });
                });
            });
    }
}

/// The side of a tool in an island, for the UI size in use.
pub fn island_cell(theme: &SegalTheme) -> f32 {
    ((32. * theme.ui_scaling_percent as f32 / 100.).clamp(MIN_CELL, 44.) / 2.).round() * 2.
}

/// How high an island of tools is, and a command beside it.
pub fn island_height(theme: &SegalTheme) -> f32 {
    island_cell(theme) + 2. * PADDING
}

/// Tools that belong together, on a ground of their own in the row they are declared in: the
/// ground tells them from their neighbours. Hints open under it.
pub fn tool_island(ui: &mut Ui<'_>, theme: &SegalTheme, tools: impl FnOnce(&mut Ui<'_>, &mut IconTools)) {
    let mut colors = ui.theme();
    colors.control_height_sm = island_cell(theme);
    colors.radius = theme.radii.control - PADDING;
    island(ui, theme).p(PADDING).children(|ui| {
        ui.with_theme(colors, |ui| {
            let mut hints = IconTools::default();
            tools(ui, &mut hints);
            hints.finish(ui);
        });
    });
}

fn island<'u, 'a>(ui: &'u mut Ui<'a>, theme: &SegalTheme) -> cpui::Container<'u, 'a> {
    ui.row()
        .h(island_height(theme))
        .items_center()
        .bg(theme.palette.surface)
        .border(1., theme.palette.border)
        .rounded(theme.radii.control)
}

/// The command a work area starts with, on a ground like that of an island beside it. `labelled`
/// is whether there is room for its words: without them it keeps its name and shows it as a hint.
/// A command that is `unavailable` gives the reason in its hint and stays in reach of Tab.
pub fn island_command(ui: &mut Ui<'_>, theme: &SegalTheme, icon: IconName, label: &str, labelled: bool, unavailable: Option<&str>) -> Response {
    let mut colors = ui.theme();
    colors.control_height_sm = island_height(theme);
    colors.radius = theme.radii.control;
    if !labelled {
        // The button is as wide as it is high: padding would push the icon off its middle.
        colors.spacing = 0.;
    }
    let (response, anchor) = island(ui, theme).children_with_response(|ui| {
        ui.with_theme(colors, |ui| {
            let button = ui.button(if labelled { label } else { "" }).icon(icon).small().ghost().aria_label(label);
            let button = if labelled { button } else { button.w(colors.control_height_sm) };
            match unavailable {
                Some(reason) => button.disabled(true).focusable_when_disabled(true).aria_description(reason).response(),
                None => button.response(),
            }
        })
    });
    let hint = [(!labelled).then_some(label), unavailable].into_iter().flatten().collect::<Vec<_>>().join("\n");
    if !hint.is_empty() {
        ui.tooltip_with(if anchor.hovered() { &anchor } else { &response }, hint).side(Side::Bottom);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::accesskit::{self, Role};
    use cpui::{App, Context, Key, Offscreen};

    const NAMES: [&str; 3] = ["More", "180% · Reset", "Less"];

    fn theme(scale: i64) -> SegalTheme {
        SegalTheme::dark_studio().with_ui_scaling(scale).with_reduced_motion(true)
    }

    #[test]
    fn the_column_keeps_to_the_corner_and_gives_way_to_a_row() {
        let area = Rect::new(20., 30., 600., 400.);
        for (scale, cell) in [(40, 32.), (100, 36.), (125, 44.), (150, 54.), (200, 56.)] {
            let strip = ToolStrip::lower_left(&theme(scale), area, 14., &[4]).unwrap();
            assert!(strip.column && strip.cell == cell, "{scale}: {strip:?}");
            let (w, h) = (cell + 8., cell * 4. + 8.);
            assert_eq!(strip.rect(), Rect::new(34., 416. - h, w, h), "{scale}");
        }
        // The smallest column fills the height to the margins. One pixel less makes it a row.
        let at = |w: f32, h: f32| ToolStrip::lower_left(&theme(200), Rect::new(20., 30., w, h), 14., &[4]);
        assert_eq!(at(600., 164.).unwrap().rect(), Rect::new(34., 44., 40., 136.));
        assert_eq!(at(600., 163.).unwrap().rect(), Rect::new(34., 115., 232., 64.));
        // A row shrinks with the width and is left out when a tool would get too small to press.
        assert_eq!(at(164., 163.).unwrap().rect(), Rect::new(34., 139., 136., 40.));
        assert_eq!(at(163., 163.), None);
        assert_eq!(at(600., 67.), None);
        assert_eq!(at(67., 600.), None);
        assert!(at(68., 600.).is_some() && at(600., 68.).is_some());
    }

    #[test]
    fn the_lines_between_groups_take_room_along_the_strip() {
        let theme = theme(100);
        let at = |h: f32| ToolStrip::lower_left(&theme, Rect::new(0., 0., 400., h), 14., &[3, 2, 1]).unwrap();
        assert_eq!((at(400.).rect().w, at(400.).rect().h), (44., 6. * 36. + 2. * DIVIDER + 8.));
        // The smallest column holds its lines too. One pixel less makes it a row.
        let least = 6. * 32. + 2. * DIVIDER + 8. + 28.;
        assert_eq!(at(least).rect().h, least - 28.);
        assert_eq!((at(least - 1.).rect().w, at(least - 1.).rect().h), (6. * 36. + 2. * DIVIDER + 8., 44.));
    }

    struct Demo {
        theme: SegalTheme,
        margin: f32,
        value: &'static str,
        pressed: Vec<&'static str>,
    }

    impl App for Demo {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (w, h) = ui.window_size();
            ui.column().fill().children(|_| {});
            let strip = ToolStrip::lower_left(&self.theme, Rect::new(0., 0., w, h), self.margin, &[3]).unwrap();
            strip.show(ui, &self.theme, |ui, tools| {
                let pressed = [
                    tools.command(ui, IconName::Plus, NAMES[0], Some("Already at the most")).clicked(),
                    tools.value_command(ui, self.value, NAMES[1], "Reset").clicked(),
                    tools.command(ui, IconName::Minus, NAMES[2], None).clicked(),
                ];
                self.pressed.extend(NAMES.iter().zip(pressed).filter(|(_, pressed)| *pressed).map(|(name, _)| *name));
            });
        }
    }

    struct Screen {
        app: Demo,
        ctx: Context,
        target: Offscreen,
        now: std::time::Instant,
    }

    impl Screen {
        fn new(scale: i64, size: (f32, f32)) -> Self {
            let theme = theme(scale);
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let app = Demo { theme, margin: 14., value: "180%", pressed: Vec::new() };
            let mut screen =
                Self { app, ctx, target: Offscreen::new(size.0, size.1, 1.).unwrap(), now: std::time::Instant::now() };
            screen.frames();
            screen
        }

        fn frames(&mut self) {
            for _ in 0..4 {
                self.now += std::time::Duration::from_millis(200);
                self.ctx.input.time = Some(self.now);
                self.ctx.frame(&mut self.target, &mut self.app);
            }
        }

        fn key(&mut self, key: Key) {
            self.ctx.input.keys.push(key);
            self.frames();
        }

        fn bounds(&self, name: &str) -> accesskit::Rect {
            let tree = self.ctx.accessibility();
            tree.nodes.iter().find(|(_, n)| n.label() == Some(name)).unwrap().1.bounds().unwrap()
        }

        /// The only hint on screen.
        fn hint(&self) -> (String, accesskit::Rect) {
            let tree = self.ctx.accessibility();
            let hints: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Tooltip).collect();
            assert_eq!(hints.len(), 1);
            let id = hints[0].1.children().first().copied();
            let text = tree.nodes.iter().find(|(node, _)| Some(*node) == id).and_then(|(_, n)| n.value());
            (text.unwrap_or_default().to_owned(), hints[0].1.bounds().unwrap())
        }
    }

    #[test]
    fn hints_open_beside_the_strip_and_never_cover_a_neighbour() {
        for (scale, size, column) in [(100, (420., 300.), true), (200, (420., 300.), true), (100, (420., 130.), false)] {
            let mut screen = Screen::new(scale, size);
            let strip = NAMES.map(|name| screen.bounds(name));
            for (at, (name, hint)) in
                NAMES.into_iter().zip(["More\nAlready at the most", "Reset", "Less"]).enumerate()
            {
                screen.key(Key::Tab);
                let tree = screen.ctx.accessibility();
                let focused = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
                assert_eq!((focused.label(), focused.is_disabled()), (Some(name), at == 0));
                let (text, bounds) = screen.hint();
                assert_eq!(text, hint, "{scale}");
                if column {
                    assert!(bounds.x0 >= strip[0].x1, "{scale} {bounds:?} {strip:?}");
                } else {
                    assert!(bounds.y1 <= strip[0].y0, "{scale} {bounds:?} {strip:?}");
                }
                screen.key(Key::Enter);
            }
            // The command at its limit explains itself and does nothing.
            assert_eq!(screen.app.pressed, NAMES[1..]);
        }
    }

    #[test]
    fn the_value_fills_its_tool_and_stays_inside_at_every_scale() {
        for scale in [40, 75, 100, 125, 150, 175, 200] {
            let mut screen = Screen::new(scale, (200., 260.));
            let cell = screen.bounds(NAMES[1]);
            let with = screen.target.snapshot().pixels.clone();
            screen.app.value = "";
            screen.frames();
            assert_eq!(screen.bounds(NAMES[1]), cell, "{scale}");
            let without = screen.target.snapshot().pixels.clone();
            let ink: Vec<_> = with.iter().zip(&without).enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(at, _)| ((at % 200) as f64, (at / 200) as f64))
                .collect();
            let (left, right) = ink.iter().fold((f64::MAX, f64::MIN), |(l, r), (x, _)| (l.min(*x), r.max(*x)));
            assert!(right - left > (cell.x1 - cell.x0) / 2., "{scale}: {left} to {right} is too small to read");
            for (x, y) in ink {
                assert!(x >= cell.x0 + 1. && x < cell.x1 - 1. && y > cell.y0 && y < cell.y1, "{scale}: {x} {y} {cell:?}");
            }
        }
    }
}
