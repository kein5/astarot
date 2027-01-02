//! The panel's cards and their rows. Every row has one shape: its name, one quiet line under it,
//! and what is pressed at its end, so the switches and the arrows stand in one column.
use super::*;
use crate::node_graph::run_line::RunLine;
use cpui::{Color, Font, Painter, Sizing, Theme};
use segal_cpui::{ItemLine, sentence_prefix};

/// What stands on the panel's ground as one group: rows, one under the other.
pub(super) fn card(ui: &mut Ui<'_>, theme: &SegalTheme, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().p(theme.spacing.xsmall).bg(theme.palette.surface).rounded(theme.radii.group).children(body);
}

/// The room beside a row's words. The narrowest panels give theirs to the words.
pub(super) fn row_margin(ui: &Ui<'_>, theme: &SegalTheme) -> f32 {
    if narrower_than(PAIRED_MIN_WIDTH, ui.window_size().0, theme) { theme.spacing.xsmall } else { theme.spacing.small }
}

/// What a card holds beside its rows, such as the fields under an arrow: in line with the names.
pub(super) fn card_body(ui: &mut Ui<'_>, theme: &SegalTheme, gap: f32, body: impl FnOnce(&mut Ui<'_>)) {
    let margin = row_margin(ui, theme);
    ui.column().w_fill().px(margin).pt(theme.spacing.xsmall).pb(theme.spacing.small).gap(gap).children(body);
}

/// The words of a row.
#[derive(Clone, Copy, Default)]
pub(super) struct RowWords<'a> {
    pub name: &'a str,
    /// It heads the rows under it.
    pub strong: bool,
    /// The inputs and outputs of a workflow and what needs the user, on the quiet line under the name. A
    /// row keeps its height without one.
    pub line: Option<&'a RunLine>,
    /// Says more of the words, under the pointer.
    pub hint: Option<&'a str>,
    /// What is pressed stands under the words, where the panel has no room for it beside them.
    pub apart: bool,
}

impl<'a> RowWords<'a> {
    pub fn new(name: &'a str) -> Self {
        Self { name, ..Self::default() }
    }
}

/// A row: its words, then `end`. Also returns the words container's response when a tooltip wraps
/// them, so a clickable row still receives clicks that land on the label.
fn row<R>(ui: &mut Ui<'_>, theme: &SegalTheme, words: RowWords<'_>, end: impl FnOnce(&mut Ui<'_>) -> R) -> (R, Option<Response>) {
    let body = |ui: &mut Ui<'_>| {
        let weight = if words.strong { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
        ui.text(words.name).w_fill().text_size(theme.typography.body).font_weight(weight);
        if let Some(line) = words.line {
            let size = theme.typography.description;
            let height = (size * 1.5).round();
            ui.canvas(Sizing::FILL, height).pointer_events_none().paint(|p| line.paint(p, theme, Rect::new(0.0, 0.0, p.size().0, height), size));
        }
    };
    let said = match words.hint {
        Some(hint) => {
            let (_, said) = ui.column().w_fill().children_with_response(body);
            segal_cpui::tooltip(ui, theme, &said, hint);
            Some(said)
        }
        // They leave the pointer to the row, which may open something.
        None => {
            ui.column().w_fill().children(body);
            None
        }
    };
    (end(ui), said)
}

/// A button that is an icon alone. `said` is its name where `hint` says less.
pub(super) fn icon_button(ui: &mut Ui<'_>, theme: &SegalTheme, icon: IconName, hint: &str, said: Option<&str>) -> Response {
    let (style, side) = crate::icon_square(ui, true);
    let response = ui.with_theme(style, |ui| {
        ui.button("").w(side).icon(icon).ghost().small().aria_label(said.unwrap_or(hint)).response()
    });
    segal_cpui::tooltip(ui, theme, &response, hint);
    response
}

/// The gap CPUI keeps between a switch and its words, also when it has none: it would leave the
/// switch short of the edge where the other controls end.
const SWITCH_LABEL_GAP: f32 = 8.0;

/// What assistive technology reads of a switch.
#[derive(Clone, Copy)]
pub(super) struct Said<'a> {
    pub name: &'a str,
    pub detail: Option<&'a str>,
}

/// A row that ends in a switch, with what `before` draws in front of it. Clicking anywhere on an
/// enabled row outside `before` toggles the switch. Returns the switch response and whether a
/// click on the row outside the switch toggled it.
pub(super) fn switch_row(ui: &mut Ui<'_>, theme: &SegalTheme, words: RowWords<'_>, on: &mut bool, said: Said<'_>, disabled: bool, before: impl FnOnce(&mut Ui<'_>) -> bool) -> (Response, bool) {
    // A narrow panel wraps the names, and two wrapped rows need room between them.
    let room = theme.spacing.xsmall * if narrower_than(NARROW_WIDTH, ui.window_size().0, theme) { 1.0 } else { 0.5 };
    let margin = row_margin(ui, theme);
    let mut before_clicked = false;
    let controls = |ui: &mut Ui<'_>| {
        before_clicked = before(ui);
        ui.row().mr(-SWITCH_LABEL_GAP).children(|ui| {
            scaled_switch(ui, theme, on, "", SwitchOptions { disabled, name: Some(said.name), description: said.detail, at_row_end: true, ..SwitchOptions::default() })
        })
    };
    let line = if words.apart { ui.column().items_end() } else { ui.row().items_center() };
    let line = line.w_fill().min_h(theme.spacing.section).px(margin).py(room).gap(theme.spacing.small).rounded(theme.radii.control);
    let line = if disabled { line } else { line.hover(|style| style.bg(theme.palette.secondary_hover)) };
    let ((switch, words_resp), row_resp) = line.children_with_response(|ui| {
        let apart = words.apart;
        row(ui, theme, words, |ui| if apart { ui.row().gap(theme.spacing.small).items_center().children(controls) } else { controls(ui) })
    });
    let hovered = row_resp.hovered() || words_resp.as_ref().is_some_and(Response::hovered);
    let clicked = row_resp.clicked() || words_resp.as_ref().is_some_and(Response::clicked);
    if !disabled && hovered {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    let toggled_by_row = !disabled && clicked && !switch.clicked() && !before_clicked;
    if toggled_by_row {
        *on = !*on;
        ui.focus(&switch);
        ui.request_repaint();
    }
    (switch, toggled_by_row)
}

/// A row that opens what stands under it: the whole row takes the pointer, and the arrow at its
/// end the keyboard. `said` is what assistive technology reads.
pub(super) fn fold_row(ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut TabStops, words: RowWords<'_>, said: &str, open: &mut bool) {
    let side = ui.theme().control_height_sm;
    let icon = (theme.typography.body * 1.1).round();
    let margin = row_margin(ui, theme);
    let line = ui
        .row()
        .w_fill()
        .min_h(theme.spacing.section + theme.spacing.small)
        .px(margin)
        .py(theme.spacing.xsmall)
        .gap(theme.spacing.small)
        .items_center()
        .rounded(theme.radii.control)
        .hover(|style| style.bg(theme.palette.secondary_hover));
    let ((arrow, words_resp), pressed) = line.children_with_response(|ui| {
        row(ui, theme, words, |ui| {
            // The arrow ends where the switches do; the button around it reaches past that.
            ui.stack().w(side).h(side).mr(-((side - icon) * 0.5).round()).items_center().justify_center().children(|ui| {
                ui.icon(if *open { IconName::ChevronUp } else { IconName::ChevronDown }).size(icon).text_color(theme.palette.secondary_text);
                // CPUI's own button draws no more than the focus ring here: the row is its face.
                let base = ui.theme();
                let clear = |color: Color| color.alpha(0.0);
                let unpainted = Theme { muted: clear(base.muted), secondary: clear(base.secondary), ..base };
                ui.with_theme(unpainted, |ui| ui.column().w(side).children(|ui| ui.toggle(open, "").small().self_stretch().aria_label(said).response()))
            })
        })
    });
    let clicked = pressed.clicked() || words_resp.as_ref().is_some_and(Response::clicked);
    if clicked && !arrow.clicked() {
        *open = !*open;
        ui.focus(&arrow);
        ui.request_repaint();
    }
    stops.add(&arrow);
}

/// One line of words from `x`, in the middle of what is painted, shortened to end before `end`.
/// Returns whether it was shortened.
fn line(p: &mut Painter<'_>, size: f32, x: f32, end: f32, words: &str, color: Color) -> bool {
    let font = Font::ui(size);
    let shown = sentence_prefix(words, end - x, |part| p.measure(font, part));
    let y = ((p.size().1 - size * 1.5) * 0.5).max(0.0);
    p.text(font, (x, y), &shown, color);
    shown != words
}

/// CPUI's own button, clear but for its focus ring, over a `face` that is painted under it:
/// assistive technology reads the button, and no second text beside it. While it takes no press,
/// it is as faint as CPUI's own controls.
fn clear_button(ui: &mut Ui<'_>, look: Style, height: f32, said: &str, enabled: bool, over: impl FnOnce(Style) -> Style, face: impl FnMut(&mut Painter<'_>)) -> Response {
    let base = ui.theme();
    let button = ui.container(look.w_fill().h(height).dimmed(&base, !enabled));
    let button = if enabled { button.hover(over) } else { button };
    button.children(|ui| {
        ui.canvas(Sizing::FILL, height).paint(face);
        let clear = |color: Color| color.alpha(0.0);
        let unpainted = Theme { muted: clear(base.muted), foreground: clear(base.foreground), control_height: height, ..base };
        ui.with_theme(unpainted, |ui| ui.button("").ghost().w_fill().disabled(!enabled).aria_label(said).response())
    })
}

/// A row that is a button as a whole: a quiet `mark`, then its words on one line. Words too long
/// for it are whole in its tooltip.
pub(super) fn button_row(ui: &mut Ui<'_>, theme: &SegalTheme, mark: &str, words: &str, said: &str, enabled: bool) -> Response {
    let height = ui.theme().control_height_sm;
    let look = Style::stack().rounded(theme.radii.control);
    let margin = row_margin(ui, theme);
    let mut shortened = false;
    let button = clear_button(ui, look, height, said, enabled, |style| style.bg(theme.palette.secondary_hover), |p| {
        let (start, end) = (margin, p.size().0 - margin);
        let small = theme.typography.description;
        let after = start + p.measure(Font::ui(small), mark) + theme.spacing.small;
        line(p, small, start, end, mark, theme.palette.secondary_text);
        shortened = line(p, theme.typography.body, after, end, words, theme.palette.text);
    });
    if shortened {
        segal_cpui::tooltip(ui, theme, &button, words);
    }
    button
}

/// The width of the selects' own arrow.
const ARROW: f32 = 10.0;

fn field_margin(base: &Theme) -> f32 {
    base.spacing * 1.5
}

/// The width at which [`menu_field`] shows `words` whole.
pub(crate) fn menu_field_width(ui: &Ui<'_>, theme: &SegalTheme, words: &str) -> f32 {
    let font = Font::ui(theme.typography.body);
    (ui.font_system().measure(font, words) + 2.0 * field_margin(&ui.theme()) + ARROW + theme.spacing.small).ceil()
}

/// A field that opens a menu, drawn like the selects beside it: what is in use, then an arrow.
pub(crate) fn menu_field(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, said: &str, enabled: bool) -> Response {
    let base = ui.theme();
    let look = Style::stack().bg(base.surface).border(1, base.border).rounded(base.radius);
    clear_button(ui, look, base.control_height, said, enabled, |style| style.border(1, base.border_strong), |p| {
        let (width, height) = p.size();
        let margin = field_margin(&base);
        // The selects' own arrow, 10 by 6.
        let (x, y) = (width - margin - ARROW, (height - 6.0) * 0.5);
        line(p, theme.typography.body, margin, x - theme.spacing.small, words, theme.palette.text);
        p.line((x + 1.0, y + 1.0), (x + 5.0, y + 5.0), 1.5, base.muted_foreground);
        p.line((x + 5.0, y + 5.0), (x + 9.0, y + 1.0), 1.5, base.muted_foreground);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::accesskit::Role;
    use cpui::{App, Context, Offscreen};

    struct PanelSwitchHarness {
        theme: SegalTheme,
        on: bool,
        disabled: bool,
        hint: Option<&'static str>,
        toggles: usize,
        before_clicks: usize,
    }

    impl App for PanelSwitchHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().fill().p(12.0).children(|ui| {
                let words = RowWords { hint: self.hint, ..RowWords::new("Workflow row") };
                let (switch, by_row) = switch_row(ui, &self.theme, words, &mut self.on, Said { name: "Workflow row", detail: None }, self.disabled, |ui| {
                    let button = icon_button(ui, &self.theme, IconName::Diagram, "Open in graph", None);
                    if button.clicked() {
                        self.before_clicks += 1;
                        return true;
                    }
                    false
                });
                if switch.changed() || by_row {
                    self.toggles += 1;
                }
            });
        }
    }

    #[test]
    fn clicking_panel_switch_row_toggles_without_firing_on_before_button() {
        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        let mut target = Offscreen::with_fonts(420.0, 120.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = PanelSwitchHarness { theme, on: false, disabled: false, hint: Some("Row hint"), toggles: 0, before_clicks: 0 };

        let click = |target: &mut Offscreen, ctx: &mut Context, app: &mut PanelSwitchHarness, x: f32, y: f32| {
            ctx.input.pointer = Some((x, y));
            ctx.input.pressed = true;
            ctx.input.down = true;
            ctx.input.released = false;
            let _ = ctx.frame(target, app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(target, app);
            ctx.input.released = false;
            let _ = ctx.frame(target, app);
        };

        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);
        let tree = ctx.accessibility();
        let label = tree.nodes.iter().find(|(_, n)| n.role() == Role::Label && n.value() == Some("Workflow row")).and_then(|(_, n)| n.bounds()).expect("label");
        let open_btn = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("Open in graph")).and_then(|(_, n)| n.bounds()).expect("open button");

        // Clicking the workflow name toggles the switch once.
        click(&mut target, &mut ctx, &mut app, ((label.x0 + label.x1) * 0.5) as f32, ((label.y0 + label.y1) * 0.5) as f32);
        assert!(app.on);
        assert_eq!(app.toggles, 1);
        assert_eq!(app.before_clicks, 0);

        // Clicking the Open in graph icon button fires only that button, not the switch.
        click(&mut target, &mut ctx, &mut app, ((open_btn.x0 + open_btn.x1) * 0.5) as f32, ((open_btn.y0 + open_btn.y1) * 0.5) as f32);
        assert!(app.on, "clicking before button must not toggle workflow switch");
        assert_eq!(app.toggles, 1);
        assert_eq!(app.before_clicks, 1);
    }
}
