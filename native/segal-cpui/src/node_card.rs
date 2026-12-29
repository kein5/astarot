//! The frame of a node card, and where its ports are.
//!
//! From the top, in the card's own px:
//! - Header ([`CARD_HEADER_HEIGHT`]): a darker band from edge to edge with the icon of the kind of
//!   node, its name and its switch. The name is what the card is taken hold of by.
//! - Ports ([`CARD_PORTS_TOP`], rows of [`PORT_ROW_HEIGHT`]): a filled circle in the color of its type
//!   on the edge of the card, inputs on the left and outputs on the right, and its name beside it.
//! - Settings (only while they are open): a row for each, with its label on the left and its field or
//!   value on the right ([`CardSettingsLayout`]).
//! - Foot ([`CARD_FOOT_HEIGHT`]): the mark of the state, words only when there is something to say,
//!   and in the lower right corner the handle that opens and closes the settings
//!   ([`card_drawer_handle`]). It goes down with the settings and stays in the corner.
//!
//! The height of a closed card depends on its ports alone, never on what the node does.

use crate::SegalTheme;
use crate::state_mark::{ItemMark, paint_mark_in};
use cpui::accesskit::Role;
use cpui::{Color, Corners, CursorIcon, Font, FontWeight, IconName, Key, LineCap, LineJoin, Path, Rect, Response, Sizing, StrokeStyle, Ui};

/// Default logical width of the visual node card body (graph px).
pub const CARD_WIDTH: f32 = 284.0;
/// Extra horizontal padding on each side of the node widget canvas so port circles
/// centered on `x = 0` and `x = CARD_WIDTH` never clip against the widget bounds.
pub const PORT_OVERHANG: f32 = 8.0;
/// Total logical width of the node widget canvas (`CARD_WIDTH + 2 * PORT_OVERHANG`).
pub const CARD_WIDGET_WIDTH: f32 = CARD_WIDTH + PORT_OVERHANG * 2.0;

/// The band with the icon, the name and the switch.
pub const CARD_HEADER_HEIGHT: f32 = 40.0;
/// Where the rows of the ports start.
pub const CARD_PORTS_TOP: f32 = 48.0;
/// Height of a row of ports.
pub const PORT_ROW_HEIGHT: f32 = 26.0;
/// The band at the foot, with the state and the handle of the settings.
pub const CARD_FOOT_HEIGHT: f32 = 32.0;
/// The middle of the mark of the state, and its size.
const STATUS_MARK_X: f32 = 20.5;
const STATUS_MARK_SIZE: f32 = 13.0;
/// Where the words of the state start.
pub const STATUS_TEXT_X: f32 = 34.0;
/// The room of the arrow after words that lead somewhere.
const STATUS_ARROW_WIDTH: f32 = 12.0;

/// Port circle diameter and radius.
pub const PORT_DIAMETER: f32 = 13.0;
pub const PORT_RADIUS: f32 = PORT_DIAMETER * 0.5;
/// The space between the edge of the card and the name of a port.
const PORT_LABEL_INSET: f32 = 14.0;
/// Enlarged radius for compatible target ports while dragging a wire.
pub const PORT_RADIUS_COMPATIBLE: f32 = 9.0;

/// The middle of the icon of the kind of node.
pub const KIND_ICON_AT: (f32, f32) = (24.0, CARD_HEADER_HEIGHT * 0.5);

/// The room of the header's switch (42×24 px). With 4 px around it, it takes the press. The switch
/// itself is drawn smaller in it ([`toggle_track`]).
pub const TOGGLE_W: f32 = 42.0;
pub const TOGGLE_H: f32 = 24.0;
pub const TOGGLE_X: f32 = CARD_WIDTH - 12.0 - TOGGLE_W;
pub const TOGGLE_Y: f32 = (CARD_HEADER_HEIGHT - TOGGLE_H) * 0.5;

/// The place of the name in the header, in card-body coordinates.
pub const TITLE_X: f32 = 44.0;
pub const TITLE_Y: f32 = 4.0;
pub const TITLE_W: f32 = TOGGLE_X - TITLE_X - 8.0;
pub const TITLE_H: f32 = CARD_HEADER_HEIGHT - 2.0 * TITLE_Y;

/// The room that takes a press on the handle of the settings, in the lower right corner. It is
/// larger than the mark, for a graph drawn small, and leaves the edge of the card, which resizes it.
pub const DRAWER_HANDLE_WIDTH: f32 = 56.0;
const DRAWER_HANDLE_END: f32 = 4.0;
/// How long the settings of a card take to open and to close, in seconds.
pub const DRAWER_SECONDS: f32 = crate::tokens::SegalMotion::default_motion().normal;

/// Card outer corner radius.
pub const CARD_RADIUS: f32 = 12.0;

/// Content opacity when a node is stopped or turned off (52%).
pub const INACTIVE_OPACITY: f32 = 0.52;
/// Port opacity for incompatible ports while dragging a wire (25%).
pub const INCOMPATIBLE_PORT_OPACITY: f32 = 0.25;

/// Direction of a node port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortDirection {
    In,
    Out,
}

/// Visual highlight state of a port during pointer or keyboard wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PortVisualState {
    #[default]
    Normal,
    Compatible,
    Incompatible,
    KeyboardTarget,
}

/// Presentation descriptor for a single port row item.
#[derive(Clone, Debug)]
pub struct CardPortSpec<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub color: Color,
    pub state: PortVisualState,
    /// True for multi-input ports so they render with a distinct non-color shape (vertical capsule).
    pub multi: bool,
}

/// What one node card shows.
#[derive(Clone, Debug)]
pub struct CardFrameSpec<'a> {
    pub width: f32,
    pub title: &'a str,
    pub icon_color: Color,
    /// For a kind of node that asks before it is switched on: whether the user has confirmed it. A
    /// shield over the corner of the icon says so.
    pub confirmed: Option<bool>,
    pub toggle_on: bool,
    /// Renders card contents at 52% opacity when the node is stopped or off.
    pub inactive_dimmed: bool,
    pub selected: bool,
    pub multi_selected: bool,
    pub hovered: bool,
    pub focused: bool,
    pub show_detail: bool,
    pub mark: ItemMark,
    /// How far the arc of [`ItemMark::Starting`] has turned ([`crate::mark_turn`]).
    pub turn: f32,
    /// Empty for a quiet state. The caller keeps the full status in its accessible name and tooltip.
    pub status_text: &'a str,
    /// Real live audio level `0.0..=1.0`, if available; `None` hides the 5-bar meter.
    pub level_meter: Option<f32>,
    pub in_ports: &'a [CardPortSpec<'a>],
    pub out_ports: &'a [CardPortSpec<'a>],
    /// The height the settings have now, 0 while they are closed. `None` for a card without any,
    /// which has no handle.
    pub settings: Option<f32>,
}

/// What a setting of an opened card is entered with, which decides the space it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardField {
    /// A switch: beside its label at every text size.
    Switch,
    /// A number between its two steps.
    Number,
    /// A list or a line of text: takes what the label leaves.
    Words,
    /// A value that is only shown here. It has no ground, and a press on it is one on the card.
    Value,
}

/// The rows of settings of an opened card. The rows are drawn by the caller with
/// [`card_setting_row`], so that each field is a control of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardSettingsLayout {
    pub field_height: f32,
    /// The row under the settings, which leads to all of them.
    pub foot_height: f32,
    label_height: f32,
    value_height: f32,
    /// The label sits above its field: large text leaves a field beside it too narrow.
    pub stacked: bool,
}

impl CardSettingsLayout {
    /// Space between the card's edge and a row's label or field.
    pub const INSET: f32 = 14.0;
    /// Space between the last port and the first row.
    pub const TOP_PAD: f32 = 4.0;
    const FIELD: f32 = 28.0;
    const GAP: f32 = 6.0;
    /// A row that only shows a value is as high as one of the ports.
    const VALUE: f32 = 26.0;
    const LABEL_GAP: f32 = 8.0;
    /// The space of a switch: its track, and room around it to press.
    const SWITCH: f32 = 56.0;

    pub fn new(theme: &SegalTheme) -> Self {
        let scale = theme.ui_scaling_percent as f32 / 100.0;
        // Even heights keep centered text off half pixels, as in the theme's own controls.
        let even = |v: f32| (v * 0.5).round() * 2.0;
        let field_height = even((Self::FIELD * scale).max(24.0));
        let stacked = scale >= 1.25;
        let line = (theme.typography.description * 1.5).round();
        let label_height = if stacked { line } else { 0.0 };
        Self { field_height, foot_height: field_height + Self::GAP, label_height, value_height: line.max(Self::VALUE), stacked }
    }

    pub fn row_height(&self, field: CardField) -> f32 {
        let label = if self.above(field) { self.label_height } else { 0.0 };
        label + if field == CardField::Value { self.value_height } else { self.field_height + Self::GAP }
    }

    /// The height the settings `fields` add to a card.
    pub fn height(&self, fields: &[CardField]) -> f32 {
        let rows = fields.iter().map(|field| self.row_height(*field)).sum::<f32>();
        if fields.is_empty() { 0.0 } else { Self::TOP_PAD + rows + self.foot_height }
    }

    /// Whether the label sits above `field`.
    fn above(&self, field: CardField) -> bool {
        self.stacked && field != CardField::Switch
    }

    pub fn row_width(&self, card_width: f32) -> f32 {
        card_width - 2.0 * Self::INSET
    }

    /// The least width of `field`: one of words takes more beside a short label.
    fn field_width(&self, card_width: f32, field: CardField) -> f32 {
        let row = self.row_width(card_width);
        if field == CardField::Switch { Self::SWITCH } else if self.stacked { row } else { (row * 0.58).round() }
    }

    /// The theme for the fields of a card: compact controls that fit [`Self::field_height`], told by
    /// their ground and not by an edge. The list of a field is as wide as the field, so its words are
    /// of the field's size too.
    pub fn field_theme(&self, base: cpui::Theme) -> cpui::Theme {
        cpui::Theme {
            control_height_sm: self.field_height, spacing: base.spacing.min(8.0), font_size: base.font_size_sm,
            surface: base.secondary, border: base.secondary, border_strong: base.muted, ..base
        }
    }
}

/// Interactive hit zone within a card in card-body coordinates (`0..CARD_WIDTH`, `0..card_height`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardHitZone {
    Port { dir: PortDirection, index: usize },
    Toggle,
    Title,
    Body,
}

/// Computes the exact logical height of a card from its input and output port counts.
///
/// Card height depends solely on port row count (`max(in, out).max(1)`), never on runtime state.
pub fn card_height(in_count: usize, out_count: usize) -> f32 {
    let rows = in_count.max(out_count).max(1) as f32;
    CARD_PORTS_TOP + rows * PORT_ROW_HEIGHT + CARD_FOOT_HEIGHT
}

/// Where the settings of a card with these ports start: under the last row of ports.
pub fn card_settings_top(in_count: usize, out_count: usize) -> f32 {
    card_height(in_count, out_count) - CARD_FOOT_HEIGHT
}

/// Returns the port center in **graph coordinates relative to `node.xy`**.
/// Input ports sit on `x = 0.0`, output ports on `x = CARD_WIDTH`.
pub fn port_center_local(dir: PortDirection, index: usize) -> (f32, f32) {
    port_center_at(CARD_WIDTH, dir, index)
}

pub fn port_center_at(width: f32, dir: PortDirection, index: usize) -> (f32, f32) {
    let x = match dir {
        PortDirection::In => 0.0,
        PortDirection::Out => width,
    };
    let y = CARD_PORTS_TOP + (index as f32) * PORT_ROW_HEIGHT + PORT_ROW_HEIGHT * 0.5;
    (x, y)
}

/// Returns the port center in **widget canvas coordinates** (shifted by `PORT_OVERHANG`).
pub fn port_center_widget(dir: PortDirection, index: usize) -> (f32, f32) {
    let (x, y) = port_center_local(dir, index);
    (x + PORT_OVERHANG, y)
}

/// Hit-tests a pointer position given in **card-body coordinates** (`gx - node.xy[0]`, `gy - node.xy[1]`).
pub fn hit_test_card(card_x: f32, card_y: f32, in_count: usize, out_count: usize) -> CardHitZone {
    hit_test_at(CARD_WIDTH, card_x, card_y, in_count, out_count)
}

pub fn hit_test_at(width: f32, card_x: f32, card_y: f32, in_count: usize, out_count: usize) -> CardHitZone {
    let toggle_x = width - 12. - TOGGLE_W;
    // 1. Port circles get priority with a generous 18 px hit radius; pick the closest port when hit circles overlap.
    const PORT_HIT_RADIUS: f32 = 18.0;
    let mut best_port: Option<(f32, PortDirection, usize)> = None;
    for i in 0..in_count {
        let (px, py) = port_center_at(width, PortDirection::In, i);
        let d = (card_x - px).hypot(card_y - py);
        if d <= PORT_HIT_RADIUS && best_port.is_none_or(|(bd, ..)| d < bd) {
            best_port = Some((d, PortDirection::In, i));
        }
    }
    for i in 0..out_count {
        let (px, py) = port_center_at(width, PortDirection::Out, i);
        let d = (card_x - px).hypot(card_y - py);
        if d <= PORT_HIT_RADIUS && best_port.is_none_or(|(bd, ..)| d < bd) {
            best_port = Some((d, PortDirection::Out, i));
        }
    }
    if let Some((_, dir, index)) = best_port {
        return CardHitZone::Port { dir, index };
    }

    // 2. The room of the header's switch, with 4 px of comfort around it.
    if card_x >= toggle_x - 4.0
        && card_x <= toggle_x + TOGGLE_W + 4.0
        && (TOGGLE_Y - 4.0..=TOGGLE_Y + TOGGLE_H + 4.0).contains(&card_y)
    {
        return CardHitZone::Toggle;
    }

    // 3. Header title region (single click starts inline rename).
    if card_x >= TITLE_X && card_x <= toggle_x - 8. && (TITLE_Y..=TITLE_Y + TITLE_H).contains(&card_y) {
        return CardHitZone::Title;
    }

    CardHitZone::Body
}

/// Standard teal color for Audio ports (fixed by type per screen rules).
pub const PORT_AUDIO_COLOR: Color = Color::hex(0x2dd4bf);
/// Standard violet/purple color for Text ports (fixed by type per screen rules).
pub const PORT_TEXT_COLOR: Color = Color::hex(0xa78bfa);
/// Standard sky-blue color for Image ports (fixed by type per screen rules).
pub const PORT_IMAGE_COLOR: Color = Color::hex(0x38bdf8);
/// Active green status dot color.
pub const STATUS_ACTIVE_GREEN: Color = Color::hex(0x34d399);

/// Paint-only feedback. The enclosing UI must be keyed by node ID.
#[derive(Clone, Copy, Debug)]
pub struct CardFeedback {
    hover: f32,
    selection: f32,
    toggle: f32,
}

impl CardFeedback {
    pub fn sample(ui: &mut cpui::Ui<'_>, selected: bool, on: bool) -> Self {
        // Canvas reports hover inside paint, where only Painter is available.
        let hovered = ui.local("card-hover", || false);
        Self {
            hover: ui.animate("hover", f32::from(hovered)),
            selection: ui.animate("selection", f32::from(selected)),
            toggle: ui.animate("toggle", f32::from(on)),
        }
    }

    pub fn observe_hover(ui: &mut cpui::Ui<'_>, hovered: bool) {
        let previous = ui.local_mut("card-hover", || false, |old| std::mem::replace(old, hovered));
        if previous != hovered && ui.theme().motion_enabled(cpui::MotionEffect::Feedback) {
            ui.request_repaint();
        }
    }
}

/// Paints a card on a canvas that is [`PORT_OVERHANG`] wider than it on both sides.
pub fn paint_card_frame(
    p: &mut cpui::Painter<'_>,
    theme: &SegalTheme,
    spec: &CardFrameSpec<'_>,
    feedback: CardFeedback,
    draw_icon: impl FnOnce(&mut cpui::Painter<'_>, (f32, f32), Color),
) {
    let width = spec.width;
    let toggle_x = width - 12. - TOGGLE_W;
    let palette = theme.palette;
    let h = card_height(spec.in_ports.len(), spec.out_ports.len()) + spec.settings.unwrap_or(0.0);
    let open = spec.settings.is_some_and(|rows| rows > 0.0);
    let ox = PORT_OVERHANG;
    let card_rect = Rect::new(ox, 0.0, width, h);
    let content_alpha = if spec.inactive_dimmed { INACTIVE_OPACITY } else { 1.0 };

    // Focus, the resize grip and the switch colors always reflect the current state.
    let hover = if p.theme().motion_enabled(cpui::MotionEffect::Feedback) {
        feedback.hover
    } else {
        f32::from(spec.hovered)
    };
    let selection = feedback.selection;
    let halo = (0.34 * selection).max(if spec.multi_selected { 0.24 } else { 0. });
    if halo > 0. {
        let ring = Rect::new(ox - 2.0, 0.0, width + 4.0, h);
        p.rounded(ring, CARD_RADIUS + 1.5, palette.primary.alpha(halo));
    }

    let outline = if spec.multi_selected { 1. } else { selection };
    let (border_color, border_w) = if spec.focused {
        (palette.focus, 2.)
    } else {
        // Drawn small, a line of one pixel would come and go.
        let edge: f32 = if spec.show_detail { 1. } else { 2. };
        // What has to be put right shows on the edge too, which a graph drawn small still tells.
        let quiet = match spec.mark {
            ItemMark::Failed => palette.state_failed,
            ItemMark::Attention => palette.state_warning.alpha(0.8),
            // An opened card can reach over the card below it: its edge is as clear as under the pointer.
            _ => palette.border.mix(palette.field_border, if open { 1. } else { hover }),
        };
        (quiet.mix(palette.primary, outline), edge.max(2. * outline))
    };
    let (fill, band) = (palette.surface, palette.rail);
    p.rounded(card_rect, CARD_RADIUS, border_color);
    let inner = Rect::new(ox + border_w, border_w, (width - border_w * 2.0).max(0.0), (h - border_w * 2.0).max(0.0));
    let corner = (CARD_RADIUS - border_w).max(0.0);
    p.rounded(inner, corner, fill);
    p.rounded(Rect { h: CARD_HEADER_HEIGHT - border_w, ..inner }, Corners { top_left: corner, top_right: corner, bottom_right: 0.0, bottom_left: 0.0 }, band);
    // The icon has the color of the kind of node on every card, paler on a stopped one.
    let icon = (ox + KIND_ICON_AT.0, KIND_ICON_AT.1);
    draw_icon(p, icon, spec.icon_color.alpha(content_alpha.max(0.7)));

    // Over the lower right corner of the icon, on a round patch of the band's ground.
    if let Some(confirmed) = spec.confirmed {
        let (x, y) = (icon.0 + 9.0, icon.1 + 8.0);
        // The lines of the shield are too thin on a graph drawn small, which has a disc for it.
        let patch = if spec.show_detail { 8.0 } else { 8.5 };
        if spec.show_detail || !confirmed {
            p.rounded(Rect::new(x - patch, y - patch, 2.0 * patch, 2.0 * patch), patch, band);
        }
        if spec.show_detail {
            let (icon, color) = if confirmed { (IconName::ShieldCheck, palette.secondary_text) } else { (IconName::Shield, palette.state_warning) };
            p.icon(icon, Rect::new(x - 6.5, y - 6.5, 13.0, 13.0), color);
        } else if !confirmed {
            p.rounded(Rect::new(x - 7.0, y - 7.0, 14.0, 14.0), 7.0, palette.state_warning);
        }
    }

    // Title (theme subheading, 1-line truncated, follows UI scaling). It stays easy to read on a
    // stopped card.
    let title_font = Font::ui(theme.typography.subheading).weight(FontWeight::SEMIBOLD);
    let fitted_title = fit_identifier(p, title_font, spec.title, toggle_x - TITLE_X - 8.);
    p.text(title_font, (ox + TITLE_X, text_top(CARD_HEADER_HEIGHT * 0.5, title_font)), &fitted_title, palette.text.alpha(content_alpha.max(0.76)));

    // The switch describes the saved setting even when the workflow is stopped.
    paint_card_toggle(p, ox + toggle_x, theme, spec.toggle_on, spec.show_detail, feedback.toggle);

    // The foot: the mark of the state, its words and a level meter.
    let foot_y = h - CARD_FOOT_HEIGHT * 0.5;
    let mark_color = spec.mark.color(theme);
    // A graph drawn small takes more of the same band for the mark.
    let size = if spec.show_detail { STATUS_MARK_SIZE } else { STATUS_MARK_SIZE + 5. };
    paint_mark_in(p, spec.mark, mark_color, (ox + STATUS_MARK_X - size / 2., foot_y - size / 2.), size, spec.turn);
    let handle = if spec.settings.is_some() { DRAWER_HANDLE_WIDTH + DRAWER_HANDLE_END - 12.0 } else { 0.0 };
    let status_font = status_font(theme, spec.show_detail);
    let meter = if spec.show_detail && spec.level_meter.is_some() { 34.0 } else { 0.0 };
    let room = (status_room(width, spec.settings.is_some()) - meter).max(40.0);
    let words = fit_text_width(p, status_font, spec.status_text, room);
    p.text(status_font, (ox + STATUS_TEXT_X, text_top(foot_y, status_font)), &words, status_color(theme, spec.mark));
    if let Some(level) = spec.level_meter.filter(|_| spec.show_detail) {
        paint_level_meter(p, ox + width - 12.0 - handle - 26.0, foot_y - 6.5, level.clamp(0.0, 1.0), STATUS_ACTIVE_GREEN, palette.border);
    }

    let grip_alpha = if spec.focused {
        1.0
    } else if p.theme().motion_enabled(cpui::MotionEffect::Feedback) {
        hover.max(selection)
    } else {
        f32::from(spec.hovered || spec.selected)
    };
    if grip_alpha > 0.0 {
        p.rounded(Rect::new(ox + width - 5., 7., 3., 26.), 1.5, palette.focus.alpha(palette.focus.a * grip_alpha));
    }

    // The ports: inputs on the left edge, outputs on the right one.
    let port_font = Font::ui(theme.typography.description);
    for (idx, port) in spec.in_ports.iter().enumerate() {
        let (cx, cy) = port_center_widget(PortDirection::In, idx);
        paint_port_circle(p, (cx, cy), port, content_alpha, palette.focus, palette.surface);
        if spec.show_detail {
            let label_alpha = match port.state {
                PortVisualState::Incompatible => INCOMPATIBLE_PORT_OPACITY,
                PortVisualState::Compatible | PortVisualState::KeyboardTarget => 1.0,
                PortVisualState::Normal => content_alpha,
            };
            let max_w = port_label_room(width, idx < spec.out_ports.len());
            let fitted = fit_identifier(p, port_font, port.label, max_w);
            p.text(port_font, (ox + PORT_LABEL_INSET, text_top(cy, port_font)), &fitted, palette.secondary_text.alpha(label_alpha));
        }
    }
    for (idx, port) in spec.out_ports.iter().enumerate() {
        let (_, cy) = port_center_at(width, PortDirection::Out, idx);
        let cx = ox + width;
        paint_port_circle(p, (cx, cy), port, content_alpha, palette.focus, palette.surface);
        if spec.show_detail {
            let label_alpha = match port.state {
                PortVisualState::Incompatible => INCOMPATIBLE_PORT_OPACITY,
                PortVisualState::Compatible | PortVisualState::KeyboardTarget => 1.0,
                PortVisualState::Normal => content_alpha,
            };
            let max_w = port_label_room(width, idx < spec.in_ports.len());
            let fitted = fit_identifier(p, port_font, port.label, max_w);
            let tw = p.measure(port_font, &fitted);
            p.text(
                port_font,
                (ox + width - PORT_LABEL_INSET - tw, text_top(cy, port_font)),
                &fitted,
                palette.secondary_text.alpha(label_alpha),
            );
        }
    }
}

/// The words can take a second size on a graph drawn small, where the names of the ports do not fit.
fn status_font(theme: &SegalTheme, detail: bool) -> Font {
    Font::ui(if detail { theme.typography.description } else { theme.typography.description.min(20.0) })
}

fn status_color(theme: &SegalTheme, mark: ItemMark) -> Color {
    match mark {
        ItemMark::Attention | ItemMark::Failed => mark.color(theme),
        ItemMark::Off | ItemMark::Stopped | ItemMark::Starting | ItemMark::Running => theme.palette.secondary_text,
    }
}

/// Where a line of `font` starts for its letters to stand around `middle`.
fn text_top(middle: f32, font: Font) -> f32 {
    middle - font.size * 0.72
}

/// The room for the name of a port on a card that is `width` wide. A port on the other side of the
/// row, `opposite`, has its own name there.
pub fn port_label_room(width: f32, opposite: bool) -> f32 {
    if opposite { width * 0.44 } else { width - 2. * PORT_LABEL_INSET }
}

/// The handle in the lower right corner of a card that opens and closes its settings: a chevron that
/// points where they go. Declare it at the foot of the card, [`CARD_FOOT_HEIGHT`] above its lower
/// edge, in a row of the card's width. `grown` is how far the settings are open, from 0 to 1. Without
/// `detail` the graph is drawn small. `name` says what a press does, and to which card. `keyboard`
/// makes it a stop of Tab. Answers its response and whether it was pressed, with the pointer, the
/// keyboard or assistive technology.
pub fn card_drawer_handle(ui: &mut Ui<'_>, theme: &SegalTheme, card_width: f32, grown: f32, name: &str, detail: bool, keyboard: bool) -> (Response, bool) {
    let palette = theme.palette;
    let prev_lit = ui.local("card-drawer-lit", || false);
    let lit_t = ui.animate("card-drawer-lit", f32::from(prev_lit));
    let mut response = None;
    ui.row().w(card_width - DRAWER_HANDLE_END).h(CARD_FOOT_HEIGHT).justify_end().children(|ui| {
        let mut canvas = ui.canvas(DRAWER_HANDLE_WIDTH, CARD_FOOT_HEIGHT).aria_role(Role::Button).aria_label(name).rounded(theme.radii.small);
        if keyboard {
            canvas = canvas.keys(&[Key::Enter, Key::Space]);
        }
        response = Some(canvas.paint(|p| {
            let lit_now = p.response().hovered() || p.response().focused();
            let t = if p.theme().motion_enabled(cpui::MotionEffect::Feedback) {
                if p.response().focused() { 1.0 } else { lit_t }
            } else {
                f32::from(lit_now)
            };
            // The chevron ends where the switch above it does.
            let middle = (DRAWER_HANDLE_WIDTH + DRAWER_HANDLE_END - 12.0 - 6.5, CARD_FOOT_HEIGHT * 0.5);
            if t > 0.0 && detail {
                p.rounded(
                    Rect::new(middle.0 - 13.0, middle.1 - 11.0, 26.0, 22.0),
                    theme.radii.small,
                    palette.surface_elevated.alpha(palette.surface_elevated.a * t),
                );
            }
            // Few pixels are left of it at a small zoom: a larger and heavier mark stays a chevron.
            let (reach, half, stroke) = if detail { (2.4, 4.8, 1.7) } else { (4.0, 7.5, 3.4) };
            // It turns over as the settings open.
            let depth = reach * (1.0 - 2.0 * grown);
            let mut mark = Path::new();
            mark.move_to(middle.0 - half, middle.1 - depth).line_to(middle.0, middle.1 + depth).line_to(middle.0 + half, middle.1 - depth);
            p.stroke_path(
                &mark,
                StrokeStyle::new(stroke).cap(LineCap::Round).join(LineJoin::Round),
                palette.description_text.mix(palette.text, t),
            );
        }));
    });
    let response = response.expect("the handle is drawn");
    let lit_now = response.hovered() || response.focused();
    let prev = ui.local_mut("card-drawer-lit", || false, |old| std::mem::replace(old, lit_now));
    if prev != lit_now && ui.theme().motion_enabled(cpui::MotionEffect::Feedback) {
        ui.request_repaint();
    }
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    let keyed = keyboard && (ui.key_pressed_on(&response, Key::Enter) || ui.key_pressed_on(&response, Key::Space));
    let pressed = response.clicked() || keyed;
    (response, pressed)
}

/// The words of the state at the foot of a card, as a button that leads to where what they say is
/// changed. It takes the place of [`CardFrameSpec::status_text`]; declare it as
/// [`card_drawer_handle`], whose room it leaves free with `settings`. `name` says what a press does.
/// Answers its response and whether it was pressed.
#[allow(clippy::too_many_arguments)]
pub fn card_status_way(ui: &mut Ui<'_>, theme: &SegalTheme, card_width: f32, settings: bool, mark: ItemMark, words: &str, name: &str, detail: bool, keyboard: bool) -> (Response, bool) {
    let prev_lit = ui.local("card-status-lit", || false);
    let lit_t = ui.animate("card-status-lit", f32::from(prev_lit));
    let mut response = None;
    // From the left of the mark, which belongs to the words.
    let start = STATUS_MARK_X - STATUS_MARK_SIZE;
    let room = status_room(card_width, settings);
    let words = words.to_owned();
    ui.row().h(CARD_FOOT_HEIGHT).pl(start).children(|ui| {
        let mut canvas = ui.canvas(STATUS_TEXT_X - start + room, CARD_FOOT_HEIGHT).aria_role(Role::Button).aria_label(name).rounded(theme.radii.small);
        if keyboard {
            canvas = canvas.keys(&[Key::Enter, Key::Space]);
        }
        let (font, base_color, lit_color) = (status_font(theme, detail), status_color(theme, mark), theme.palette.text);
        response = Some(canvas.paint(|p| {
            let (left, middle) = (STATUS_TEXT_X - start, CARD_FOOT_HEIGHT * 0.5);
            let lit_now = p.response().hovered() || p.response().focused();
            let t = if p.theme().motion_enabled(cpui::MotionEffect::Feedback) {
                if p.response().focused() { 1.0 } else { lit_t }
            } else {
                f32::from(lit_now)
            };
            let color = base_color.mix(lit_color, t);
            let words = fit_text_width(p, font, &words, room - STATUS_ARROW_WIDTH);
            p.text(font, (left, text_top(middle, font)), &words, color);
            let end = left + p.measure(font, &words) + 6.0;
            let mut arrow = Path::new();
            arrow.move_to(end, middle - 3.6).line_to(end + 3.6, middle).line_to(end, middle + 3.6);
            p.stroke_path(&arrow, StrokeStyle::new(1.5).cap(LineCap::Round).join(LineJoin::Round), color);
        }));
    });
    let response = response.expect("the button is drawn");
    let lit_now = response.hovered() || response.focused();
    let prev = ui.local_mut("card-status-lit", || false, |old| std::mem::replace(old, lit_now));
    if prev != lit_now && ui.theme().motion_enabled(cpui::MotionEffect::Feedback) {
        ui.request_repaint();
    }
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    let keyed = keyboard && (ui.key_pressed_on(&response, Key::Enter) || ui.key_pressed_on(&response, Key::Space));
    let pressed = response.clicked() || keyed;
    (response, pressed)
}

/// The room for the words of the state on a card that is `width` wide, beside the handle of its
/// `settings`.
fn status_room(width: f32, settings: bool) -> f32 {
    let handle = if settings { DRAWER_HANDLE_WIDTH + DRAWER_HANDLE_END - 12.0 } else { 0.0 };
    (width - STATUS_TEXT_X - 12.0 - handle).max(40.0)
}

/// The row under the settings of an opened card: `words` at its end lead to all of the node's
/// settings. `name` says which node's. Answers the response of the button.
pub fn card_settings_foot(ui: &mut Ui<'_>, layout: CardSettingsLayout, card_width: f32, words: &str, name: &str, keyboard: bool) -> Response {
    let mut response = None;
    // The button has its own room around the words, which end where the fields above them do.
    ui.row().w(layout.row_width(card_width) + CardSettingsLayout::INSET - DRAWER_HANDLE_END).h(layout.foot_height).justify_end().items_center().children(|ui| {
        response = Some(ui.button(words).small().ghost().icon_end(IconName::ChevronRight).tab_stop(keyboard).aria_label(name).response());
    });
    response.expect("the button is drawn")
}

/// One setting of an opened card: its label, and the field that `field` draws in the space that
/// its `kind` takes. That space takes the pointer even while the field is disabled, so that a
/// press meant for the field neither moves the card nor opens anything. Answers the response of
/// that space.
#[allow(clippy::too_many_arguments)]
pub fn card_setting_row(ui: &mut Ui<'_>, theme: &SegalTheme, layout: CardSettingsLayout, card_width: f32, label: &str, kind: CardField, field: impl FnOnce(&mut Ui<'_>)) -> Response {
    let (row, space) = (layout.row_width(card_width), layout.field_width(card_width, kind));
    let (above, wide) = (layout.above(kind), kind == CardField::Words);
    let gap = if above { 0.0 } else { CardSettingsLayout::LABEL_GAP };
    let beside = if above { row } else { row - space - gap };
    let mut ground = None;
    let body = |ui: &mut Ui<'_>| {
        let words = if wide { ui.row().max_w(beside) } else { ui.row().w(beside) };
        words.children(|ui| {
            ui.text(label).truncate().text_size(theme.typography.description).text_color(theme.palette.secondary_text);
        });
        let area = if wide { ui.stack().w_fill() } else { ui.stack().w(space) };
        // The space reaches the row above and the one below: no press falls between two fields.
        let tall = layout.field_height + CardSettingsLayout::GAP;
        area.h(tall).children(|ui| {
            ground = Some(ui.canvas(Sizing::FILL, tall).paint(|_| {}));
            ui.column().w_fill().h(tall).justify_center().children(|ui| {
                ui.column().w_fill().h(layout.field_height).children(field);
            });
        });
    };
    let container = if above { ui.column().justify_center() } else { ui.row().items_center() };
    container.w(row).h(layout.row_height(kind)).gap(gap).children(body);
    ground.expect("the field's space is drawn")
}

/// The field of a number on a card, drawn by `show`: its two steps and the number on one ground.
pub fn card_stepper(ui: &mut Ui<'_>, show: impl FnOnce(&mut Ui<'_>) -> Response) -> Response {
    let theme = ui.theme();
    let clear = theme.surface.alpha(0.0);
    let inside = cpui::Theme { surface: clear, border: clear, border_strong: clear, secondary: clear, spacing: 0.0, ..theme };
    let mut response = None;
    ui.row().w_fill().h_fill().rounded(theme.radius).bg(theme.surface).children(|ui| {
        ui.with_theme(inside, |ui| response = Some(show(ui)));
    });
    response.expect("the field is drawn")
}

/// One value of an opened card that is only shown there: its label, and `value` at the end of the row.
pub fn card_value_row(ui: &mut Ui<'_>, theme: &SegalTheme, layout: CardSettingsLayout, card_width: f32, label: &str, value: &str) {
    let row = layout.row_width(card_width);
    let above = layout.above(CardField::Value);
    let words = |ui: &mut Ui<'_>| {
        ui.text(label).text_size(theme.typography.description).text_color(theme.palette.secondary_text).truncate();
        let value = |ui: &mut Ui<'_>| {
            ui.text(value).text_size(theme.typography.description).text_color(theme.palette.text).truncate();
        };
        if above { value(ui) } else { ui.row().w_fill().justify_end().children(value); }
    };
    let container = if above { ui.column().justify_center() } else { ui.row().items_center().gap(CardSettingsLayout::LABEL_GAP) };
    container.w(row).h(layout.row_height(CardField::Value)).children(words);
}

/// Paints a translucent dashed-border ghost preview card for Placement Mode (snapped to 10 px grid).
#[allow(clippy::too_many_arguments)]
pub fn paint_ghost_card(
    p: &mut cpui::Painter<'_>,
    theme: &SegalTheme,
    at: (f32, f32),
    zoom: f32,
    title: &str,
    draw_icon: impl FnOnce(&mut cpui::Painter<'_>, (f32, f32), Color),
    icon_color: Color,
    in_count: usize,
    out_count: usize,
) {
    let palette = theme.palette;
    let w = CARD_WIDTH * zoom;
    let h = card_height(in_count, out_count) * zoom;
    let rect = Rect::new(at.0, at.1, w, h);
    let r = (CARD_RADIUS * zoom).max(4.0);
    p.rounded(rect, r, palette.surface.alpha(0.68));

    // Dashed accent frame.
    let mut border = Path::new();
    border
        .move_to(rect.x + r, rect.y)
        .line_to(rect.x + rect.w - r, rect.y)
        .line_to(rect.x + rect.w, rect.y + r)
        .line_to(rect.x + rect.w, rect.y + rect.h - r)
        .line_to(rect.x + rect.w - r, rect.y + rect.h)
        .line_to(rect.x + r, rect.y + rect.h)
        .line_to(rect.x, rect.y + rect.h - r)
        .line_to(rect.x, rect.y + r)
        .close();
    let dash = [(6.0 * zoom).max(3.0), (4.0 * zoom).max(2.0)];
    p.stroke_path(
        &border,
        StrokeStyle::new((1.8 * zoom).clamp(1.2, 2.5)).cap(LineCap::Round).dash(&dash, 0.0),
        palette.primary.alpha(0.85),
    );

    // As large as on the card that will stand there.
    draw_icon(p, (at.0 + KIND_ICON_AT.0 * zoom, at.1 + KIND_ICON_AT.1 * zoom), icon_color.alpha(0.85));
    let font = ghost_font(theme, zoom);
    let fitted = fit_identifier(p, font, title, TITLE_W * zoom);
    p.text(font, (at.0 + TITLE_X * zoom, text_top(at.1 + CARD_HEADER_HEIGHT * 0.5 * zoom, font)), &fitted, palette.text.alpha(0.85));
}

fn ghost_font(theme: &SegalTheme, zoom: f32) -> Font {
    Font::ui(theme.typography.subheading * zoom).weight(FontWeight::SEMIBOLD)
}

#[allow(clippy::too_many_arguments)]
fn toggle_colors(theme: &SegalTheme, on: bool) -> (Color, Color) {
    let palette = theme.palette;
    if on {
        (palette.primary, palette.on_primary)
    } else {
        (palette.field_border, crate::tokens::SWITCH_THUMB_OFF)
    }
}

/// Where the header's switch is drawn, in a room that starts at `x`: as much smaller than the room as
/// every other switch is drawn smaller than CPUI's (decided on 2026-12-23), at the room's end, where
/// the card's switches stand in one line, and in the middle of its height.
fn toggle_track(x: f32, theme: &SegalTheme) -> Rect {
    let share = crate::widgets::switch_scale(theme);
    let (w, h) = (TOGGLE_W * share, TOGGLE_H * share);
    Rect::new(x + TOGGLE_W - w, TOGGLE_Y + (TOGGLE_H - h) * 0.5, w, h)
}

fn paint_card_toggle(p: &mut cpui::Painter<'_>, x: f32, theme: &SegalTheme, on: bool, detail: bool, position: f32) {
    let (track, thumb) = toggle_colors(theme, on);
    // At low zoom the track alone carries the state. Switch most of its color
    // immediately, easing only the last quarter of the change.
    let track = if detail {
        track
    } else {
        track.mix(toggle_colors(theme, !on).0, (f32::from(on) - position).abs() * 0.25)
    };
    // A single fill keeps fractional zoom from rasterizing an uneven outline.
    let pill = toggle_track(x, theme);
    p.rounded(pill, pill.h * 0.5, track);
    if detail {
        let inset = pill.h * 0.125;
        let diameter = pill.h - 2. * inset;
        let left = inset + position * (pill.w - diameter - 2. * inset);
        p.rounded(Rect::new(pill.x + left, pill.y + inset, diameter, diameter), diameter * 0.5, thumb);
    }
}

fn paint_port_circle(
    p: &mut cpui::Painter<'_>,
    center: (f32, f32),
    port: &CardPortSpec<'_>,
    card_alpha: f32,
    focus_color: Color,
    cutout_bg: Color,
) {
    let (r, alpha) = match port.state {
        PortVisualState::Compatible => (PORT_RADIUS_COMPATIBLE, 1.0),
        PortVisualState::KeyboardTarget => (PORT_RADIUS_COMPATIBLE + 1.0, 1.0),
        PortVisualState::Incompatible => (PORT_RADIUS, INCOMPATIBLE_PORT_OPACITY),
        PortVisualState::Normal => (PORT_RADIUS, card_alpha.max(0.75)),
    };
    let color = port.color.alpha(alpha);
    if port.multi {
        // Multi-input socket: vertical double-ring capsule (taller than wide, distinct without relying on color alone).
        let half_w = r * 0.82;
        let half_h = r * 1.32;
        if port.state == PortVisualState::KeyboardTarget {
            let (hw, hh) = (half_w + 3.0, half_h + 3.0);
            p.rounded(Rect::new(center.0 - hw, center.1 - hh, hw * 2.0, hh * 2.0), hw, focus_color.alpha(0.45));
        }
        p.rounded(Rect::new(center.0 - half_w, center.1 - half_h, half_w * 2.0, half_h * 2.0), half_w, color);
        let ring = 2.0_f32;
        let (iw, ih) = ((half_w - ring).max(1.0), (half_h - ring).max(1.0));
        p.rounded(Rect::new(center.0 - iw, center.1 - ih, iw * 2.0, ih * 2.0), iw, cutout_bg);
        let (cw, ch) = ((iw - 1.5).max(1.0), (ih - 1.5).max(1.0));
        p.rounded(Rect::new(center.0 - cw, center.1 - ch, cw * 2.0, ch * 2.0), cw, color);
        return;
    }
    if port.state == PortVisualState::KeyboardTarget {
        let halo_r = r + 3.0;
        p.rounded(
            Rect::new(center.0 - halo_r, center.1 - halo_r, halo_r * 2.0, halo_r * 2.0),
            halo_r,
            focus_color.alpha(0.45),
        );
    }
    p.rounded(Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0), r, color);
}

fn paint_level_meter(p: &mut cpui::Painter<'_>, x: f32, y: f32, level: f32, active: Color, idle: Color) {
    const BARS: usize = 5;
    let bar_w = 3.0;
    let gap = 2.5;
    let max_h = 12.0;
    let lit = ((level * BARS as f32).ceil() as usize).min(BARS);
    for i in 0..BARS {
        let bh = 4.0 + (i as f32) * ((max_h - 4.0) / (BARS - 1) as f32);
        let bx = x + (i as f32) * (bar_w + gap);
        let by = y + (max_h - bh);
        p.rounded(Rect::new(bx, by, bar_w, bh), 1.0, if i < lit { active } else { idle.alpha(0.45) });
    }
}

/// Pixel-measured single-line truncation with ellipsis.
pub fn fit_text_width(p: &cpui::Painter<'_>, font: Font, s: &str, max_width: f32) -> String {
    crate::sentence_prefix(s, max_width, |v| p.measure(font, v))
}

pub fn fit_identifier(p: &cpui::Painter<'_>, font: Font, s: &str, max_width: f32) -> String {
    crate::middle_ellipsis(s, max_width, |v| p.measure(font, v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_switch_uses_the_same_track_and_thumb_as_the_list() {
        let mut theme = SegalTheme::lilac();
        // A custom palette catches hard-coded copies of the default colors.
        theme.palette.primary = Color::hex(0x623198);
        theme.palette.on_primary = Color::hex(0xfafafe);
        theme.palette.field_border = Color::hex(0x847888);
        let list = theme.to_cpui_theme();
        assert_eq!(toggle_colors(&theme, false), (list.border_strong, list.switch_thumb_off));
        assert_eq!(toggle_colors(&theme, true), (list.accent, list.accent_foreground));
    }

    #[test]
    fn the_cards_switch_is_as_much_smaller_as_the_others_and_takes_a_press_where_the_larger_one_did() {
        for (percent, w, h) in [(75, 33.6, 19.2), (100, 33.6, 19.2), (110, 36.96, 21.12), (125, 42., 24.), (200, 42., 24.)] {
            let track = toggle_track(TOGGLE_X, &scaled(percent));
            assert!((track.w - w).abs() < 0.01 && (track.h - h).abs() < 0.01, "{percent}%: {track:?}");
            // It ends 12 px from the card's edge, level with the middle of the icon and of the name.
            assert!((track.x + track.w - (CARD_WIDTH - 12.)).abs() < 0.01, "{percent}%: {track:?}");
            assert!((track.y + track.h * 0.5 - KIND_ICON_AT.1).abs() < 0.01, "{percent}%: {track:?}");
        }
        for (x, y) in [(TOGGLE_X - 4., TOGGLE_Y - 4.), (TOGGLE_X + 46., TOGGLE_Y - 4.), (TOGGLE_X - 4., TOGGLE_Y + 28.), (TOGGLE_X + 46., TOGGLE_Y + 28.)] {
            assert_eq!(hit_test_card(x, y, 1, 1), CardHitZone::Toggle, "the target is 50 by 32 px");
        }
        assert_eq!(hit_test_card(TOGGLE_X - 9., TOGGLE_Y + 12., 1, 1), CardHitZone::Title);
    }

    #[test]
    fn the_name_of_a_port_has_the_row_unless_another_port_is_in_it() {
        assert_eq!(port_label_room(CARD_WIDTH, false), CARD_WIDTH - 28.);
        let shared = port_label_room(CARD_WIDTH, true);
        assert!(2. * (PORT_LABEL_INSET + shared) < CARD_WIDTH, "two names in one row stay apart: {shared}");
    }

    #[test]
    fn resizing_moves_ports_and_controls_but_preserves_rows() {
        for w in [220., 284., 720.] {
            assert_eq!(port_center_at(w, PortDirection::Out, 1), (w, 87.));
            assert_eq!(hit_test_at(w, w - 2., 87., 1, 2), CardHitZone::Port { dir: PortDirection::Out, index: 1 });
            assert_eq!(hit_test_at(w, w - 24., 20., 1, 2), CardHitZone::Toggle);
        }
    }

    #[test]
    fn card_height_scales_strictly_with_port_rows_only() {
        assert_eq!(card_height(0, 1), 106.0);
        assert_eq!(card_height(1, 1), 106.0);
        assert_eq!(card_height(2, 0), 132.0);
        assert_eq!(card_height(1, 2), 132.0);
        assert_eq!(card_height(0, 0), 106.0);
    }

    #[test]
    fn port_centers_align_to_card_edges_and_hit_zones_prioritize_ports_then_toggle_then_title() {
        assert_eq!(port_center_local(PortDirection::In, 0), (0.0, 61.0));
        assert_eq!(port_center_local(PortDirection::In, 1), (0.0, 87.0));
        assert_eq!(port_center_local(PortDirection::Out, 0), (CARD_WIDTH, 61.0));
        assert_eq!(port_center_local(PortDirection::Out, 1), (CARD_WIDTH, 87.0));

        assert_eq!(hit_test_card(2.0, 61.0, 1, 1), CardHitZone::Port { dir: PortDirection::In, index: 0 });
        assert_eq!(
            hit_test_card(CARD_WIDTH - 2.0, 87.0, 1, 2),
            CardHitZone::Port { dir: PortDirection::Out, index: 1 }
        );
        assert_eq!(hit_test_card(TOGGLE_X + 10.0, TOGGLE_Y + 10.0, 1, 1), CardHitZone::Toggle);
        assert_eq!(hit_test_card(TITLE_X + 20.0, TITLE_Y + 12.0, 1, 1), CardHitZone::Title);
        assert_eq!(hit_test_card(120.0, 61.0, 1, 1), CardHitZone::Body);
        assert_eq!(hit_test_card(KIND_ICON_AT.0, KIND_ICON_AT.1, 1, 1), CardHitZone::Body);

        // When hit radii of two adjacent input ports (y=61 and y=87) overlap at (1, 79),
        // the closer port (index 1, dist 8.1) must win over index 0 (dist 18.0).
        assert_eq!(hit_test_card(1.0, 79.0, 2, 0), CardHitZone::Port { dir: PortDirection::In, index: 1 });
        // The ports leave the header to the name and the switch.
        assert!(port_center_local(PortDirection::In, 0).1 - 18.0 >= CARD_HEADER_HEIGHT);
    }

    const FIELDS: [CardField; 4] = [CardField::Switch, CardField::Number, CardField::Words, CardField::Value];

    fn scaled(percent: i64) -> SegalTheme {
        SegalTheme::lilac().with_ui_scaling(percent)
    }

    #[test]
    fn the_settings_add_the_height_of_their_rows_and_none_when_there_are_none() {
        let layout = CardSettingsLayout::new(&scaled(100));
        assert_eq!(layout.height(&[]), 0.0);
        // Rows of 34 px, one that only shows a value as high as one of the ports, and under them the
        // one that leads to all settings.
        assert_eq!((layout.field_height, layout.foot_height), (28.0, 34.0));
        assert_eq!(layout.height(&FIELDS), CardSettingsLayout::TOP_PAD + 3.0 * 34.0 + PORT_ROW_HEIGHT + 34.0);
    }

    #[test]
    fn every_field_leaves_room_for_its_label_and_is_large_enough_to_press() {
        for percent in [75, 100, 125, 150, 200] {
            let layout = CardSettingsLayout::new(&scaled(percent));
            for (width, kind) in [220.0, CARD_WIDTH, 720.0].into_iter().flat_map(|width| FIELDS.map(|kind| (width, kind))) {
                let what = format!("{kind:?} at {percent}% in {width}");
                let label = layout.row_width(width) - layout.field_width(width, kind);
                assert!(if layout.above(kind) { label == 0.0 && layout.label_height >= 12.0 } else { label >= 72.0 }, "{what}: {label}");
                let least = if kind == CardField::Value { PORT_ROW_HEIGHT } else { layout.field_height + CardSettingsLayout::GAP };
                assert!(layout.field_height >= 24.0 && layout.row_height(kind) >= least, "{what}");
            }
        }
    }

    #[test]
    fn large_text_puts_the_label_above_a_field_but_not_above_a_switch() {
        let (small, large) = (CardSettingsLayout::new(&scaled(100)), CardSettingsLayout::new(&scaled(125)));
        for kind in FIELDS {
            assert_eq!((small.above(kind), large.above(kind)), (false, kind != CardField::Switch), "{kind:?}");
            let line = |layout: &CardSettingsLayout| if kind == CardField::Value { layout.value_height } else { layout.field_height };
            let label = (large.row_height(kind) - line(&large)) - (small.row_height(kind) - line(&small));
            assert_eq!(label, if large.above(kind) { large.label_height } else { 0.0 }, "{kind:?}");
        }
        assert_eq!(large.field_width(CARD_WIDTH, CardField::Words), large.row_width(CARD_WIDTH));
    }

    #[test]
    fn the_foot_stands_under_the_ports_and_the_settings_between_them() {
        for (ins, outs) in [(0, 1), (2, 1), (1, 3)] {
            let last = port_center_local(PortDirection::In, ins.max(outs) - 1).1;
            let top = card_settings_top(ins, outs);
            assert!(top >= last + PORT_RADIUS_COMPATIBLE, "the circle of a port stays clear of what is under it");
            assert_eq!(card_height(ins, outs), top + CARD_FOOT_HEIGHT);
        }
        // Two cards one row of the templates apart do not meet.
        assert!(card_height(1, 1) < 150.0);
    }

    #[test]
    fn multi_input_port_paints_taller_capsule_than_single_input_circle() {
        use cpui::{App, Context, Offscreen};

        struct PortProbe {
            multi: bool,
        }
        impl App for PortProbe {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let multi = self.multi;
                let bg = Color::hex(0x181820);
                ui.canvas(60.0, 60.0).paint(move |p| {
                    p.rect(Rect::new(0.0, 0.0, 60.0, 60.0), bg);
                    let spec = CardPortSpec {
                        id: "text",
                        label: "Text",
                        color: Color::hex(0xa855f7),
                        state: PortVisualState::Normal,
                        multi,
                    };
                    paint_port_circle(p, (30.0, 30.0), &spec, 1.0, Color::hex(0xffffff), bg);
                });
            }
        }

        let measure_span = |multi: bool| -> (u32, u32) {
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
            let mut target = Offscreen::new(60.0, 60.0, 1.0).unwrap();
            let mut app = PortProbe { multi };
            let _ = ctx.frame(&mut target, &mut app);
            let shot = target.snapshot();
            let bg = shot.pixels[0];
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (u32::MAX, 0, u32::MAX, 0);
            for y in 0..shot.height {
                for x in 0..shot.width {
                    if shot.pixels[(y * shot.width + x) as usize] != bg {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            (max_x - min_x + 1, max_y - min_y + 1)
        };

        let (sw, sh) = measure_span(false);
        let (mw, mh) = measure_span(true);
        assert!((sw as i32 - sh as i32).abs() <= 1, "single port is a circle: {sw}x{sh}");
        assert!(mh > mw + 3, "multi-input port is a taller vertical capsule: {mw}x{mh}");
        assert!(mh > sh, "multi-input capsule stands taller than single circle: single={sh}, multi={mh}");
    }

    #[test]
    fn drawer_handle_hover_eases_with_feedback_motion_and_snaps_when_reduced() {
        use cpui::{App, Context, Offscreen};
        use std::time::{Duration, Instant};

        struct HandleApp {
            theme: SegalTheme,
        }
        impl App for HandleApp {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().bg(self.theme.palette.surface).children(|ui| {
                    let _ = card_drawer_handle(ui, &self.theme, CARD_WIDTH, 0.0, "Settings", true, true);
                });
            }
        }

        assert_eq!(DRAWER_SECONDS, crate::tokens::SegalMotion::default_motion().normal);

        for reduced in [false, true] {
            let theme = SegalTheme::lilac().with_reduced_motion(reduced);
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(CARD_WIDTH, CARD_FOOT_HEIGHT, 1.0).unwrap();
            let mut app = HandleApp { theme };
            let start = Instant::now();
            ctx.input.time = Some(start);
            let _ = ctx.frame(&mut target, &mut app);
            let rest = target.snapshot().pixels.to_vec();

            ctx.input.pointer = Some((CARD_WIDTH - 20.0, CARD_FOOT_HEIGHT * 0.5));
            ctx.input.time = Some(start + Duration::from_millis(16));
            let first = ctx.frame(&mut target, &mut app);
            assert_eq!(first.repaint, !reduced, "reduced={reduced}");
            if reduced {
                assert_ne!(target.snapshot().pixels.as_slice(), rest.as_slice(), "snaps on first frame");
            } else {
                ctx.input.time = Some(start + Duration::from_millis(48));
                let mid = ctx.frame(&mut target, &mut app);
                assert!(mid.repaint, "still easing mid-transition");
                let mid_px = target.snapshot().pixels.to_vec();
                // CPUI clamps each frame's dt to 1/15 s, so step across the 120 ms transition.
                for ms in [96, 144, 192] {
                    ctx.input.time = Some(start + Duration::from_millis(ms));
                    let _ = ctx.frame(&mut target, &mut app);
                }
                ctx.input.time = Some(start + Duration::from_millis(240));
                let done = ctx.frame(&mut target, &mut app);
                assert!(!done.repaint, "settles at rest");
                assert_ne!(mid_px, target.snapshot().pixels.as_slice());
            }
        }
    }
}
