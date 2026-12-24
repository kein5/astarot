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

/// A field with its name over it, and what belongs to it under it.
pub(super) fn field_group(ui: &mut Ui<'_>, theme: &SegalTheme, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(theme.spacing.xsmall).children(body);
}

/// The words of a row.
#[derive(Clone, Copy, Default)]
pub(super) struct RowWords<'a> {
    pub name: &'a str,
    /// It heads the rows under it.
    pub strong: bool,
    /// The quiet line under the name. A row keeps its height without one.
    pub note: Option<&'a str>,
    /// The microphone's meter, at the end of the quiet line, or under it in a narrow panel.
    pub level: Option<f32>,
    /// The inputs and outputs of a workflow, drawn in place of the note.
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

/// A row: its words, then `end`.
fn row<R>(ui: &mut Ui<'_>, theme: &SegalTheme, words: RowWords<'_>, end: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let narrow = narrower_than(NARROW_WIDTH, ui.window_size().0, theme);
    let body = |ui: &mut Ui<'_>| {
        let weight = if words.strong { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
        ui.text(words.name).w_fill().text_size(theme.typography.body).font_weight(weight);
        if let Some(line) = words.line {
            let size = theme.typography.description;
            let height = (size * 1.5).round();
            ui.canvas(Sizing::FILL, height).pointer_events_none().paint(|p| line.paint(p, theme, Rect::new(0.0, 0.0, p.size().0, height), size));
            return;
        }
        if words.note.is_none() && words.level.is_none() {
            return;
        }
        let line = if narrow { ui.column() } else { ui.row().items_center() };
        line.w_fill().gap(theme.spacing.small).children(|ui| {
            ui.text(words.note.unwrap_or_default())
                .w_fill()
                .text_size(theme.typography.description)
                .text_color(theme.palette.secondary_text);
            if let Some(level) = words.level {
                level_meter(ui, theme, level);
            }
        });
    };
    match words.hint {
        Some(hint) => {
            let (_, said) = ui.column().w_fill().children_with_response(body);
            ui.tooltip(&said, hint);
        }
        // They leave the pointer to the row, which may open something.
        None => ui.column().w_fill().children(body),
    }
    end(ui)
}

/// A row that only says something.
pub(super) fn words_row(ui: &mut Ui<'_>, theme: &SegalTheme, name: &str, note: &str) {
    let margin = row_margin(ui, theme);
    ui.row().w_fill().px(margin).py(theme.spacing.xsmall).children(|ui| row(ui, theme, RowWords { note: Some(note), ..RowWords::new(name) }, |_| ()));
}

/// A button that is an icon alone. `said` is its name where `hint` says less.
pub(super) fn icon_button(ui: &mut Ui<'_>, icon: IconName, hint: &str, said: Option<&str>) -> Response {
    ui.button("").icon(icon).icon_only().ghost().small().aria_label(said.unwrap_or(hint)).tooltip(hint).response()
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

/// A row that ends in a switch, with what `before` draws in front of it. Returns the switch.
pub(super) fn switch_row(ui: &mut Ui<'_>, theme: &SegalTheme, words: RowWords<'_>, on: &mut bool, said: Said<'_>, disabled: bool, before: impl FnOnce(&mut Ui<'_>)) -> Response {
    // A narrow panel wraps the names, and two wrapped rows need room between them.
    let room = theme.spacing.xsmall * if narrower_than(NARROW_WIDTH, ui.window_size().0, theme) { 1.0 } else { 0.5 };
    let margin = row_margin(ui, theme);
    let controls = |ui: &mut Ui<'_>| {
        before(ui);
        ui.row().mr(-SWITCH_LABEL_GAP).children(|ui| {
            scaled_switch(ui, theme, on, "", SwitchOptions { disabled, name: Some(said.name), description: said.detail, at_row_end: true, ..SwitchOptions::default() })
        })
    };
    let line = if words.apart { ui.column().items_end() } else { ui.row().items_center() };
    line.w_fill().min_h(theme.spacing.section).px(margin).py(room).gap(theme.spacing.small).children(|ui| {
        let apart = words.apart;
        row(ui, theme, words, |ui| if apart { ui.row().gap(theme.spacing.small).items_center().children(controls) } else { controls(ui) })
    })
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
    let (arrow, pressed) = line.children_with_response(|ui| {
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
    if pressed.clicked() && !arrow.clicked() {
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
        ui.tooltip(&button, words);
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
