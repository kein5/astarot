//! Segal-specific layout and display primitives built on CPUI containers.
//!
//! Following the two-tier split from the UI framework PoC report:
//! - Complex interactive/IME/accessibility controls (`TextInput`, `Switch`, `Slider`, `Select`,
//!   `Button`, `List`, `Dialog`) use CPUI's built-in widgets styled through [`SegalTheme::to_cpui_theme`].
//! - Domain layout shells (`setting_group`, `setting_row`, `status_readout`, `section_header`)
//!   live here so ASTAROT's spacing, borders, and narrow-width stacking rules stay consistent.



use cpui::accesskit::Role;
use cpui::{Align, Color, Font, FontWeight, IconName, Place, Rect, Response, Side, Theme, Ui, Widget};

use crate::tokens::SegalTheme;

/// Width threshold (logical px) below which [`setting_row`] stacks the control beneath its label
/// (`DESIGN.md`: "Field labels stack below 700px").
pub const NARROW_BREAKPOINT: f32 = 700.0;

/// Maximum width (logical px at 100% UI scaling) of a settings page body column so labels and
/// controls stay close and scannable even on wide or maximized windows.
pub const SETTING_CONTENT_MAX_WIDTH_BASE: f32 = 800.0;

/// Computes the readable maximum width (logical px) of a settings page body column at `theme`'s
/// UI scaling.
pub fn setting_content_max_width(theme: &SegalTheme) -> f32 {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    (SETTING_CONTENT_MAX_WIDTH_BASE * scale).round()
}

/// Control footprint for a trailing-control settings row so compact controls do not steal
/// horizontal room from the label column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailingControl {
    /// A toggle switch at the end of the row.
    Switch,
    /// A compact action button at the end of the row.
    Button,
}

const MIN_LABEL_WIDTH_AT_100: f32 = 220.0;
const MIN_CONTROL_WIDTH_AT_100: f32 = 260.0;
/// The control column's width once a row has room to spare: every field of a page is then as
/// wide as the next one, and the room goes to the names.
const CONTROL_COLUMN_WIDTH_AT_100: f32 = 320.0;
/// The lowest a settings row gets, so that a switch stands in as high a row as a field does.
const ROW_MIN_HEIGHT_AT_100: f32 = 52.0;
/// The room over and under what a row holds: a field of the usual height fills the least height.
const ROW_PADDING_AT_100: f32 = 6.0;
const COMPACT_CONTROL_MIN_WIDTH: f32 = 44.0;
const COMPACT_CONTROL_WIDTH_AT_100: f32 = 48.0;
const LABEL_WIDTH_RATIO: f32 = 0.48;

const MIN_COMPACT_LABEL_AT_100: f32 = 160.0;
const SWITCH_RESERVE_AT_100: f32 = 56.0;
const BUTTON_RESERVE_AT_100: f32 = 220.0;

/// Compact control slot width (`COMPACT_CONTROL_WIDTH_AT_100` scaled by UI scaling, floored at
/// [`COMPACT_CONTROL_MIN_WIDTH`] so CPUI's unscaled switch never overflows at low UI scaling).
fn compact_control_slot_width(theme: &SegalTheme) -> f32 {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    (COMPACT_CONTROL_WIDTH_AT_100 * scale)
        .round()
        .max(COMPACT_CONTROL_MIN_WIDTH)
}

/// Whether a toggle-only row with `available_width` can hold its label and compact switch
/// side by side without squeezing the label below [`MIN_LABEL_WIDTH_AT_100`] (scaled).
fn compact_row_fits_side_by_side(available_width: f32, theme: &SegalTheme) -> bool {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let min_label = (MIN_LABEL_WIDTH_AT_100 * scale).round();
    available_width >= min_label + theme.spacing.medium + compact_control_slot_width(theme)
}

/// Computes the label column width (logical px) for a two-column [`setting_row`], or returns
/// `None` when the row should stack vertically.
///
/// Stacks whenever `available_width` is below [`NARROW_BREAKPOINT`] or cannot fit both a scaled
/// label column and a usable control column side by side.
pub fn setting_row_label_width(available_width: f32, theme: &SegalTheme) -> Option<f32> {
    if available_width < NARROW_BREAKPOINT {
        return None;
    }
    two_column_label_width(available_width, theme)
}

/// The label column's width for a row that has `available_width` in a window `window_width`
/// wide, or `None` when the row stacks: in a window under [`NARROW_BREAKPOINT`], or where the row
/// cannot hold two columns. The window decides, not the row's own width: beside a navigation
/// rail a row is narrower than the breakpoint in a window that is not (`DESIGN.md`: the labels
/// stack under 42rem of content or in a 700 px window).
fn row_label_width(window_width: f32, available_width: f32, theme: &SegalTheme) -> Option<f32> {
    if window_width < NARROW_BREAKPOINT {
        return None;
    }
    two_column_label_width(available_width, theme)
}

/// The label column's width for a row that has `available_width`, or `None` when that width
/// cannot hold a scaled label column and a usable control column side by side.
fn two_column_label_width(available_width: f32, theme: &SegalTheme) -> Option<f32> {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let gap = theme.spacing.medium;
    let min_label = (MIN_LABEL_WIDTH_AT_100 * scale).round();
    let min_control = (MIN_CONTROL_WIDTH_AT_100 * scale).round();
    if available_width < min_label + gap + min_control {
        return None;
    }
    // A control's words do not get as small as the scaling does, and nor does its column. The
    // room is that of a settings page: `available_width` is the last frame's, and a name that
    // took all of a wider one would hold the page wider than its pane, more so every frame.
    let words = scale.max(theme.typography.body / SegalTheme::lilac().with_ui_scaling(100).typography.body);
    let spare = available_width.min(setting_content_max_width(theme)) - gap - (CONTROL_COLUMN_WIDTH_AT_100 * words).round();
    Some(
        (available_width * LABEL_WIDTH_RATIO)
            .max(spare)
            .clamp(min_label, available_width - gap - min_control)
            .round(),
    )
}

/// Computes the maximum label width (logical px) for a trailing-control row (`Switch` or compact
/// `Button`), or `None` when the row must stack vertically.
///
/// Unlike two-column field rows, trailing rows do not force the label box to fill this width:
/// short labels keep their natural width so shrinking a window never locks a card wide.
pub fn trailing_row_label_width(
    window_width: f32,
    available_width: f32,
    kind: TrailingControl,
    theme: &SegalTheme,
) -> Option<f32> {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let gap = theme.spacing.medium;
    // Clamp against the window width so a stale pre-resize `available_width()` cannot keep a
    // trailing row wider than a narrowed viewport.
    let bounded = available_width.min((window_width - 2.0 * theme.spacing.medium).max(0.0));
    match kind {
        TrailingControl::Switch => {
            let min_label = (MIN_COMPACT_LABEL_AT_100 * scale).round();
            let reserve = (SWITCH_RESERVE_AT_100 * scale).round().max(compact_control_slot_width(theme));
            if !compact_row_fits_side_by_side(available_width, theme) || bounded < min_label + gap + reserve {
                return None;
            }
            Some((bounded - gap - reserve).round())
        }
        TrailingControl::Button => {
            if window_width < NARROW_BREAKPOINT {
                return None;
            }
            let min_label = (MIN_LABEL_WIDTH_AT_100 * scale).round();
            let reserve = (BUTTON_RESERVE_AT_100 * scale).round();
            if bounded < min_label + gap + reserve {
                return None;
            }
            Some((bounded - gap - reserve).round())
        }
    }
}

/// Semantic tone for [`status_readout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadoutTone {
    Info,
    Active,
    Warning,
    Failed,
}

/// Shows a tooltip bubble anchored to `anchor` when triggered by keyboard focus.
///
/// Only a settings row's control opens it, for the row's label: CPUI's own tooltip opens on the
/// keyboard focus of the widget it is on only, and below it only.
///
/// Mirrors CPUI's built-in hover tooltip styling (`Theme::tooltip` / `tooltip_foreground`) and
/// exposes `Role::Tooltip` to AccessKit so keyboard users get the same explanation as pointer hover.
/// Opens above the anchor in stacked narrow layouts (`DESIGN.md`: does not cover the control below).
fn show_focus_tooltip(
    ui: &mut Ui<'_>,
    anchor: Rect,
    text: &str,
    max_width: Option<f32>,
    above: bool,
) {
    if anchor.w <= 0.0 || anchor.h <= 0.0 {
        return;
    }
    let t = ui.theme();
    let place = if above {
        Place::Anchored {
            anchor,
            side: Side::Top,
            align: Align::Start,
        }
    } else {
        Place::Below(anchor)
    };
    const PAD_X: f32 = 8.0;
    let constrained_text_w = max_width.and_then(|limit| {
        let inner = (limit - PAD_X * 2.0).max(0.0);
        let natural = ui.font_system().measure(Font::ui(t.font_size_sm), text).ceil();
        (natural > inner).then_some(inner)
    });
    let mut overlay = ui
        .overlay(place)
        .px(PAD_X)
        .py(4.0)
        .bg(t.tooltip)
        .rounded(t.radius_sm);
    if let Some(limit) = max_width {
        overlay = overlay.max_w(limit);
    }
    overlay.children(|ui| {
        let mut tip = ui
            .text(text)
            .text_sm()
            .text_color(t.tooltip_foreground)
            .aria_role(Role::Tooltip);
        if let Some(w) = constrained_text_w {
            tip = tip.w(w);
        }
        drop(tip);
    });
}

/// The width a label's text is given so that it wraps inside its place, or `None` while it fits
/// on one line and keeps its own width. Its place is the label column (`fixed_width`) or, in the
/// stacked layout, the width that is left, less `reserved` for what stands beside the text.
fn label_wrap_width(ui: &mut Ui<'_>, fixed_width: Option<f32>, reserved: f32, font: Font, text: &str) -> Option<f32> {
    let max_text_width = match fixed_width {
        Some(width) => Some((width - reserved).max(0.0)),
        None => {
            let avail = ui.available_width();
            (avail > 0.0).then(|| (avail - reserved).max(0.0))
        }
    };
    let natural_width = ui.font_system().measure(font, text).ceil();
    max_text_width.filter(|&max_w| natural_width > max_w)
}

/// Hoverable text with a trailing info icon so [`cpui::Element::tooltip`] attaches to a real
/// interactive container (`children_with_response` registers in `ctx.widgets`, unlike plain
/// non-selectable `ui.text`), while constraining long labels so they wrap inside the remaining
/// column width without pushing or clipping the info icon.
struct TooltipLabel<'a> {
    text: &'a str,
    description: &'a str,
    text_size: f32,
    font_weight: FontWeight,
    text_color: Color,
    /// Width cap for wrapping text; when `fix_box_width` is true the container also takes this
    /// exact width (for two-column field alignment). When `fix_box_width` is false the container
    /// shrinks to the text's natural width up to this cap (for trailing-control rows).
    fixed_width: Option<f32>,
    fix_box_width: bool,
    fill_width: bool,
    icon_size: f32,
    icon_color: Color,
    icon_gap: f32,
    focusable_icon: bool,
    heading: bool,
    /// Whether the info mark stands by the text's last line, after a sentence, rather than
    /// beside the middle of a name.
    mark_after_last_line: bool,
    /// Where the info mark's response is put, to open its tooltip on the mark's keyboard focus.
    icon: Option<&'a mut Option<Response>>,
}

impl Widget for TooltipLabel<'_> {
    fn show(mut self, ui: &mut Ui<'_>) -> Response {
        let reserved_icon = self.icon_size + self.icon_gap;
        let text_font = Font::ui(self.text_size).weight(self.font_weight);
        let constrained_width = label_wrap_width(ui, self.fixed_width, reserved_icon, text_font, self.text);

        // Let the text shaper keep the mark with the last word of a wrapped lead.
        // The whole sentence owns the tooltip. The control describes it without the mark.
        if self.mark_after_last_line && !self.focusable_icon && constrained_width.is_some() {
            let row = match self.fixed_width {
                Some(width) if !self.fix_box_width => ui.row().w(width),
                _ => ui.row().w_fill(),
            };
            let (_, response) = row.children_with_response(|ui| {
                ui.text(format!("{}\u{a0}ⓘ", self.text))
                    .w_fill()
                    .text_size(self.text_size)
                    .font_weight(self.font_weight)
                    .text_color(self.text_color)
                    .aria_value(self.text);
            });
            return response;
        }
        let row = match self.fixed_width {
            Some(width) if self.fix_box_width => ui.row().w(width).overflow_hidden(),
            Some(width) => ui.row().max_w(width).overflow_hidden(),
            None if self.fill_width => ui.row().w_fill(),
            None => ui.row(),
        }
        .gap(self.icon_gap);
        let row = if self.mark_after_last_line { row.items_end() } else { row.items_center() };

        let (_, response) = row.children_with_response(|ui| {
            let mut label_el = ui
                .text(self.text)
                .text_size(self.text_size)
                .font_weight(self.font_weight)
                .text_color(self.text_color);
            if self.heading {
                label_el = label_el.aria_role(Role::Heading).aria_label(self.text);
            }
            if let Some(w) = constrained_width {
                label_el = label_el.w(w);
            }
            drop(label_el);

            let icon_size = self.icon_size;
            let icon_color = self.icon_color;
            let icon = ui.canvas(icon_size, icon_size).rounded(icon_size * 0.5);
            // A mark that takes the keyboard itself, as a heading's does, is named by the label
            // and tells the description as its accessible description. A row's mark is left out
            // of what assistive technology reads, as the Tauri app's mark is: the row's controls
            // tell the description (cpui#336).
            let icon = if self.focusable_icon {
                icon.focusable().aria_role(Role::Button).aria_label(self.text).aria_description(self.description)
            } else {
                icon
            };
            let icon_resp = icon.paint(|p| {
                let color = if p.response().focused() || p.response().hovered() {
                    p.theme().foreground
                } else {
                    icon_color
                };
                p.icon(
                    IconName::Info,
                    Rect::new(0.0, 0.0, icon_size, icon_size),
                    color,
                );
            });
            if let Some(slot) = self.icon.as_deref_mut() {
                *slot = Some(icon_resp);
            }
        });
        response
    }
}

/// Gives a label's info mark CPUI's tooltip, which opens while the mark has the keyboard focus,
/// unless the pointer rests on the label, whose own tooltip says the same. It is declared also
/// while the mark has no focus: CPUI then lets the tooltip open again after Escape closed it.
fn info_mark_tooltip(ui: &mut Ui<'_>, mark: Option<Response>, label: &Response, text: &str) {
    if let Some(mark) = mark.filter(|_| !label.hovered()) {
        ui.tooltip(&mark, text);
    }
}

/// Top-level page or section heading with an optional tooltip subtitle.
///
/// The subtitle is exposed via CPUI's `.tooltip(...)` on pointer hover, via a keyboard-focusable
/// info mark (`DESIGN.md`: "a heading's mark takes focus itself"), and as the info mark's
/// accessible description even before hover or focus.
pub fn section_header(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str, subtitle: Option<&str>) {
    ui.row().w_fill().items_center().children(|ui| match subtitle {
        Some(sub) => {
            let mut info = None;
            let widget = TooltipLabel {
                text: title,
                description: sub,
                text_size: theme.typography.heading,
                font_weight: FontWeight::SEMIBOLD,
                text_color: theme.palette.text,
                fixed_width: None,
                fix_box_width: false,
                fill_width: false,
                icon_size: theme.typography.body,
                icon_color: theme.palette.description_text,
                icon_gap: theme.spacing.xsmall + 2.0,
                focusable_icon: true,
                heading: true,
                mark_after_last_line: false,
                icon: Some(&mut info),
            };
            let label_resp = ui.add(widget).tooltip(sub).response();
            info_mark_tooltip(ui, info, &label_resp, sub);
        }
        None => {
            ui.text(title).aria_role(Role::Heading).aria_label(title)
                .text_size(theme.typography.heading)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.palette.text);
        }
    });
}

pub use crate::setting_surface::setting_group;

/// [`setting_group`] with an optional hint tucked behind a focusable info mark beside the group
/// heading (matching [`section_header`]), instead of printing a long paragraph above the rows.
pub fn setting_group_with_hint(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    title: &str,
    hint: Option<&str>,
    body: impl FnOnce(&mut Ui<'_>),
) {
    ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
        ui.row().w_fill().items_center().children(|ui| match hint {
            Some(words) => {
                let mut info = None;
                let widget = TooltipLabel {
                    text: title,
                    description: words,
                    text_size: theme.typography.subheading,
                    font_weight: FontWeight::SEMIBOLD,
                    text_color: theme.palette.secondary_text,
                    fixed_width: None,
                    fix_box_width: false,
                    fill_width: false,
                    icon_size: row_mark_size(theme),
                    icon_color: theme.palette.description_text,
                    icon_gap: row_mark_gap(theme),
                    focusable_icon: true,
                    heading: true,
                    mark_after_last_line: false,
                    icon: Some(&mut info),
                };
                let label_resp = ui.add(widget).tooltip(words).response();
                info_mark_tooltip(ui, info, &label_resp, words);
            }
            None => {
                ui.text(title)
                    .aria_role(Role::Heading)
                    .aria_label(title)
                    .text_size(theme.typography.subheading)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.palette.secondary_text);
            }
        });
        ui.column()
            .w_fill()
            .px(theme.spacing.medium)
            .py(theme.spacing.small)
            .gap(theme.spacing.xsmall)
            .bg(theme.palette.surface)
            .rounded(theme.radii.group)
            .children(body);
    });
}

/// Gives a control of a settings row the row's description as its own accessible description.
///
/// A row draws its description only in the tooltip of its label, which also opens while a control
/// of the row has the keyboard focus. Each control whose focus opens it carries the same words
/// for assistive technology (`DESIGN.md`: the words stay the control's accessible description),
/// so that a screen reader says them where the tooltip shows them.
pub trait RowDescription: Sized {
    /// Tells assistive technology the row's `description` about this control. A row without a
    /// description leaves the control as it is.
    fn row_description(self, description: Option<&str>) -> Self;
}

impl<W: Widget> RowDescription for cpui::Element<'_, '_, W> {
    fn row_description(self, description: Option<&str>) -> Self {
        match description {
            Some(words) => self.aria_description(words),
            None => self,
        }
    }
}

/// One settings row with a label, optional tooltip description, and right-aligned control.
///
/// The optional `description` is exposed via CPUI's `.tooltip(...)` on pointer hover, via a
/// focusable info mark for keyboard users, and in AccessKit before hover. `control` gives its
/// controls the same words ([`RowDescription::row_description`]). Callers that want
/// focusing the row's own control to reveal the tooltip without adding an extra Tab stop on the
/// info mark can use [`setting_row_with_focus`]. Automatically stacks the control under the label
/// when the available width is narrower than [`NARROW_BREAKPOINT`] or too tight for a scaled
/// two-column layout.
pub fn setting_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>),
) {
    render_setting_row(
        ui,
        theme,
        RowWords::Label { label, description },
        RowMode::Standard,
        true,
        |ui| {
            control(ui);
            false
        },
        |_| {},
    );
}

/// One settings row whose optional tooltip description opens on pointer hover over the label AND
/// while any control rendered by `control` reports keyboard focus (`Response::focused()`).
///
/// Keeps Tab order strictly on the setting controls (matching `DESIGN.md`: the tooltip opens while
/// the pointer is on the label and while the row has keyboard focus). Each control whose focus
/// `control` reports carries the description ([`RowDescription::row_description`]): the tooltip
/// opens for it, and a screen reader says the same words. The row's info mark is left out of the
/// AccessKit tree, as the Tauri app's mark is, so that the words are not read twice.
pub fn setting_row_with_focus(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
) {
    render_setting_row(
        ui,
        theme,
        RowWords::Label { label, description },
        RowMode::Standard,
        false,
        control,
        |_| {},
    );
}

/// One settings row whose name is followed by a sentence that stays on screen, with the row's
/// `details` as the hint after that sentence.
///
/// For what leaves the PC, or what a switch changes beyond itself (`DESIGN.md`: said in one
/// sentence that stays on screen; its details are the hint after that sentence, not after the
/// label). The `lead` sentence goes under the name in the description's look, and the info mark
/// follows its last line; the name has no mark. The details open in a tooltip under the
/// sentence, so that it stays in view beside them, while the pointer is on the sentence and while
/// a control rendered by `control` reports keyboard focus. In the stacked layout that tooltip
/// opens above the sentence, as a row's does above its label, so that it does not cover the
/// control. Each control whose focus `control` reports carries [`lead_description`] as its
/// accessible description, and the info mark is left out of the AccessKit tree, as in
/// [`setting_row_with_focus`].
pub fn setting_row_with_lead(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    lead: &str,
    details: &str,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
) {
    render_setting_row(
        ui,
        theme,
        RowWords::Lead { label, lead, details },
        RowMode::Standard,
        false,
        control,
        |_| {},
    );
}

/// Pointer state of a settings row's label and control line (excluding any `under` content).
#[derive(Clone, Copy, Debug, Default)]
pub struct RowInteraction {
    /// True when the row itself (its label, info mark, or empty space) was clicked.
    pub clicked: bool,
    /// True while the pointer rests on the row's label, info mark, or empty space.
    pub hovered: bool,
}

impl RowInteraction {
    /// Returns whether either `switch` itself changed or an enabled row outside `switch` was
    /// clicked. Moves focus to `switch` and requests a repaint on a row click, and shows the
    /// pointer cursor while hovering an enabled row.
    pub fn toggle_switch(self, ui: &mut Ui<'_>, switch: &Response, disabled: bool) -> bool {
        if !disabled && self.hovered {
            ui.set_cursor(cpui::CursorIcon::Pointer);
        }
        if disabled {
            return false;
        }
        if switch.changed() {
            return true;
        }
        if self.clicked && !switch.clicked() {
            ui.focus(switch);
            ui.request_repaint();
            return true;
        }
        false
    }

    /// Applies [`Self::toggle_switch`] to a caller-owned boolean `value`: flips `*value` when the
    /// click landed on the row outside `switch` (`switch.changed()` already flipped `*value`).
    pub fn apply_to_switch(self, ui: &mut Ui<'_>, switch: &Response, value: &mut bool, disabled: bool) -> bool {
        if !disabled && self.hovered {
            ui.set_cursor(cpui::CursorIcon::Pointer);
        }
        if disabled {
            return false;
        }
        if switch.changed() {
            return true;
        }
        if self.clicked && !switch.clicked() {
            *value = !*value;
            ui.focus(switch);
            ui.request_repaint();
            return true;
        }
        false
    }
}

/// One settings row with a compact trailing control (`Switch` or action `Button`) right-aligned
/// at the end of the row so the label keeps generous single-line room. Any full-width status or
/// refusal message is rendered cleanly beneath the row by `under`.
pub fn setting_row_trailing(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    kind: TrailingControl,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
    under: impl FnOnce(&mut Ui<'_>),
) -> RowInteraction {
    render_setting_row(
        ui,
        theme,
        RowWords::Label { label, description },
        RowMode::Trailing(kind),
        false,
        control,
        under,
    )
}

/// [`setting_row_trailing`] with a persistent lead sentence under the label and its `details` as
/// the sentence's tooltip.
#[allow(clippy::too_many_arguments)]
pub fn setting_row_trailing_with_lead(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    lead: &str,
    details: &str,
    kind: TrailingControl,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
    under: impl FnOnce(&mut Ui<'_>),
) -> RowInteraction {
    render_setting_row(
        ui,
        theme,
        RowWords::Lead { label, lead, details },
        RowMode::Trailing(kind),
        false,
        control,
        under,
    )
}

#[derive(Clone, Copy)]
enum RowMode {
    Standard,
    Trailing(TrailingControl),
}

/// The accessible description of a control of a [`setting_row_with_lead`]: the sentence, then the
/// details (`DESIGN.md`: "The control is described by the sentence, then the details").
pub fn lead_description(lead: &str, details: &str) -> String {
    format!("{lead} {details}")
}

/// What a settings row says beside its control.
#[derive(Clone, Copy)]
enum RowWords<'a> {
    /// The row's name, with the description as the name's hint.
    Label { label: &'a str, description: Option<&'a str> },
    /// The row's name, then a sentence that stays on screen with the details as its hint.
    Lead { label: &'a str, lead: &'a str, details: &'a str },
}

impl<'a> RowWords<'a> {
    /// The words of the row's tooltip.
    fn hint(self) -> Option<&'a str> {
        match self {
            Self::Label { description, .. } => description,
            Self::Lead { details, .. } => Some(details),
        }
    }
}

/// A switch row with a compact slot and the full label width.
pub fn setting_toggle_row(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, description: Option<&str>, control: impl FnOnce(&mut Ui<'_>) -> bool) -> RowInteraction {
    setting_row_trailing(ui, theme, label, description, TrailingControl::Switch, control, |_| {})
}

/// A compact switch row with a persistent lead and accessible details.
pub fn setting_toggle_row_with_lead(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, lead: &str, details: &str, control: impl FnOnce(&mut Ui<'_>) -> bool) -> RowInteraction {
    setting_row_trailing_with_lead(ui, theme, label, lead, details, TrailingControl::Switch, control, |_| {})
}

/// The gap CPUI keeps between a switch and its words, also when it has none. A row's switch has
/// none, and the gap would leave it short of the edge where the other rows' controls end.
const SWITCH_LABEL_GAP: f32 = 8.0;

/// Whether a row's control, `focused` now, took the focus from the keyboard. A click leaves the
/// focus behind on what it pressed, and the row's words opened there would cover the rows under
/// it until the next click; the pointer has the row's name for them. The wheel takes the words away
/// too: they would stay over the page while their row is scrolled out of it.
fn focused_from_the_keyboard(ui: &mut Ui<'_>, focused: bool) -> bool {
    let input = ui.input();
    let pressing = input.pressed || input.down || input.released;
    let turning = input.scroll != 0.0;
    ui.local_mut("focus", || (false, false), |(was_focused, by_pointer)| {
        if focused {
            *by_pointer = if *was_focused { *by_pointer || turning } else { pressing };
        }
        *was_focused = focused;
        focused && !*by_pointer
    })
}

fn render_setting_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    words: RowWords<'_>,
    mode: RowMode,
    focusable_info: bool,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
    under: impl FnOnce(&mut Ui<'_>),
) -> RowInteraction {
    let (window_width, _) = ui.window_size();
    let available = ui.available_width();
    let label_width = match mode {
        RowMode::Standard => row_label_width(window_width, available, theme),
        RowMode::Trailing(kind) => trailing_row_label_width(window_width, available, kind, theme),
    };
    let stacked = label_width.is_none();
    let trailing = matches!(mode, RowMode::Trailing(_));
    let mut info = None;
    let mut label_resp: Option<Response> = None;
    let mut row_resp: Option<Response> = None;
    let mut control_focused = false;

    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let min_h = (ROW_MIN_HEIGHT_AT_100 * scale).round();
    let pad_y = (ROW_PADDING_AT_100 * scale).round();
    crate::setting_surface::setting_surface(ui, theme, |ui| {
        ui.column()
            .w_fill()
            .gap(theme.spacing.xsmall)
            .children(|ui| {
                match label_width {
                    None => {
                        let (_, resp) = ui
                            .column()
                            .w_fill()
                            .min_h(min_h)
                            .py(pad_y)
                            .justify_center()
                            .gap(theme.spacing.xsmall)
                            .children_with_response(|ui| {
                                label_resp = row_words(ui, theme, words, None, false, focusable_info, &mut info);
                                if trailing {
                                    // As deep as at the end of a row: the control keeps its id,
                                    // and so the keyboard, from one layout to the other.
                                    ui.column().w_fill().children(|ui| control_focused = control(ui));
                                } else {
                                    control_focused = control(ui);
                                }
                            });
                        row_resp = Some(resp);
                    }
                    Some(width) => {
                        let row = ui.row().w_fill().min_h(min_h).py(pad_y).gap(theme.spacing.medium).items_center();
                        let row = if trailing { row.justify_between() } else { row };
                        let (_, resp) = row.children_with_response(|ui| {
                            label_resp = row_words(ui, theme, words, Some(width), !trailing, focusable_info, &mut info);
                            if trailing {
                                let end = ui.row().items_center();
                                let end = if matches!(mode, RowMode::Trailing(TrailingControl::Switch)) {
                                    end.mr(-SWITCH_LABEL_GAP)
                                } else {
                                    end
                                };
                                end.children(|ui| {
                                    control_focused = control(ui);
                                });
                            } else {
                                control_focused = control(ui);
                            }
                        });
                        row_resp = Some(resp);
                    }
                }
                under(ui);
            });
        control_focused = focused_from_the_keyboard(ui, control_focused);
    });

    let interaction = RowInteraction {
        clicked: row_resp.as_ref().is_some_and(Response::clicked)
            || label_resp.as_ref().is_some_and(Response::clicked)
            || info.as_ref().is_some_and(Response::clicked),
        hovered: row_resp.as_ref().is_some_and(Response::hovered)
            || label_resp.as_ref().is_some_and(Response::hovered)
            || info.as_ref().is_some_and(Response::hovered),
    };

    // The tooltip belongs to what carries the info mark: the name, or the sentence after it.
    let description = words.hint();
    if let (Some(desc), Some(resp)) = (description, label_resp) {
        info_mark_tooltip(ui, info, &resp, desc);
    }
    if let (Some(desc), Some(resp)) = (description, label_resp)
        && control_focused
        && !resp.hovered()
    {
        // Cap focus tooltip width to a compact readable measure (never wider than the label column
        // or 280 px at 100% scale) so it never sprawls over open dropdowns or rows below.
        let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
        let tip_cap = (280.0 * scale).round();
        let max_w = label_width
            .map(|w| w.min(tip_cap))
            .or_else(|| {
                let avail = ui.available_width();
                (avail > 0.0).then_some(avail.min(tip_cap))
            });
        show_focus_tooltip(ui, resp.rect(), desc, max_w, stacked);
    }
    interaction
}

/// The size of a settings row's info mark, after its name or after its sentence.
fn row_mark_size(theme: &SegalTheme) -> f32 {
    (theme.typography.description + 2.0).max(12.0)
}

/// The room between a settings row's words and their info mark.
fn row_mark_gap(theme: &SegalTheme) -> f32 {
    theme.spacing.xsmall + 2.0
}

/// Draws what a row says beside its control. Returns the response of what carries the info mark,
/// which the row's tooltip belongs to: the name, or the sentence after it.
fn row_words(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    words: RowWords<'_>,
    fixed_width: Option<f32>,
    fix_box_width: bool,
    focusable_icon: bool,
    info: &mut Option<Response>,
) -> Option<Response> {
    let (label, lead, details) = match words {
        RowWords::Label { label, description } => {
            return row_label(ui, theme, label, description, fixed_width, fix_box_width, focusable_icon, info);
        }
        RowWords::Lead { label, lead, details } => (label, lead, details),
    };
    let mut sentence = None;
    let column = match fixed_width {
        Some(width) if fix_box_width => ui.column().w(width),
        Some(width) => ui.column().max_w(width),
        None => ui.column().w_fill(),
    };
    column.gap(2.0).children(|ui| {
        row_label(ui, theme, label, None, fixed_width, fix_box_width, focusable_icon, &mut None);
        // The description's look: what the row is said to do, not its name.
        let widget = TooltipLabel {
            text: lead,
            description: details,
            text_size: theme.typography.description,
            font_weight: FontWeight::NORMAL,
            text_color: theme.palette.description_text,
            fixed_width,
            fix_box_width,
            fill_width: fixed_width.is_none(),
            icon_size: row_mark_size(theme),
            icon_color: theme.palette.description_text,
            icon_gap: row_mark_gap(theme),
            focusable_icon,
            heading: false,
            mark_after_last_line: true,
            icon: Some(info),
        };
        sentence = Some(ui.add(widget).tooltip(details).response());
    });
    sentence
}

#[allow(clippy::too_many_arguments)]
fn row_label(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    fixed_width: Option<f32>,
    fix_box_width: bool,
    focusable_icon: bool,
    info: &mut Option<Response>,
) -> Option<Response> {
    let icon_size = row_mark_size(theme);
    let icon_gap = row_mark_gap(theme);
    match description {
        Some(desc) => {
            let widget = TooltipLabel {
                text: label,
                description: desc,
                text_size: theme.typography.body,
                font_weight: FontWeight::MEDIUM,
                text_color: theme.palette.text,
                fixed_width,
                fix_box_width,
                fill_width: fixed_width.is_none(),
                icon_size,
                icon_color: theme.palette.description_text,
                icon_gap,
                focusable_icon,
                heading: false,
                mark_after_last_line: false,
                icon: Some(info),
            };
            Some(ui.add(widget).tooltip(desc).response())
        }
        None => {
            // The same box and the same width for the text as a label with a description gets
            // (`TooltipLabel`), less the info mark: a row of the column's width, and a width on
            // the text only when it has to wrap. A text that fills a fixed column instead takes
            // no height in the row, is centred as a box of none and is cut away whole.
            let font = Font::ui(theme.typography.body).weight(FontWeight::MEDIUM);
            let wrap_width = label_wrap_width(ui, fixed_width, 0.0, font, label);
            let row = match fixed_width {
                Some(width) if fix_box_width => ui.row().w(width).overflow_hidden(),
                Some(width) => ui.row().max_w(width).overflow_hidden(),
                None => ui.row().w_fill(),
            };
            row.items_center().children(|ui| {
                let mut text = ui
                    .text(label)
                    .text_size(theme.typography.body)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.palette.text);
                if let Some(width) = wrap_width {
                    text = text.w(width);
                }
                drop(text);
            });
            None
        }
    }
}

/// What a setting shows under its control while its change waits for the app to start again.
///
/// `badge` says that a restart is needed and `button` offers it. Nothing restarts by itself:
/// the caller acts on the returned button's response. Place it in the row's control, under
/// the control itself. `description` is the row's description, which the button carries as the
/// row's other controls do ([`RowDescription`]); `None` outside a row.
pub fn restart_offer(ui: &mut Ui<'_>, theme: &SegalTheme, badge: &str, button: &str, description: Option<&str>) -> Response {
    let mut response = None;
    ui.column().w_fill().items_start().gap(theme.spacing.xsmall).children(|ui| {
        status_readout(ui, theme, ReadoutTone::Warning, badge);
        response = Some(ui.button(button).small().row_description(description).response());
    });
    response.expect("the column's children run once")
}

/// Unified loading placeholder for screens waiting on initial data, a list, a probe, or a
/// connection check: draws the standard rotating arc (`ItemMark::Starting`) beside the status
/// text with `Role::Status`.
///
/// When `reserve_rows > 0`, reserves vertical space matching that many list rows so sections below
/// stay stable when the loaded items arrive.
pub fn loading_readout(ui: &mut Ui<'_>, theme: &SegalTheme, text: &str, reserve_rows: usize) {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let size = theme.typography.readout;
    let mark_side = (size + 1.0).round();
    let line_h = (size * READOUT_LINE).round();
    let turn = crate::state_mark::mark_turn(ui, theme, crate::state_mark::ItemMark::Starting);
    let colors = *theme;
    let min_h = if reserve_rows > 0 {
        (reserve_rows as f32 * ROW_MIN_HEIGHT_AT_100 * scale).round()
    } else {
        0.0
    };
    let mut outer = ui.column().w_fill().py(2.0);
    if min_h > 0.0 {
        outer = outer.min_h(min_h);
    }
    outer.children(|ui| {
        ui.row().w_fill().gap(theme.spacing.xsmall + 2.0).items_start().children(|ui| {
            ui.row().h(line_h).items_center().children(|ui| {
                ui.canvas(mark_side, mark_side).pointer_events_none().paint(move |painter| {
                    crate::state_mark::paint_item_mark(
                        painter,
                        &colors,
                        crate::state_mark::ItemMark::Starting,
                        (0.0, 0.0),
                        mark_side,
                        turn,
                    );
                });
            });
            ui.text(text)
                .w_fill()
                .aria_role(Role::Status)
                .aria_label(text)
                .text_size(size)
                .text_color(theme.palette.secondary_text);
        });
    });
}

/// A state in a line of its own under what it is about: words on the ground they stand on, without
/// a box. A warning and a failure have a triangle before them, so that the color is not alone in
/// telling them from a remark.
///
/// One that comes or goes leaves the keyboard and the typing in the control under it. CPUI knows a
/// container by its place among the containers beside it, and counts widgets apart from them.
pub fn status_readout(ui: &mut Ui<'_>, theme: &SegalTheme, tone: ReadoutTone, text: &str) {
    ui.add(Readout { theme, tone, text });
}

/// How high a line of a readout is for its text.
const READOUT_LINE: f32 = 1.35;

struct Readout<'a> {
    theme: &'a SegalTheme,
    tone: ReadoutTone,
    text: &'a str,
}

impl Widget for Readout<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Self { theme, tone, text } = self;
        let p = theme.palette;
        let (color, alert) = match tone {
            ReadoutTone::Info => (p.secondary_text, false),
            ReadoutTone::Active => (p.state_active, false),
            ReadoutTone::Warning => (p.state_warning, true),
            ReadoutTone::Failed => (p.state_failed, true),
        };
        let size = theme.typography.readout;
        let mut words = None;
        ui.row().w_fill().py(2.0).gap(theme.spacing.xsmall + 2.0).items_start().children(|ui| {
            if alert {
                // As high as a line, so that it stands beside the first one of words that wrap.
                ui.row().h((size * READOUT_LINE).round()).items_center().children(|ui| {
                    ui.icon(IconName::Warning).size(size + 1.0).text_color(color);
                });
            }
            words = Some(ui.text(text).w_fill().aria_role(Role::Status).aria_label(text).text_size(size).text_color(color).response());
        });
        words.expect("the row's children run once")
    }
}

/// The way to the place that puts right what the line above says: its words and an arrow, without
/// a frame. A press opens another place, where a button changes something here. `hint` is its
/// tooltip.
pub fn text_link(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, hint: Option<&str>) -> Response {
    text_link_if(ui, theme, words, hint, true)
}

/// As [`text_link`], and dimmed while it is not `enabled`.
pub fn text_link_if(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, hint: Option<&str>, enabled: bool) -> Response {
    let quiet = Theme { accent: theme.palette.secondary_text, accent_hover: theme.palette.text, ..ui.theme() };
    ui.with_theme(quiet, |ui| {
        let link = ui.button(words).small().link().icon_end(IconName::ChevronRight).disabled(!enabled);
        match hint {
            Some(hint) => link.tooltip(hint).aria_description(hint).response(),
            None => link.response(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct LayoutHarness {
        theme: SegalTheme,
        checked: bool,
    }

    impl App for LayoutHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().fill().p(16.0).gap(12.0).children(|ui| {
                section_header(ui, &self.theme, "見出し", Some("補足説明"));
                setting_group(ui, &self.theme, "グループ", |ui| {
                    setting_row(ui, &self.theme, "スイッチ項目", Some("説明文"), |ui| {
                        ui.switch(&mut self.checked, "オン").row_description(Some("説明文"));
                    });
                });
                status_readout(ui, &self.theme, ReadoutTone::Active, "設定を読み込みました");
            });
        }
    }

    #[test]
    fn components_render_at_wide_and_narrow_widths() {
        let theme = SegalTheme::lilac();
        for width in [860.0_f32, 480.0_f32] {
            let mut target = Offscreen::new(width, 400.0, 1.0).expect("offscreen");
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut app = LayoutHarness {
                theme,
                checked: true,
            };
            let out = ctx.frame(&mut target, &mut app);
            assert!(out.drawn);
            for (role, name) in [(Role::Heading, "見出し"), (Role::Heading, "グループ"), (Role::Status, "設定を読み込みました")] {
                assert!(ctx.accessibility().nodes.iter().any(|(_, node)| node.role() == role && node.label() == Some(name)), "{role:?}: {name}");
            }
            let snap = target.snapshot();
            assert_eq!(snap.width, width as u32);
            assert_eq!(snap.height, 400);
        }
    }

    #[test]
    fn a_rows_control_keeps_the_keyboard_where_the_row_stacks_and_back() {
        struct Row {
            kind: Option<TrailingControl>,
            take_keyboard: bool,
        }

        impl App for Row {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let theme = SegalTheme::lilac();
                let take = std::mem::take(&mut self.take_keyboard);
                let control = |ui: &mut Ui<'_>| {
                    let button = ui.button("変更").response();
                    if take {
                        ui.focus(&button);
                    }
                    button.focused()
                };
                ui.column().fill().children(|ui| match self.kind {
                    Some(kind) => {
                        setting_row_trailing(ui, &theme, "項目", Some("説明"), kind, control, |_| {});
                    }
                    None => setting_row_with_focus(ui, &theme, "項目", Some("説明"), control),
                });
            }
        }

        for kind in [None, Some(TrailingControl::Button), Some(TrailingControl::Switch)] {
            let mut row = Row { kind, take_keyboard: true };
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
            ctx.set_window_focused(true);
            let mut tops = Vec::new();
            for width in [900.0_f32, 200.0, 900.0] {
                let mut target = Offscreen::new(width, 300.0, 1.0).expect("offscreen");
                for _ in 0..3 {
                    let _ = ctx.frame(&mut target, &mut row);
                }
                let tree = ctx.accessibility();
                let (id, node) = tree.nodes.iter().find(|(_, node)| node.label() == Some("変更")).expect("the button");
                assert_eq!(*id, tree.focus, "{kind:?} at {width}");
                tops.push(node.bounds().expect("its place").y0);
            }
            assert!(tops[1] > tops[0] && tops[2] == tops[0], "{kind:?} stacks in the narrow window: {tops:?}");
        }
    }

    #[test]
    fn a_readout_that_comes_or_goes_above_a_field_leaves_the_typing_in_it() {
        struct Key {
            said: Vec<&'static str>,
            typed: String,
            take_keyboard: bool,
        }

        impl App for Key {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let theme = SegalTheme::lilac();
                setting_group(ui, &theme, "API", |ui| {
                    for words in &self.said {
                        status_readout(ui, &theme, ReadoutTone::Failed, words);
                    }
                    setting_row_with_focus(ui, &theme, "キー", Some("説明"), |ui| {
                        let field = ui.text_input(&mut self.typed).response();
                        if std::mem::take(&mut self.take_keyboard) {
                            ui.focus(&field);
                        }
                        field.focused()
                    });
                });
            }
        }

        let mut app = Key { said: Vec::new(), typed: String::new(), take_keyboard: true };
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(900.0, 300.0, 1.0).expect("offscreen");
        for (said, typed) in [(vec![], "sk"), (vec!["失敗しました"], "-1"), (vec!["失敗しました", "再試行中"], "2"), (vec!["再試行中"], "3"), (vec![], "4")] {
            app.said = said;
            let _ = ctx.frame(&mut target, &mut app);
            ctx.input.text.push_str(typed);
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.typed, "sk-1234");
    }

    #[test]
    fn a_rows_words_go_with_the_wheel_and_come_back_with_the_keyboard() {
        use cpui::Key;

        struct Rows;
        impl App for Rows {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let theme = SegalTheme::lilac();
                ui.scroll().fill().children(|ui| {
                    ui.column().w_fill().children(|ui| for name in ["一", "二", "三", "四", "五", "六"] {
                        setting_row_with_focus(ui, &theme, name, Some("説明"), |ui| ui.button(name).response().focused());
                    });
                });
            }
        }

        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(900.0, 200.0, 1.0).expect("offscreen");
        let mut frame = |ctx: &mut Context| {
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut Rows);
            }
            ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Tooltip)
        };
        assert!(!frame(&mut ctx));
        ctx.input.push_key(Key::Tab);
        assert!(frame(&mut ctx), "the keyboard is on the row");
        ctx.input.pointer = Some((450.0, 100.0));
        ctx.input.scroll = 40.0;
        assert!(!frame(&mut ctx), "the words would cover the page that moves");
        assert!(!frame(&mut ctx), "and they stay away");
        ctx.input.push_key(Key::Tab);
        assert!(frame(&mut ctx), "the next row has the keyboard");
    }

    #[test]
    fn the_window_decides_whether_a_row_stacks_and_the_row_whether_two_columns_fit() {
        let theme = SegalTheme::lilac();
        // Beside a 208 px rail in the default window, a row has some 600 px: two columns.
        assert_eq!(row_label_width(870.0, 606.0, &theme), Some(291.0));
        // The same row in a window under the breakpoint stacks.
        assert_eq!(row_label_width(699.0, 606.0, &theme), None);
        // A wide window does not help a row too narrow for a label and a usable control.
        assert_eq!(row_label_width(1280.0, 480.0, &theme), None);
        // At a larger UI size the columns need more room.
        let large = SegalTheme::lilac().with_ui_scaling(200);
        assert_eq!(row_label_width(1280.0, 900.0, &large), None);
        assert!(row_label_width(1280.0, 1000.0, &large).is_some());
        // A row as wide as its window is judged as before.
        assert_eq!(row_label_width(860.0, 802.0, &theme), setting_row_label_width(802.0, &theme));
    }

    #[test]
    fn setting_row_label_width_scales_and_stacks_cleanly() {
        let normal = SegalTheme::lilac();
        assert_eq!(setting_row_label_width(480.0, &normal), None);
        assert_eq!(setting_row_label_width(699.0, &normal), None);
        // 860 logical px window (1077 physical px at 125% DPI) has ~802 px inside the group card.
        // The label takes what the control column leaves of a settings page's 800 px.
        let beside_the_control = 800.0 - normal.spacing.medium - CONTROL_COLUMN_WIDTH_AT_100;
        assert_eq!(setting_row_label_width(802.0, &normal), Some(beside_the_control));
        // A wider row gives it a share of the width and not all of it: the width is the last
        // frame's, and a label that took every pixel of it could widen the page on every frame.
        assert_eq!(setting_row_label_width(1400.0, &normal), Some((1400.0 * LABEL_WIDTH_RATIO).round()));
        // At a small UI size the words are cut no smaller than they are readable, and the
        // control column keeps the room for them.
        let small = SegalTheme::lilac().with_ui_scaling(40);
        let label = setting_row_label_width(701.0, &small).expect("two columns");
        assert!(label < 0.5 * 701.0, "{label}");
        // High UI scaling on a compact window stacks rather than crushing label/control.
        let high_scale = SegalTheme::lilac().with_ui_scaling(150);
        assert_eq!(setting_row_label_width(720.0, &high_scale), None);
        assert!(setting_row_label_width(1280.0, &high_scale).is_some());
        // Trailing switch rows stay two-column on narrow windows where label + switch comfortably
        // fit, and stack only when width is genuinely too tight.
        assert_eq!(trailing_row_label_width(640.0, 520.0, TrailingControl::Switch, &normal), Some(448.0));
        assert_eq!(trailing_row_label_width(400.0, 200.0, TrailingControl::Switch, &normal), None);
        // Content max width scales proportionally with UI scaling.
        assert_eq!(setting_content_max_width(&normal), 800.0);
        assert_eq!(setting_content_max_width(&high_scale), 1200.0);
    }

    #[test]
    fn descriptions_render_in_tooltips_not_inline() {
        use cpui::Key;
        use cpui::accesskit::Role;
        use std::time::{Duration, Instant};

        const HEADER_SUBTITLE: &str = "既存コアの設定をプロセス内で直接読み書きします";
        const ROW1_DESC: &str =
            "起動時に列挙した ONNX Runtime デバイス（SELECTED_TRANSLATION_COMPUTE_DEVICE）";
        const ROW2_DESC: &str = "選択中デバイスが対応する計算精度（SELECTED_TRANSLATION_COMPUTE_TYPE）";

        struct TooltipHarness {
            theme: SegalTheme,
            dev: String,
            compute: String,
            dev_opts: Vec<(String, String)>,
            compute_opts: Vec<(String, String)>,
            header_rect: cpui::Rect,
            row1_rect: cpui::Rect,
            row2_rect: cpui::Rect,
        }

        impl App for TooltipHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    let (_, h) = ui.column().w_fill().children_with_response(|ui| {
                        section_header(ui, &self.theme, "ASTAROT 設定（CPUI 基盤）", Some(HEADER_SUBTITLE));
                    });
                    self.header_rect = h.rect();
                    setting_group(ui, &self.theme, "翻訳・日本語入力", |ui| {
                        let (_, r1) = ui.column().w_fill().children_with_response(|ui| {
                            setting_row_with_focus(
                                ui,
                                &self.theme,
                                "翻訳演算デバイス",
                                Some(ROW1_DESC),
                                |ui| {
                                    ui.select(&mut self.dev, &self.dev_opts)
                                        .w_fill()
                                        .aria_label("翻訳演算デバイス")
                                        .row_description(Some(ROW1_DESC))
                                        .response()
                                        .focused()
                                },
                            );
                        });
                        self.row1_rect = r1.rect();
                        let (_, r2) = ui.column().w_fill().children_with_response(|ui| {
                            setting_row_with_focus(
                                ui,
                                &self.theme,
                                "計算精度",
                                Some(ROW2_DESC),
                                |ui| {
                                    ui.select(&mut self.compute, &self.compute_opts)
                                        .w_fill()
                                        .aria_label("計算精度")
                                        .row_description(Some(ROW2_DESC))
                                        .response()
                                        .focused()
                                },
                            );
                        });
                        self.row2_rect = r2.rect();
                    });
                });
            }
        }

        let tooltip_text = |ctx: &mut Context| -> Option<String> {
            let nodes = ctx.accessibility().nodes;
            let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip)?;
            if let Some(val) = tip.value() {
                return Some(val.to_owned());
            }
            nodes
                .iter()
                .filter(|(id, _)| tip.children().contains(id))
                .filter_map(|(_, n)| n.value())
                .next()
                .map(str::to_owned)
        };
        let has_inline_text = |ctx: &mut Context, needle: &str| -> bool {
            ctx.accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Label && n.value() == Some(needle))
        };
        // The description the control with the keyboard focus carries.
        let focused_description = |ctx: &mut Context| -> Option<String> {
            let tree = ctx.accessibility();
            let focus = tree.focus;
            tree.nodes.into_iter().find(|(id, _)| *id == focus).and_then(|(_, n)| n.description().map(str::to_owned))
        };
        let has_accessible_description = |ctx: &mut Context, needle: &str| -> bool {
            ctx.accessibility().nodes.iter().any(|(_, n)| {
                n.role() != Role::Tooltip
                    && (n.label().is_some_and(|l| l.contains(needle))
                        || n.description().is_some_and(|d| d.contains(needle)))
            })
        };

        let theme = SegalTheme::lilac();
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        let mut target = Offscreen::with_fonts(860.0, 400.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = TooltipHarness {
            theme,
            dev: "cpu:0".to_string(),
            compute: "int8".to_string(),
            dev_opts: vec![("cpu:0".to_string(), "cpu (cpu:0)".to_string())],
            compute_opts: vec![("int8".to_string(), "int8".to_string())],
            header_rect: cpui::Rect::default(),
            row1_rect: cpui::Rect::default(),
            row2_rect: cpui::Rect::default(),
        };

        let t0 = Instant::now();
        let frame_at = |ctx: &mut Context, target: &mut Offscreen, app: &mut TooltipHarness, ms: u64| {
            ctx.input.time = Some(t0 + Duration::from_millis(ms));
            ctx.frame(target, app)
        };
        let _ = frame_at(&mut ctx, &mut target, &mut app, 0);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 16);

        // Before hover/focus: descriptions are NOT rendered inline and no tooltip popup is open,
        // yet assistive technology can still read every description, as an accessible description.
        assert!(!has_inline_text(&mut ctx, HEADER_SUBTITLE));
        assert!(!has_inline_text(&mut ctx, ROW1_DESC));
        assert!(!has_inline_text(&mut ctx, ROW2_DESC));
        assert_eq!(tooltip_text(&mut ctx), None);
        assert!(has_accessible_description(&mut ctx, HEADER_SUBTITLE));
        assert!(has_accessible_description(&mut ctx, ROW1_DESC));
        assert!(has_accessible_description(&mut ctx, ROW2_DESC));
        // A row's description is told by its control alone (cpui#336): the row's mark is not
        // read, as the Tauri app's is not.
        for (name, desc) in [("翻訳演算デバイス", ROW1_DESC), ("計算精度", ROW2_DESC)] {
            let nodes = ctx.accessibility().nodes;
            let told: Vec<(Role, Option<&str>)> = nodes.iter().filter(|(_, n)| n.description() == Some(desc)).map(|(_, n)| (n.role(), n.label())).collect();
            assert_eq!(told, [(Role::ComboBox, Some(name))], "{name}");
        }
        // The heading's mark is named by the heading and tells the subtitle as its description.
        let mark = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("ASTAROT 設定（CPUI 基盤）"));
        assert_eq!(mark.and_then(|(_, n)| n.description().map(str::to_owned)).as_deref(), Some(HEADER_SUBTITLE));

        // Keyboard focus: Tab 1 focuses section_header's info mark -> shows header subtitle tooltip.
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 24);
        assert_eq!(
            tooltip_text(&mut ctx).as_deref(),
            Some(HEADER_SUBTITLE),
            "focusing section_header info mark should reveal subtitle tooltip"
        );
        // It is CPUI's tooltip, on the mark itself: one bubble, whose words are its text.
        let tips: Vec<_> = ctx.accessibility().nodes.into_iter().filter(|(_, n)| n.role() == Role::Tooltip).collect();
        assert_eq!(tips.len(), 1);
        assert_eq!(tips[0].1.value(), None, "Segal's own bubble carries its words as the value");
        // Escape closes it; once the keyboard has left the mark and come back, it opens again.
        ctx.input.push_key(Key::Escape);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 25);
        assert_eq!(tooltip_text(&mut ctx), None, "Escape closes the mark's tooltip");
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 26);
        ctx.input.shift = true;
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 27);
        ctx.input.shift = false;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 28);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(HEADER_SUBTITLE), "back on the mark, it opens again");

        // Tab 2 focuses row 1's Select control -> shows row 1 description tooltip constrained
        // to the label column so it never overlaps the adjacent Select dropdown menu.
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 32);
        assert_eq!(
            tooltip_text(&mut ctx).as_deref(),
            Some(ROW1_DESC),
            "focusing row 1 control should reveal row 1 tooltip"
        );
        // A screen reader says the same words about the control as the bubble shows.
        assert_eq!(focused_description(&mut ctx).as_deref(), Some(ROW1_DESC));
        {
            let tree = ctx.accessibility();
            let tip_bounds = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Tooltip)
                .and_then(|(_, n)| n.bounds())
                .expect("focus tooltip bounds");
            let select_bounds = tree
                .nodes
                .iter()
                .find(|(_, n)| {
                    n.role() == Role::ComboBox
                        && n.label().is_some_and(|l| l.contains("翻訳演算デバイス"))
                })
                .and_then(|(_, n)| n.bounds())
                .expect("row 1 select bounds");
            assert!(
                tip_bounds.x1 <= select_bounds.x0 - theme.spacing.medium as f64 + 1.0,
                "focus tooltip must stay within label column and not overlap Select: tip={tip_bounds:?}, select={select_bounds:?}"
            );
        }

        // Tab 3 focuses row 2's Select control -> switches to row 2 description tooltip.
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 40);
        assert_eq!(
            tooltip_text(&mut ctx).as_deref(),
            Some(ROW2_DESC),
            "focusing row 2 control should reveal row 2 tooltip"
        );
        assert_eq!(focused_description(&mut ctx).as_deref(), Some(ROW2_DESC));

        // Reset focus by clicking neutral background, then verify pointer hover path still works.
        ctx.input.pointer = Some((4.0, 4.0));
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 48);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 56);
        ctx.input.released = false;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 64);
        assert_eq!(tooltip_text(&mut ctx), None);

        // Hover row 1's label: stays hidden before TOOLTIP_DELAY, then shows exact description.
        // CPUI shows the next tooltip at once for a while after one was shown, as for the info
        // mark above: that while is over first.
        ctx.input.pointer = Some((app.row1_rect.x + 24.0, app.row1_rect.y + app.row1_rect.h * 0.5));
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1080);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1096);
        assert_eq!(tooltip_text(&mut ctx), None, "tooltip should wait for hover delay");

        let _ = frame_at(&mut ctx, &mut target, &mut app, 1300);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(ROW1_DESC));

        // Moving to row 2 within the warm window switches immediately to row 2's description.
        ctx.input.pointer = Some((app.row2_rect.x + 24.0, app.row2_rect.y + app.row2_rect.h * 0.5));
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1316);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1332);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(ROW2_DESC));

        // Hovering section_header shows its subtitle in a tooltip.
        ctx.input.pointer = Some((
            app.header_rect.x + 24.0,
            app.header_rect.y + app.header_rect.h * 0.5,
        ));
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1348);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1364);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(HEADER_SUBTITLE));
    }

    /// A row with a lead keeps its sentence on screen under its name, and its details are the hint
    /// after that sentence: they open under it, or above it in the stacked layout, while the switch
    /// has the keyboard. The switch is described by the sentence, then the details, and the mark
    /// is not read (`DESIGN.md`: what leaves the PC).
    #[test]
    fn a_row_with_a_lead_keeps_its_sentence_on_screen_and_opens_its_details_after_it() {
        use cpui::Key;
        use cpui::accesskit::Role;
        use std::time::{Duration, Instant};

        const NAME: &str = "利用状況を送信する";
        const LEAD: &str = "起動したことと、起きたエラーの種類（エラーコード）を開発者へ送ります。";
        const DETAILS: &str = "アプリのバージョン、OSの種類とバージョン、表示言語が付きます。会話の文字や音声は送りません。";

        struct LeadHarness {
            theme: SegalTheme,
            on: bool,
        }

        impl App for LeadHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "利用状況の送信", |ui| {
                        let described = lead_description(LEAD, DETAILS);
                        setting_row_with_lead(ui, &self.theme, NAME, LEAD, DETAILS, |ui| {
                            ui.switch(&mut self.on, "").aria_label(NAME).row_description(Some(&described)).response().focused()
                        });
                    });
                });
            }
        }

        let bounds = |ctx: &Context, role: Role, find: &dyn Fn(&cpui::accesskit::Node) -> bool| {
            ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == role && find(n)).and_then(|(_, n)| n.bounds())
        };
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        for width in [860.0_f32, 480.0] {
            let mut target = Offscreen::with_fonts(width, 400.0, 1.0, &font_set).expect("offscreen");
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut app = LeadHarness { theme, on: false };
            let t0 = Instant::now();
            let mut ms = 0;
            let mut frames = |ctx: &mut Context, target: &mut Offscreen, app: &mut LeadHarness, count: u64| {
                for _ in 0..count {
                    ms += 16;
                    ctx.input.time = Some(t0 + Duration::from_millis(ms));
                    let _ = ctx.frame(target, app);
                }
            };
            frames(&mut ctx, &mut target, &mut app, 2);
            // Under the breakpoint the switch goes under the sentence.
            let stacked = width < NARROW_BREAKPOINT;

            // The sentence is on screen under the name; the details are not.
            let name = bounds(&ctx, Role::Label, &|n| n.value() == Some(NAME)).expect("the name");
            let sentence = bounds(&ctx, Role::Label, &|n| n.value() == Some(LEAD)).expect("the sentence stays on screen");
            assert!(sentence.y0 >= name.y1 - 0.5, "{width}: the sentence is under the name: {sentence:?} {name:?}");
            assert!(bounds(&ctx, Role::Label, &|n| n.value() == Some(DETAILS)).is_none(), "{width}: the details are a hint");
            // The switch alone tells them, after the sentence: the mark is not read.
            let tree = ctx.accessibility();
            let told: Vec<(Role, Option<&str>)> = tree.nodes.iter().filter(|(_, n)| n.description().is_some_and(|d| d.contains(DETAILS))).map(|(_, n)| (n.role(), n.description())).collect();
            let described = lead_description(LEAD, DETAILS);
            assert_eq!(told, [(Role::Switch, Some(described.as_str()))], "{width}");
            assert!(tree.nodes.iter().all(|(_, n)| n.role() != Role::Note), "{width}: the mark is not read");

            // The switch's keyboard focus opens the details after the sentence: under it, beside
            // the switch, or above it where the switch is under it.
            ctx.input.push_key(Key::Tab);
            frames(&mut ctx, &mut target, &mut app, 2);
            let tree = ctx.accessibility();
            let (_, tip) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Tooltip).expect("the bubble opens with the keyboard");
            assert_eq!(tip.value(), Some(DETAILS), "{width}");
            let bubble = tip.bounds().expect("the bubble's bounds");
            let switch = bounds(&ctx, Role::Switch, &|n| n.label() == Some(NAME)).expect("the switch");
            if stacked {
                assert!(bubble.y1 <= sentence.y0 + 0.5, "{width}: above the sentence: {bubble:?} {sentence:?}");
                assert!(bubble.y1 <= switch.y0, "{width}: it does not cover the switch: {bubble:?} {switch:?}");
            } else {
                assert!(bubble.y0 >= sentence.y1 - 0.5, "{width}: under the sentence: {bubble:?} {sentence:?}");
                assert!(bubble.x1 <= switch.x0, "{width}: within the name's column: {bubble:?} {switch:?}");
            }

            // The pointer resting on the sentence opens the details under it.
            ctx.input.push_key(Key::Escape);
            ctx.input.pointer = Some((4.0, 4.0));
            ctx.input.pressed = true;
            ctx.input.down = true;
            frames(&mut ctx, &mut target, &mut app, 1);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            frames(&mut ctx, &mut target, &mut app, 1);
            ctx.input.released = false;
            frames(&mut ctx, &mut target, &mut app, 60);
            assert!(ctx.accessibility().nodes.iter().all(|(_, n)| n.role() != Role::Tooltip), "{width}: closed");
            ctx.input.pointer = Some((((sentence.x0 + sentence.x1) / 2.0) as f32, ((sentence.y0 + sentence.y1) / 2.0) as f32));
            frames(&mut ctx, &mut target, &mut app, 20);
            let tree = ctx.accessibility();
            let (_, tip) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Tooltip).expect("the pointer on the sentence opens the bubble");
            let words = tip.value().map(str::to_owned).or_else(|| {
                tree.nodes.iter().filter(|(id, _)| tip.children().contains(id)).find_map(|(_, n)| n.value()).map(str::to_owned)
            });
            assert_eq!(words.as_deref(), Some(DETAILS), "{width}");
            assert!(tip.bounds().expect("bounds").y0 >= sentence.y1 - 0.5, "{width}: under the sentence");

            // A click leaves the focus on the switch without the bubble, which would cover the
            // rows under it.
            ctx.input.pointer = Some((((switch.x0 + switch.x1) / 2.0) as f32, ((switch.y0 + switch.y1) / 2.0) as f32));
            (ctx.input.pressed, ctx.input.down) = (true, true);
            frames(&mut ctx, &mut target, &mut app, 1);
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
            frames(&mut ctx, &mut target, &mut app, 1);
            ctx.input.released = false;
            frames(&mut ctx, &mut target, &mut app, 60);
            let tree = ctx.accessibility();
            let (_, focused) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).expect("the focused node");
            assert_eq!(focused.role(), Role::Switch, "{width}: the click gives the switch the focus");
            assert!(tree.nodes.iter().all(|(_, n)| n.role() != Role::Tooltip), "{width}: a click does not open the bubble");
        }
    }

    /// A row without a description draws its label as a row with one does, in both layouts
    /// (the settings screen's "always on top" and "clear the message box" rows are such rows).
    #[test]
    fn a_row_without_a_description_draws_its_label_in_both_layouts() {
        use cpui::accesskit::Role;

        const WITH_DESCRIPTION: &str = "再送信ボタンを表示";
        const PLAIN: &str = "常に手前に表示";
        // Include Latin words so the label also exceeds the column without Japanese OS fonts.
        const PLAIN_LONG: &str = "送信後にメッセージ欄をクリア（とても長い項目名でも切れずに折り返して全部が読めること） Clear the message box after sending the message to VRChat";

        struct RowsHarness {
            theme: SegalTheme,
            values: [bool; 3],
            natural_width: f32,
            row_available: f32,
            row_rects: [Rect; 3],
        }

        impl App for RowsHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "表示", |ui| {
                        self.row_available = ui.available_width();
                        let font = Font::ui(self.theme.typography.body).weight(FontWeight::MEDIUM);
                        self.natural_width = ui.font_system().measure(font, PLAIN_LONG);
                        let rows = [(WITH_DESCRIPTION, Some("説明")), (PLAIN, None), (PLAIN_LONG, None)];
                        for (index, (label, description)) in rows.into_iter().enumerate() {
                            let value = &mut self.values[index];
                            let (_, row) = ui.column().w_fill().children_with_response(|ui| {
                                setting_row_with_focus(ui, &self.theme, label, description, |ui| {
                                    ui.switch(value, "").aria_label(label).response().focused()
                                });
                            });
                            self.row_rects[index] = row.rect();
                        }
                    });
                });
            }
        }

        let font_set = crate::FontConfig::default().to_cpui_font_set();
        for &scale in &[100_i64, 150, 200] {
            let theme = SegalTheme::lilac().with_ui_scaling(scale);
            // Stacked, the default window (at 100% and at 125% DPI) and a wide one.
            for &(width, dpi) in &[(600.0_f32, 1.0_f32), (860.0, 1.0), (860.0, 1.25), (1440.0, 1.0)] {
                let mut target = Offscreen::with_fonts(width, 700.0, dpi, &font_set).expect("offscreen");
                let mut ctx = Context::new(theme.to_cpui_theme());
                let mut app = RowsHarness {
                    theme,
                    values: [false, true, true],
                    natural_width: 0.0,
                    row_available: 0.0,
                    row_rects: [Rect::default(); 3],
                };
                let _ = ctx.frame(&mut target, &mut app);
                let out = ctx.frame(&mut target, &mut app);
                assert!(out.drawn);
                let at = format!("width={width} dpi={dpi} scale={scale}");

                let label_width = row_label_width(width, app.row_available, &theme);
                let bounds_of = |ctx: &mut Context, label: &str| {
                    ctx.accessibility()
                        .nodes
                        .iter()
                        .find(|(_, n)| n.role() == Role::Label && n.value() == Some(label))
                        .and_then(|(_, n)| n.bounds())
                        .unwrap_or_else(|| panic!("no label text for {label:?} at {at}"))
                };
                let snap = target.snapshot();
                let s = theme.palette.surface;
                let surface =
                    [(s.r * 255.0).round() as u8, (s.g * 255.0).round() as u8, (s.b * 255.0).round() as u8];
                // Whether anything but the group's ground is drawn in the rectangle (logical px).
                let inked = |x0: f64, y0: f64, x1: f64, y1: f64| -> bool {
                    let px = |v: f64| (v * f64::from(dpi)).round().max(0.0) as u32;
                    let (x0, x1) = (px(x0), px(x1).min(snap.width));
                    let (y0, y1) = (px(y0), px(y1).min(snap.height));
                    (y0..y1).any(|y| {
                        (x0..x1).any(|x| {
                            let argb = snap.pixels[(y * snap.width + x) as usize];
                            let rgb = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8];
                            rgb.iter().zip(surface).any(|(c, s)| c.abs_diff(s) > 24)
                        })
                    })
                };

                for (index, label) in [WITH_DESCRIPTION, PLAIN, PLAIN_LONG].into_iter().enumerate() {
                    let bounds = bounds_of(&mut ctx, label);
                    let row = app.row_rects[index];
                    let (row_top, row_bottom) = (f64::from(row.y), f64::from(row.y + row.h));
                    assert!(
                        bounds.x1 - bounds.x0 >= f64::from(theme.typography.body)
                            && bounds.y1 - bounds.y0 >= f64::from(theme.typography.body),
                        "label {label:?} has no room at {at}: {bounds:?}"
                    );
                    assert!(
                        bounds.y0 >= row_top - 1.0 && bounds.y1 <= row_bottom + 1.0,
                        "label {label:?} lies outside its row at {at}: {bounds:?}, row={row:?}"
                    );
                    let column_right = match label_width {
                        Some(w) => f64::from(row.x + w),
                        None => f64::from(row.x + row.w),
                    };
                    assert!(
                        bounds.x0 >= f64::from(row.x) - 1.0 && bounds.x1 <= column_right + 1.0,
                        "label {label:?} lies outside its column at {at}: {bounds:?}, right={column_right}"
                    );
                    assert!(
                        inked(bounds.x0, bounds.y0, bounds.x1, bounds.y1),
                        "label {label:?} is not drawn at {at}: {bounds:?}"
                    );
                }
                // The long name wraps inside its column: it is not cut at the column's edge.
                if let Some(column) = label_width {
                    assert!(app.natural_width > column, "wrap fixture fits on one line at {at}");
                    let long = bounds_of(&mut ctx, PLAIN_LONG);
                    assert!(
                        long.y1 - long.y0 > f64::from(theme.typography.body) * 1.6,
                        "a long label should wrap at {at}: {long:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn long_unbroken_description_never_touches_adjacent_select_control() {
        use cpui::Rect;
        use cpui::accesskit::Role;

        struct ComputeDeviceRowHarness {
            theme: SegalTheme,
            selected: String,
            options: Vec<(String, String)>,
            label: &'static str,
            description: &'static str,
            row_rect: Rect,
            control_rect: Rect,
            natural_width: f32,
            row_available: f32,
        }

        impl App for ComputeDeviceRowHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "翻訳・日本語入力（IME・演算デバイス）", |ui| {
                        self.row_available = ui.available_width();
                        let font = Font::ui(self.theme.typography.body).weight(FontWeight::MEDIUM);
                        self.natural_width = ui.font_system().measure(font, self.label);
                        let (_, r) = ui.column().w_fill().children_with_response(|ui| {
                            setting_row(
                                ui,
                                &self.theme,
                                self.label,
                                Some(self.description),
                                |ui| {
                                    let resp = ui
                                        .select(&mut self.selected, &self.options)
                                        .w_fill()
                                        .response();
                                    self.control_rect = resp.rect();
                                },
                            );
                        });
                        self.row_rect = r.rect();
                    });
                });
            }
        }

        let cases = [
            (
                "翻訳演算デバイス",
                "起動時に列挙した ONNX Runtime デバイス（SELECTED_TRANSLATION_COMPUTE_DEVICE）",
                false,
            ),
            (
                "翻訳演算デバイス（VERY_LONG_UNBROKEN_LABEL_THAT_EXCEEDS_THE_STANDARD_LABEL_WIDTH_OF_A_SETTINGS_PAGE）",
                "非常に長い識別子（VERY_LONG_UNBROKEN_SETTING_KEY_NAME_THAT_EXCEEDS_STANDARD_LABEL_WIDTH）",
                true,
            ),
        ];

        // Cover narrow stacked, breakpoint, default 860 (1077px @ 125% DPI), 1077 logical px, and wide.
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        for &(label, desc, expect_wrap_in_two_col) in &cases {
            for &scale in &[100_i64, 125, 150] {
                let theme = SegalTheme::lilac().with_ui_scaling(scale);
                for &(width, dpi) in &[
                    (480.0_f32, 1.0_f32),
                    (699.0, 1.0),
                    (760.0, 1.0),
                    (860.0, 1.25),
                    (1077.0, 1.0),
                    (1440.0, 1.0),
                ] {
                    let mut target =
                        Offscreen::with_fonts(width, 400.0, dpi, &font_set).expect("offscreen");
                    let mut ctx = Context::new(theme.to_cpui_theme());
                    let mut app = ComputeDeviceRowHarness {
                        theme,
                        selected: "cpu:0".to_string(),
                        options: vec![("cpu:0".to_string(), "cpu (cpu:0)".to_string())],
                        label,
                        description: desc,
                        row_rect: Rect::default(),
                        control_rect: Rect::default(),
                        natural_width: 0.0,
                        row_available: 0.0,
                    };
                    // Two frames so `available_width()` and responses reflect laid-out bounds.
                    let _ = ctx.frame(&mut target, &mut app);
                    let out = ctx.frame(&mut target, &mut app);
                    assert!(out.drawn);

                    let tree = ctx.accessibility();
                    let label_bounds = tree
                        .nodes
                        .iter()
                        .find(|(_, n)| n.role() == Role::Label && n.value() == Some(label))
                        .and_then(|(_, n)| n.bounds())
                        .expect("label text bounds");
                    let icon_bounds = tree
                        .nodes
                        .iter()
                        .find(|(_, n)| n.label() == Some(label) && n.description() == Some(desc))
                        .and_then(|(_, n)| n.bounds())
                        .expect("info icon bounds");

                    let expected_label_w = row_label_width(width, app.row_available, &theme);
                    match expected_label_w {
                        Some(label_w) => {
                            let label_col_right = f64::from(app.row_rect.x + label_w);
                            assert!(
                                label_bounds.x1 <= label_col_right + 1.0,
                                "label text overflowed column at width={width} dpi={dpi} scale={scale}: text_x1={}, col_right={label_col_right}",
                                label_bounds.x1
                            );
                            assert!(
                                icon_bounds.x0 >= label_bounds.x1 - 1.0
                                    && icon_bounds.x1 <= label_col_right + 1.0
                                    && (icon_bounds.x1 - icon_bounds.x0) >= 11.5,
                                "info icon clipped or pushed outside label column at width={width} dpi={dpi} scale={scale}: icon={icon_bounds:?}, text_x1={}, col_right={label_col_right}",
                                label_bounds.x1
                            );
                            if expect_wrap_in_two_col {
                                assert!(app.natural_width > label_w, "device label fits at {width} scale={scale}");
                                assert!(
                                    (label_bounds.y1 - label_bounds.y0) > f64::from(theme.typography.body) * 1.6,
                                    "long label should wrap onto multiple lines instead of clipping horizontally at width={width} scale={scale}: height={}",
                                    label_bounds.y1 - label_bounds.y0
                                );
                            }

                            let expected_control_x =
                                app.row_rect.x + label_w + theme.spacing.medium;
                            assert!(
                                app.control_rect.x + 0.5 >= expected_control_x,
                                "control overlapped label gap at width={width} dpi={dpi} scale={scale}: control_x={}, expected>={expected_control_x}",
                                app.control_rect.x
                            );
                            assert!(
                                app.control_rect.w >= (MIN_CONTROL_WIDTH_AT_100 * (scale as f32 / 100.0)).round() - 1.0,
                                "control too narrow at width={width} dpi={dpi} scale={scale}: control_w={}",
                                app.control_rect.w
                            );
                            // Pixel-level check: the inner strip of the gap between the label
                            // column and the ComboBox must stay pure surface color (no glyph bleed).
                            let snap = target.snapshot();
                            let s = theme.palette.surface;
                            let surface = [
                                (s.r * 255.0).round() as u8,
                                (s.g * 255.0).round() as u8,
                                (s.b * 255.0).round() as u8,
                            ];
                            let gap_x0 = ((app.row_rect.x + label_w + 2.0) * dpi).ceil() as u32;
                            let gap_x1 = ((app.control_rect.x - 2.0) * dpi).floor() as u32;
                            let y0 = (app.row_rect.y * dpi).ceil() as u32;
                            let y1 = ((app.row_rect.y + app.row_rect.h) * dpi)
                                .floor()
                                .min(snap.height as f32) as u32;
                            assert!(
                                gap_x1 > gap_x0,
                                "expected positive gap strip at width={width} dpi={dpi} scale={scale}"
                            );
                            for y in y0..y1 {
                                for x in gap_x0..gap_x1 {
                                    let argb = snap.pixels[(y * snap.width + x) as usize];
                                    let r = ((argb >> 16) & 0xff) as u8;
                                    let g = ((argb >> 8) & 0xff) as u8;
                                    let b = (argb & 0xff) as u8;
                                    let diff = r
                                        .abs_diff(surface[0])
                                        .max(g.abs_diff(surface[1]))
                                        .max(b.abs_diff(surface[2]));
                                    assert!(
                                        diff <= 2,
                                        "glyph bled into gap at ({x},{y}) for width={width} dpi={dpi} scale={scale}: rgb=({r},{g},{b}) vs surface={surface:?}"
                                    );
                                }
                            }
                        }
                        None => {
                            // Stacked layout: both label and info icon stay inside row width,
                            // and control fills the row width underneath the label.
                            let row_right = f64::from(app.row_rect.x + app.row_rect.w);
                            assert!(
                                icon_bounds.x1 <= row_right + 1.0,
                                "stacked info icon overflowed row width at width={width} scale={scale}: icon={icon_bounds:?}, row_right={row_right}"
                            );
                            assert!(
                                (app.control_rect.x - app.row_rect.x).abs() <= 1.0,
                                "stacked control should align to row left at width={width} scale={scale}"
                            );
                            assert!(
                                app.control_rect.w >= app.row_rect.w - 2.0,
                                "stacked control should fill row width at width={width} scale={scale}"
                            );
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn toggle_rows_keep_wide_labels_right_aligned_switches_and_stack_when_tight() {
        use cpui::Key;
        use cpui::accesskit::Role;
        use std::time::{Duration, Instant};

        const HEADING: &str = "アバターのパラメーターと連携する";
        const LEAD: &str = "OSCでアバターへ状態を送り、アバターから操作できます。";
        const DETAILS: &str = "アバターにASTAROT用のパラメーターが要ります。";

        struct ToggleHarness {
            theme: SegalTheme,
            on: bool,
            row_rect: Rect,
        }

        impl App for ToggleHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "試せる機能", |ui| {
                        let described = lead_description(LEAD, DETAILS);
                        let (_, row) = ui.column().w_fill().children_with_response(|ui| {
                            setting_toggle_row_with_lead(ui, &self.theme, HEADING, LEAD, DETAILS, |ui| {
                                ui.switch(&mut self.on, "")
                                    .aria_label(HEADING)
                                    .row_description(Some(&described))
                                    .response()
                                    .focused()
                            });
                        });
                        self.row_rect = row.rect();
                    });
                });
            }
        }

        let bounds = |ctx: &Context, role: Role, find: &dyn Fn(&cpui::accesskit::Node) -> bool| {
            ctx.accessibility()
                .nodes
                .into_iter()
                .find(|(_, n)| n.role() == role && find(n))
                .and_then(|(_, n)| n.bounds())
        };
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        for &(width, expect_stacked) in &[(870.0_f32, false), (600.0, false), (280.0, true)] {
            let mut target = Offscreen::with_fonts(width, 400.0, 1.0, &font_set).expect("offscreen");
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut app = ToggleHarness { theme, on: false, row_rect: Rect::default() };
            let t0 = Instant::now();
            for step in 1..=4_u64 {
                ctx.input.time = Some(t0 + Duration::from_millis(step * 16));
                let _ = ctx.frame(&mut target, &mut app);
            }

            let heading = bounds(&ctx, Role::Label, &|n| n.value() == Some(HEADING)).expect("heading");
            let lead = bounds(&ctx, Role::Label, &|n| n.value() == Some(LEAD)).expect("lead");
            let switch = bounds(&ctx, Role::Switch, &|n| n.label() == Some(HEADING)).expect("switch");
            let row_right = f64::from(app.row_rect.x + app.row_rect.w);
            // The box of a switch ends with the gap for the words it does not have here: what is
            // drawn ends where the row does.
            let drawn = switch.x1 - f64::from(SWITCH_LABEL_GAP);
            assert!(drawn <= row_right + 0.5, "{width}: switch overflowed row: {switch:?} vs row_right={row_right}");
            assert!(switch.x1 <= f64::from(width), "{width}: switch overflowed viewport: {switch:?}");
            if !expect_stacked {
                assert!((drawn - row_right).abs() <= 1.0, "{width}: the switch ends short of the row: {switch:?} vs {row_right}");
            }
            if expect_stacked {
                assert!(switch.y0 >= lead.y1 - 0.5, "{width}: switch should stack under lead: {switch:?} {lead:?}");
            } else {
                assert!(
                    heading.y1 - heading.y0 <= f64::from(theme.typography.body) * 1.8,
                    "{width}: heading wrapped unexpectedly: {heading:?}"
                );
                assert!(switch.x0 > heading.x1, "{width}: switch should sit to the right of heading: {switch:?} {heading:?}");
                assert!(switch.x1 >= f64::from(width) - 48.0, "{width}: switch should align to row right: {switch:?}");
            }

            // Keyboard focus opens the details tooltip without covering the switch.
            ctx.input.push_key(Key::Tab);
            for step in 5..=6_u64 {
                ctx.input.time = Some(t0 + Duration::from_millis(step * 16));
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let (_, tip) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Tooltip).expect("focus tooltip");
            assert_eq!(tip.value(), Some(DETAILS), "{width}");
            let bubble = tip.bounds().expect("tooltip bounds");
            if expect_stacked {
                assert!(bubble.y1 <= switch.y0 + 0.5, "{width}: stacked tooltip covers switch: {bubble:?} {switch:?}");
            } else {
                assert!(bubble.x1 <= switch.x0 + 0.5, "{width}: tooltip overlaps switch: {bubble:?} {switch:?}");
            }
        }

        // Below 75% UI scaling, CPUI's unscaled switch must still stay inside the row's right edge.
        for scale in [40_i64, 60, 75, 100, 150] {
            let scaled = SegalTheme::lilac().with_ui_scaling(scale);
            assert!(compact_control_slot_width(&scaled) >= COMPACT_CONTROL_MIN_WIDTH);
            let mut target = Offscreen::with_fonts(870.0, 400.0, 1.0, &font_set).expect("offscreen");
            let mut ctx = Context::new(scaled.to_cpui_theme());
            let mut app = ToggleHarness { theme: scaled, on: false, row_rect: Rect::default() };
            let t0 = Instant::now();
            for step in 1..=4_u64 {
                ctx.input.time = Some(t0 + Duration::from_millis(step * 16));
                let _ = ctx.frame(&mut target, &mut app);
            }
            let switch = bounds(&ctx, Role::Switch, &|n| n.label() == Some(HEADING)).expect("switch");
            let row_right = f64::from(app.row_rect.x + app.row_rect.w);
            assert!(
                switch.x1 - f64::from(SWITCH_LABEL_GAP) <= row_right + 0.5,
                "scale={scale}: switch overflowed row right edge: {switch:?} vs row_right={row_right}"
            );
        }
    }

    #[test]
    fn clicking_anywhere_on_a_switch_row_toggles_once_without_triggering_on_under_or_disabled() {
        use std::time::{Duration, Instant};
        use crate::{SwitchOptions, scaled_switch};

        struct SwitchRowHarness {
            theme: SegalTheme,
            on: bool,
            disabled: bool,
            toggles: usize,
            under_rect: Rect,
            row_rect: Rect,
        }

        impl App for SwitchRowHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(16.0).children(|ui| {
                    let (_, row) = ui.column().w_fill().children_with_response(|ui| {
                        let mut switch_resp = None;
                        let interaction = setting_row_trailing(
                            ui,
                            &self.theme,
                            "Switch label",
                            Some("Tooltip details"),
                            TrailingControl::Switch,
                            |ui| {
                                let resp = scaled_switch(
                                    ui,
                                    &self.theme,
                                    &mut self.on,
                                    "",
                                    SwitchOptions { disabled: self.disabled, name: Some("Switch label"), at_row_end: true, ..SwitchOptions::default() },
                                );
                                let focused = resp.focused();
                                switch_resp = Some(resp);
                                focused
                            },
                            |ui| {
                                let (_, under) = ui.row().w_fill().h(24.0).children_with_response(|ui| {
                                    ui.text("Under note");
                                });
                                self.under_rect = under.rect();
                            },
                        );
                        if let Some(switch) = switch_resp.as_ref()
                            && interaction.apply_to_switch(ui, switch, &mut self.on, self.disabled)
                        {
                            self.toggles += 1;
                        }
                    });
                    self.row_rect = row.rect();
                });
            }
        }

        let font_set = crate::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::lilac();
        let mut target = Offscreen::with_fonts(600.0, 240.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = SwitchRowHarness { theme, on: false, disabled: false, toggles: 0, under_rect: Rect::default(), row_rect: Rect::default() };
        let t0 = Instant::now();
        let mut step = 1_u64;
        let tick = |target: &mut Offscreen, step: &mut u64, ctx: &mut Context, app: &mut SwitchRowHarness| {
            ctx.input.time = Some(t0 + Duration::from_millis(*step * 16));
            *step += 1;
            let _ = ctx.frame(target, app);
        };
        let click = |target: &mut Offscreen, step: &mut u64, ctx: &mut Context, app: &mut SwitchRowHarness, x: f32, y: f32| {
            ctx.input.pointer = Some((x, y));
            ctx.input.pressed = true;
            ctx.input.down = true;
            ctx.input.released = false;
            tick(target, step, ctx, app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            tick(target, step, ctx, app);
            ctx.input.released = false;
            tick(target, step, ctx, app);
        };

        tick(&mut target, &mut step, &mut ctx, &mut app);
        tick(&mut target, &mut step, &mut ctx, &mut app);
        let tree = ctx.accessibility();
        let label_bounds = tree.nodes.iter().find(|(_, n)| n.role() == Role::Label && n.value() == Some("Switch label")).and_then(|(_, n)| n.bounds()).expect("label");
        let switch_bounds = tree.nodes.iter().find(|(_, n)| n.role() == Role::Switch).and_then(|(_, n)| n.bounds()).expect("switch");

        // 1. Clicking the label toggles once.
        click(&mut target, &mut step, &mut ctx, &mut app, ((label_bounds.x0 + label_bounds.x1) * 0.5) as f32, ((label_bounds.y0 + label_bounds.y1) * 0.5) as f32);
        assert!(app.on, "clicking label should turn switch on");
        assert_eq!(app.toggles, 1);

        // 2. Clicking the empty middle space of the row toggles once.
        let mid_x = ((label_bounds.x1 + switch_bounds.x0) * 0.5) as f32;
        let mid_y = ((switch_bounds.y0 + switch_bounds.y1) * 0.5) as f32;
        click(&mut target, &mut step, &mut ctx, &mut app, mid_x, mid_y);
        assert!(!app.on, "clicking empty space on row should turn switch off");
        assert_eq!(app.toggles, 2);

        // 3. Clicking the switch itself toggles once (no double toggle).
        click(&mut target, &mut step, &mut ctx, &mut app, (switch_bounds.x0 + 10.0) as f32, mid_y);
        assert!(app.on, "clicking switch directly should toggle once");
        assert_eq!(app.toggles, 3);

        // 4. Clicking `under` does not toggle.
        let under = app.under_rect;
        click(&mut target, &mut step, &mut ctx, &mut app, under.x + 12.0, under.y + 12.0);
        assert!(app.on, "clicking under content must not toggle switch");
        assert_eq!(app.toggles, 3);

        // 5. Clicking a disabled row does not toggle.
        app.disabled = true;
        tick(&mut target, &mut step, &mut ctx, &mut app);
        click(&mut target, &mut step, &mut ctx, &mut app, mid_x, mid_y);
        assert!(app.on, "clicking disabled switch row must not toggle");
        assert_eq!(app.toggles, 3);
    }
}
