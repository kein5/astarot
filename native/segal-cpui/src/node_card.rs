//! Generic 3-tier variable-height node card frame and port geometry.
//!
//! Layout specification (screen rules):
//! - Default card body width: `CARD_WIDTH = 284.0` px (plus `PORT_OVERHANG = 8.0` px on left/right
//!   inside the widget canvas so 15 px port circles sit centered on the card edges without clipping).
//! - Tier 1 (Header, `0..54` px): 38×38 rounded-11 icon tile (16% tint + kind-color line glyph,
//!   with optional confirmation-required badge), semibold single-line truncated title,
//!   on/off switch at the end of its 42×24 room (34×19 up to 100% UI scaling).
//! - Tier 2 (Status, `56..80` px): status symbol and optional single-line text (+ optional
//!   5-bar live level meter on the right edge when real audio level data is provided).
//! - Tier 3 (Ports, `84..` px): `max(in_ports.len(), out_ports.len()).max(1)` rows × 26 px + 8 px
//!   bottom padding. Input ports sit on the left edge, output ports on the right edge (15 px circles:
//!   filled when connected, colored ring when unconnected; 11.5 px labels inside the card).
//! - Settings (only on a card that has any): a bar across the foot of the card opens and closes
//!   them ([`card_drawer_bar`]). While they are open the card grows downward by one row for each
//!   setting, a label on the left and its field on the right ([`CardSettingsLayout`]). The first
//!   three tiers and the bar keep their places.

use crate::SegalTheme;
use crate::state_mark::{ItemMark, paint_mark_in};
use cpui::accesskit::Role;
use cpui::{Color, CursorIcon, Font, FontWeight, IconName, Key, LineCap, LineJoin, Path, Rect, Response, Sizing, StrokeStyle, Ui};

/// Default logical width of the visual node card body (graph px).
pub const CARD_WIDTH: f32 = 284.0;
/// Extra horizontal padding on each side of the node widget canvas so 15 px port circles
/// centered on `x = 0` and `x = CARD_WIDTH` never clip against the widget bounds.
pub const PORT_OVERHANG: f32 = 8.0;
/// Total logical width of the node widget canvas (`CARD_WIDTH + 2 * PORT_OVERHANG`).
pub const CARD_WIDGET_WIDTH: f32 = CARD_WIDTH + PORT_OVERHANG * 2.0;

/// Tier 1 header height.
pub const CARD_HEADER_HEIGHT: f32 = 54.0;
/// The middle of Tier 2, where the mark of the state and its words stand.
pub const STATUS_CENTER_Y: f32 = 67.5;
/// The middle of the mark, and its size.
const STATUS_MARK_X: f32 = 19.5;
const STATUS_MARK_SIZE: f32 = 13.0;
/// Where the words of the state start.
pub const STATUS_TEXT_X: f32 = 34.0;
/// Y start of the 1 px divider above Tier 3 ports.
pub const CARD_PORTS_DIVIDER_Y: f32 = 82.0;
/// Y start of Tier 3 port rows.
pub const CARD_PORTS_TOP: f32 = 84.0;
/// Height of each port row in Tier 3.
pub const PORT_ROW_HEIGHT: f32 = 26.0;
/// Bottom padding below the last port row.
pub const CARD_BOTTOM_PAD: f32 = 8.0;

/// Port circle diameter and radius (15 px diameter).
pub const PORT_DIAMETER: f32 = 15.0;
pub const PORT_RADIUS: f32 = PORT_DIAMETER * 0.5;
/// The space between the edge of the card and the name of a port.
const PORT_LABEL_INSET: f32 = 14.0;
/// Enlarged radius for compatible target ports while dragging a wire.
pub const PORT_RADIUS_COMPATIBLE: f32 = 9.0;

/// Header icon tile geometry (38×38 px, corner radius 11 px).
pub const ICON_TILE_X: f32 = 12.0;
pub const ICON_TILE_Y: f32 = 10.0;
pub const ICON_TILE_SIZE: f32 = 38.0;
pub const ICON_TILE_RADIUS: f32 = 11.0;

/// The room of the header's switch (42×24 px). With 4 px around it, it takes the press. The switch
/// itself is drawn smaller in it ([`toggle_track`]).
pub const TOGGLE_W: f32 = 42.0;
pub const TOGGLE_H: f32 = 24.0;
pub const TOGGLE_X: f32 = CARD_WIDTH - 12.0 - TOGGLE_W;
pub const TOGGLE_Y: f32 = 17.0;

/// Header title hit region in card-body coordinates.
pub const TITLE_X: f32 = 58.0;
pub const TITLE_Y: f32 = 12.0;
pub const TITLE_W: f32 = TOGGLE_X - TITLE_X - 8.0;
pub const TITLE_H: f32 = 32.0;

/// The bar at the foot of a card that opens and closes its settings. It is as wide as the card, so
/// it is easy to press on a graph drawn small.
pub const DRAWER_BAR_HEIGHT: f32 = 30.0;
/// How long the settings of a card take to open and to close, in seconds.
pub const DRAWER_SECONDS: f32 = 0.2;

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
    pub connected: bool,
    pub state: PortVisualState,
}

/// Complete domain-agnostic specification for painting one 3-tier node card.
#[derive(Clone, Debug)]
pub struct CardFrameSpec<'a> {
    pub width: f32,
    pub title: &'a str,
    pub icon_color: Color,
    /// For a kind of node that asks before it is switched on: whether the user has confirmed it. A
    /// shield over the corner of the icon's tile says so.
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
    /// The height the settings under the bar at the card's foot have now, 0 while they are closed.
    /// `None` for a card without settings, which has no bar.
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
}

/// The rows of settings under the bar of an opened card. The rows are drawn by the caller with
/// [`card_setting_row`], so that each field is a control of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardSettingsLayout {
    pub field_height: f32,
    /// The row under the settings, which leads to all of them.
    pub foot_height: f32,
    label_height: f32,
    /// The label sits above its field: large text leaves a field beside it too narrow.
    pub stacked: bool,
}

impl CardSettingsLayout {
    /// Space between the card's edge and a row's label or field.
    pub const INSET: f32 = 14.0;
    /// Space under the last row.
    pub const BOTTOM_PAD: f32 = 4.0;
    const FIELD: f32 = 30.0;
    const GAP: f32 = 10.0;
    const FOOT: f32 = 44.0;
    const LABEL_GAP: f32 = 8.0;
    /// The space of a switch: its track, and room around it to press.
    const SWITCH: f32 = 56.0;

    pub fn new(theme: &SegalTheme) -> Self {
        let scale = theme.ui_scaling_percent as f32 / 100.0;
        // Even heights keep centered text off half pixels, as in the theme's own controls.
        let even = |v: f32| (v * 0.5).round() * 2.0;
        let field_height = even((Self::FIELD * scale).max(24.0));
        let stacked = scale >= 1.25;
        let label_height = if stacked { (theme.typography.description * 1.5).round() } else { 0.0 };
        Self { field_height, foot_height: field_height + Self::FOOT - Self::FIELD, label_height, stacked }
    }

    pub fn row_height(&self, field: CardField) -> f32 {
        let label = if self.above(field) { self.label_height } else { 0.0 };
        self.field_height + label + Self::GAP
    }

    /// The height the settings `fields` add to a card.
    pub fn height(&self, fields: &[CardField]) -> f32 {
        let rows = fields.iter().map(|field| self.row_height(*field)).sum::<f32>();
        if fields.is_empty() { 0.0 } else { rows + self.foot_height + Self::BOTTOM_PAD }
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

    /// The theme for the fields of a card: compact controls that fit [`Self::field_height`]. The
    /// list of a field is as wide as the field, so its words are of the field's size too.
    pub fn field_theme(&self, base: cpui::Theme) -> cpui::Theme {
        cpui::Theme { control_height_sm: self.field_height, spacing: base.spacing.min(8.0), font_size: base.font_size_sm, secondary: base.muted, ..base }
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
    CARD_PORTS_TOP + rows * PORT_ROW_HEIGHT + CARD_BOTTOM_PAD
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

/// Paints a full 3-tier node card inside its `CARD_WIDGET_WIDTH × card_height` canvas.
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
    let h = card_height(spec.in_ports.len(), spec.out_ports.len()) + spec.settings.map_or(0.0, |rows| DRAWER_BAR_HEIGHT + rows);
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
    let fill = palette.surface;
    p.rounded(card_rect, CARD_RADIUS, border_color);
    let inner = Rect::new(ox + border_w, border_w, (width - border_w * 2.0).max(0.0), (h - border_w * 2.0).max(0.0));
    p.rounded(inner, (CARD_RADIUS - border_w).max(0.0), fill);
    // The tile and the glyph have the color of the kind of node on every card, paler on a stopped one.
    let tile = Rect::new(ox + ICON_TILE_X, ICON_TILE_Y, ICON_TILE_SIZE, ICON_TILE_SIZE);
    p.rounded(tile, ICON_TILE_RADIUS, spec.icon_color.alpha(0.16 * content_alpha.max(0.7)));
    draw_icon(p, (tile.x + tile.w * 0.5, tile.y + tile.h * 0.5), spec.icon_color.alpha(content_alpha.max(0.7)));

    // Over the lower right corner of the tile, on a round patch of the card's own ground.
    if let Some(confirmed) = spec.confirmed {
        let (x, y) = (tile.x + tile.w - 3.0, tile.y + tile.h - 3.0);
        // The lines of the shield are too thin on a graph drawn small, which has a disc for it.
        let patch = if spec.show_detail { 9.5 } else { 8.5 };
        if spec.show_detail || !confirmed {
            p.rounded(Rect::new(x - patch, y - patch, 2.0 * patch, 2.0 * patch), patch, fill);
        }
        if spec.show_detail {
            let (icon, color) = if confirmed { (IconName::ShieldCheck, palette.secondary_text) } else { (IconName::Shield, palette.state_warning) };
            p.icon(icon, Rect::new(x - 7.5, y - 7.5, 15.0, 15.0), color);
        } else if !confirmed {
            p.rounded(Rect::new(x - 7.0, y - 7.0, 14.0, 14.0), 7.0, palette.state_warning);
        }
    }

    // Title (theme subheading, 1-line truncated, follows UI scaling). It stays easy to read on a
    // stopped card.
    let title_font = Font::ui(theme.typography.subheading).weight(FontWeight::SEMIBOLD);
    let fitted_title = fit_identifier(p, title_font, spec.title, toggle_x - TITLE_X - 8.);
    let title_y = ((CARD_HEADER_HEIGHT - theme.typography.subheading) * 0.5).max(6.0);
    p.text(title_font, (ox + TITLE_X, title_y), &fitted_title, palette.text.alpha(content_alpha.max(0.76)));

    // The switch describes the saved setting even when the workflow is stopped.
    paint_card_toggle(p, ox + toggle_x, theme, spec.toggle_on, spec.show_detail, feedback.toggle);

    // Tier 2: the mark of the state and its words on one line (+ optional 5-bar level meter).
    let mark_color = spec.mark.color(theme);
    // A graph drawn small takes more of the same 24 px tier for the mark.
    let size = if spec.show_detail { STATUS_MARK_SIZE } else { STATUS_MARK_SIZE + 5. };
    let mark_at = (ox + STATUS_MARK_X - size / 2., STATUS_CENTER_Y - size / 2.);
    paint_mark_in(p, spec.mark, mark_color, mark_at, size, spec.turn);

    if spec.show_detail {
        let meter_reserve = if spec.level_meter.is_some() { 34.0 } else { 0.0 };
        let status_font = Font::ui(theme.typography.description);
        let status_max_w = (width - STATUS_TEXT_X - 12.0 - meter_reserve).max(40.0);
        let fitted_status = fit_text_width(p, status_font, spec.status_text, status_max_w);
        let status_color = match spec.mark {
            ItemMark::Attention | ItemMark::Failed => mark_color,
            ItemMark::Off => palette.secondary_text.alpha(content_alpha),
            ItemMark::Stopped | ItemMark::Starting | ItemMark::Running => palette.secondary_text,
        };
        let status_y = (STATUS_CENTER_Y - theme.typography.description * 0.55).max(CARD_HEADER_HEIGHT + 2.0);
        p.text(status_font, (ox + STATUS_TEXT_X, status_y), &fitted_status, status_color);

        if let Some(level) = spec.level_meter {
            paint_level_meter(
                p,
                ox + width - 12.0 - 26.0,
                61.0,
                level.clamp(0.0, 1.0),
                STATUS_ACTIVE_GREEN,
                palette.border,
            );
        }
    }

    if spec.hovered || spec.focused || spec.selected {
        p.rounded(Rect::new(ox + width - 5., 48., 3., 26.), 1.5, palette.focus);
    }
    if spec.show_detail {
        paint_card_divider(p, ox, CARD_PORTS_DIVIDER_Y, width, palette.border);
    }

    // Tier 3: Port rows (26 px each; input on left edge, output on right edge; 15 px circles).
    let port_font = Font::ui(theme.typography.description);
    let port_text_half = theme.typography.description * 0.55;
    for (idx, port) in spec.in_ports.iter().enumerate() {
        let (cx, cy) = port_center_widget(PortDirection::In, idx);
        paint_port_circle(p, (cx, cy), port, fill, content_alpha, palette.focus);
        if spec.show_detail {
            let label_alpha = match port.state {
                PortVisualState::Incompatible => INCOMPATIBLE_PORT_OPACITY,
                PortVisualState::Compatible | PortVisualState::KeyboardTarget => 1.0,
                PortVisualState::Normal => content_alpha,
            };
            let max_w = port_label_room(width, idx < spec.out_ports.len());
            let fitted = fit_identifier(p, port_font, port.label, max_w);
            p.text(port_font, (ox + PORT_LABEL_INSET, cy - port_text_half), &fitted, palette.secondary_text.alpha(label_alpha));
        }
    }
    for (idx, port) in spec.out_ports.iter().enumerate() {
        let (_, cy) = port_center_at(width, PortDirection::Out, idx);
        let cx = ox + width;
        paint_port_circle(p, (cx, cy), port, fill, content_alpha, palette.focus);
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
                (ox + width - PORT_LABEL_INSET - tw, cy - port_text_half),
                &fitted,
                palette.secondary_text.alpha(label_alpha),
            );
        }
    }
}

/// The room for the name of a port on a card that is `width` wide. A port on the other side of the
/// row, `opposite`, has its own name there.
pub fn port_label_room(width: f32, opposite: bool) -> f32 {
    if opposite { width * 0.44 } else { width - 2. * PORT_LABEL_INSET }
}

/// The line between two parts of a card that is `width` wide.
fn paint_card_divider(p: &mut cpui::Painter<'_>, x: f32, y: f32, width: f32, color: Color) {
    p.rect(Rect::new(x + 12.0, y, width - 24.0, 1.0), color.alpha(0.7));
}

/// The words of the bar that opens and closes a card's settings.
#[derive(Clone, Copy, Debug)]
pub struct DrawerWords<'a> {
    /// What a press does, and to which card: the accessible name.
    pub name: &'a str,
    pub title: &'a str,
    /// How many settings there are.
    pub count: &'a str,
}

/// The bar at the foot of a card that opens and closes its settings: their title, how many there
/// are, and a chevron that points where they go. Declare it in the card's own coordinates, at the
/// [`card_height`] of its ports. `grown` is how far the settings are open, from 0 to 1. Without
/// `detail` the graph is drawn too small for its words. `keyboard` makes it a stop of Tab. Answers
/// its response and whether it was pressed, with the pointer, the keyboard or assistive technology.
pub fn card_drawer_bar(ui: &mut Ui<'_>, theme: &SegalTheme, width: f32, grown: f32, words: DrawerWords<'_>, detail: bool, keyboard: bool) -> (Response, bool) {
    let palette = theme.palette;
    let mut canvas = ui.canvas(width, DRAWER_BAR_HEIGHT).aria_role(Role::Button).aria_label(words.name).rounded(theme.radii.small);
    if keyboard {
        canvas = canvas.keys(&[Key::Enter, Key::Space]);
    }
    let response = canvas.paint(|p| {
        let lit = p.response().hovered() || p.response().focused();
        let color = if lit { palette.text } else { palette.description_text };
        let middle = (width - 21.0, DRAWER_BAR_HEIGHT * 0.5);
        if detail {
            paint_card_divider(p, 0.0, 0.0, width, palette.border);
            let size = theme.typography.description.min(20.0);
            let font = Font::ui(size);
            let y = middle.1 - size * 0.6;
            let count_x = width - 36.0 - p.measure(font, words.count);
            let title = fit_text_width(p, font, words.title, count_x - 14.0 - 8.0);
            p.text(font, (14.0, y), &title, color);
            p.text(font, (count_x, y), words.count, palette.description_text);
        }
        // Few pixels are left of it at a small zoom: a larger and heavier mark stays a chevron.
        let (reach, half, stroke) = if detail { (2.2, 4.5, 1.6) } else { (3.6, 7.0, 3.2) };
        // It turns over as the settings open.
        let depth = reach * (1.0 - 2.0 * grown);
        let mut mark = Path::new();
        mark.move_to(middle.0 - half, middle.1 - depth).line_to(middle.0, middle.1 + depth).line_to(middle.0 + half, middle.1 - depth);
        p.stroke_path(&mark, StrokeStyle::new(stroke).cap(LineCap::Round).join(LineJoin::Round), color);
    });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    let keyed = keyboard && (ui.key_pressed_on(&response, Key::Enter) || ui.key_pressed_on(&response, Key::Space));
    let pressed = response.clicked() || keyed;
    (response, pressed)
}

/// The row under the settings of an opened card: `words` at its end lead to all of the node's
/// settings. `name` says which node's. Answers the response of the button.
pub fn card_settings_foot(ui: &mut Ui<'_>, layout: CardSettingsLayout, card_width: f32, words: &str, name: &str, keyboard: bool) -> Response {
    let mut response = None;
    ui.row().w(layout.row_width(card_width)).h(layout.foot_height).justify_end().items_center().children(|ui| {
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

    if zoom >= 0.45 {
        let tile = Rect::new(
            at.0 + ICON_TILE_X * zoom,
            at.1 + ICON_TILE_Y * zoom,
            ICON_TILE_SIZE * zoom,
            ICON_TILE_SIZE * zoom,
        );
        p.rounded(tile, ICON_TILE_RADIUS * zoom, icon_color.alpha(0.22));
        if zoom >= 0.70 {
            draw_icon(p, (tile.x + tile.w * 0.5, tile.y + tile.h * 0.5), icon_color.alpha(0.85));
        }
        let font = Font::ui((theme.typography.body * zoom).clamp(9.0, 28.0)).weight(FontWeight::SEMIBOLD);
        let fitted = fit_identifier(p, font, title, (TITLE_W * zoom).max(40.0));
        p.text(font, (at.0 + TITLE_X * zoom, at.1 + 19.0 * zoom), &fitted, palette.text.alpha(0.85));
    }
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
    card_bg: Color,
    card_alpha: f32,
    focus_color: Color,
) {
    let (r, alpha, filled) = match port.state {
        PortVisualState::Compatible => (PORT_RADIUS_COMPATIBLE, 1.0, true),
        PortVisualState::KeyboardTarget => (PORT_RADIUS_COMPATIBLE + 1.0, 1.0, true),
        PortVisualState::Incompatible => (PORT_RADIUS, INCOMPATIBLE_PORT_OPACITY, port.connected),
        PortVisualState::Normal => {
            (PORT_RADIUS, if port.connected { card_alpha.max(0.75) } else { card_alpha }, port.connected)
        }
    };
    let color = port.color.alpha(alpha);
    if port.state == PortVisualState::KeyboardTarget {
        let halo_r = r + 3.0;
        p.rounded(
            Rect::new(center.0 - halo_r, center.1 - halo_r, halo_r * 2.0, halo_r * 2.0),
            halo_r,
            focus_color.alpha(0.45),
        );
    }
    p.rounded(Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0), r, color);
    if !filled {
        let inner_r = (r - 2.4).max(2.0);
        p.rounded(Rect::new(center.0 - inner_r, center.1 - inner_r, inner_r * 2.0, inner_r * 2.0), inner_r, card_bg);
    }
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
        let mut theme = SegalTheme::dark_studio();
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
            // It ends 12 px from the card's edge, level with the middle of the icon's tile.
            assert!((track.x + track.w - (CARD_WIDTH - 12.)).abs() < 0.01, "{percent}%: {track:?}");
            assert!((track.y + track.h * 0.5 - (ICON_TILE_Y + ICON_TILE_SIZE * 0.5)).abs() < 0.01, "{percent}%: {track:?}");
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
            assert_eq!(port_center_at(w, PortDirection::Out, 1), (w, 123.));
            assert_eq!(hit_test_at(w, w - 2., 123., 1, 2), CardHitZone::Port { dir: PortDirection::Out, index: 1 });
            assert_eq!(hit_test_at(w, w - 24., 24., 1, 2), CardHitZone::Toggle);
        }
    }

    #[test]
    fn card_height_scales_strictly_with_port_rows_only() {
        assert_eq!(card_height(0, 1), 118.0);
        assert_eq!(card_height(1, 1), 118.0);
        assert_eq!(card_height(2, 0), 144.0);
        assert_eq!(card_height(1, 2), 144.0);
        assert_eq!(card_height(0, 0), 118.0);
    }

    #[test]
    fn port_centers_align_to_card_edges_and_hit_zones_prioritize_ports_then_toggle_then_title() {
        assert_eq!(port_center_local(PortDirection::In, 0), (0.0, 97.0));
        assert_eq!(port_center_local(PortDirection::In, 1), (0.0, 123.0));
        assert_eq!(port_center_local(PortDirection::Out, 0), (CARD_WIDTH, 97.0));
        assert_eq!(port_center_local(PortDirection::Out, 1), (CARD_WIDTH, 123.0));

        assert_eq!(hit_test_card(2.0, 97.0, 1, 1), CardHitZone::Port { dir: PortDirection::In, index: 0 });
        assert_eq!(
            hit_test_card(CARD_WIDTH - 2.0, 123.0, 1, 2),
            CardHitZone::Port { dir: PortDirection::Out, index: 1 }
        );
        assert_eq!(hit_test_card(TOGGLE_X + 10.0, TOGGLE_Y + 10.0, 1, 1), CardHitZone::Toggle);
        assert_eq!(hit_test_card(TITLE_X + 20.0, TITLE_Y + 12.0, 1, 1), CardHitZone::Title);
        assert_eq!(hit_test_card(120.0, 66.0, 1, 1), CardHitZone::Body);

        // When hit radii of two adjacent input ports (y=97 and y=123) overlap at (1, 115),
        // the closer port (index 1, dist 8.1) must win over index 0 (dist 18.0).
        assert_eq!(hit_test_card(1.0, 115.0, 2, 0), CardHitZone::Port { dir: PortDirection::In, index: 1 });
    }

    const FIELDS: [CardField; 3] = [CardField::Switch, CardField::Number, CardField::Words];

    fn scaled(percent: i64) -> SegalTheme {
        SegalTheme::dark_studio().with_ui_scaling(percent)
    }

    #[test]
    fn the_settings_add_the_height_of_their_rows_and_none_when_there_are_none() {
        let layout = CardSettingsLayout::new(&scaled(100));
        assert_eq!(layout.height(&[]), 0.0);
        // Rows of 40 px, and under them the one that leads to all settings.
        assert_eq!((layout.field_height, layout.foot_height), (30.0, 44.0));
        assert_eq!(layout.height(&FIELDS), 3.0 * 40.0 + 44.0 + CardSettingsLayout::BOTTOM_PAD);
    }

    #[test]
    fn every_field_leaves_room_for_its_label_and_is_large_enough_to_press() {
        for percent in [75, 100, 125, 150, 200] {
            let layout = CardSettingsLayout::new(&scaled(percent));
            for (width, kind) in [220.0, CARD_WIDTH, 720.0].into_iter().flat_map(|width| FIELDS.map(|kind| (width, kind))) {
                let what = format!("{kind:?} at {percent}% in {width}");
                let label = layout.row_width(width) - layout.field_width(width, kind);
                assert!(if layout.above(kind) { label == 0.0 && layout.label_height >= 12.0 } else { label >= 72.0 }, "{what}: {label}");
                assert!(layout.field_height >= 24.0 && layout.row_height(kind) >= layout.field_height + CardSettingsLayout::GAP, "{what}");
            }
        }
    }

    #[test]
    fn large_text_puts_the_label_above_a_field_but_not_above_a_switch() {
        let (small, large) = (CardSettingsLayout::new(&scaled(100)), CardSettingsLayout::new(&scaled(125)));
        for kind in FIELDS {
            let taller = large.row_height(kind) - large.field_height > small.row_height(kind) - small.field_height;
            assert_eq!(taller, kind != CardField::Switch, "{kind:?}");
        }
        assert_eq!(large.field_width(CARD_WIDTH, CardField::Words), large.row_width(CARD_WIDTH));
    }

    #[test]
    fn the_bar_stands_under_the_ports_and_leaves_the_next_card_its_room() {
        for (ins, outs) in [(0, 1), (2, 1), (1, 3)] {
            let last = port_center_local(PortDirection::In, ins.max(outs) - 1).1;
            assert!(card_height(ins, outs) >= last + PORT_RADIUS_COMPATIBLE, "the circle of a port stays clear of the bar");
        }
        // Two cards one row of the templates apart do not meet.
        assert!(card_height(1, 1) + DRAWER_BAR_HEIGHT < 150.0);
    }
}
