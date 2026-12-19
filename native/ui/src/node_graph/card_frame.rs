//! Generic 3-tier variable-height node card frame and port geometry.
//!
//! ## Segal extraction boundary (Decision #3)
//! This module deliberately imports **zero** ASTAROT domain types (`astarot_core`, `astarot_i18n`,
//! route switches, config keys). It depends only on `cpui` and `segal_cpui`, defining the exact
//! type and layout contract that can move cleanly into `native/segal-cpui` once approved.
//!
//! Layout specification (screen rules):
//! - Fixed card body width: `CARD_WIDTH = 284.0` px (plus `PORT_OVERHANG = 8.0` px on left/right
//!   inside the widget canvas so 15 px port circles sit centered on the card edges without clipping).
//! - Tier 1 (Header, `0..54` px): 38×38 rounded-11 icon tile (16% tint + kind-color line glyph,
//!   with optional confirmation-required badge), 14.5 px semibold single-line truncated title,
//!   42×24 on/off toggle pill.
//! - Tier 2 (Status, `56..80` px): 7 px status dot + 11.5 px single-line status text (+ optional
//!   5-bar live level meter on the right edge when real audio level data is provided).
//! - Tier 3 (Ports, `84..` px): `max(in_ports.len(), out_ports.len()).max(1)` rows × 26 px + 8 px
//!   bottom padding. Input ports sit on the left edge, output ports on the right edge (15 px circles:
//!   filled when connected, colored ring when unconnected; 11.5 px labels inside the card).

use cpui::{Color, FillRule, Font, FontWeight, LineCap, LineJoin, Path, Rect, StrokeStyle};
use segal_cpui::SegalTheme;

/// Fixed logical width of the visual node card body (graph px).
pub const CARD_WIDTH: f32 = 284.0;
/// Extra horizontal padding on each side of the node widget canvas so 15 px port circles
/// centered on `x = 0` and `x = CARD_WIDTH` never clip against the widget bounds.
pub const PORT_OVERHANG: f32 = 8.0;
/// Total logical width of the node widget canvas (`CARD_WIDTH + 2 * PORT_OVERHANG`).
pub const CARD_WIDGET_WIDTH: f32 = CARD_WIDTH + PORT_OVERHANG * 2.0;

/// Tier 1 header height.
pub const CARD_HEADER_HEIGHT: f32 = 54.0;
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
/// Enlarged radius for compatible target ports while dragging a wire.
pub const PORT_RADIUS_COMPATIBLE: f32 = 9.0;

/// Header icon tile geometry (38×38 px, corner radius 11 px).
pub const ICON_TILE_X: f32 = 12.0;
pub const ICON_TILE_Y: f32 = 10.0;
pub const ICON_TILE_SIZE: f32 = 38.0;
pub const ICON_TILE_RADIUS: f32 = 11.0;

/// Header toggle switch geometry (42×24 px).
pub const TOGGLE_W: f32 = 42.0;
pub const TOGGLE_H: f32 = 24.0;
pub const TOGGLE_X: f32 = CARD_WIDTH - 12.0 - TOGGLE_W;
pub const TOGGLE_Y: f32 = 17.0;

/// Header title hit region in card-body coordinates.
pub const TITLE_X: f32 = 58.0;
pub const TITLE_Y: f32 = 12.0;
pub const TITLE_W: f32 = TOGGLE_X - TITLE_X - 8.0;
pub const TITLE_H: f32 = 32.0;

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

/// Semantic status tone for Tier 2's 7 px status dot and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardStatusTone {
    Active,
    Warning,
    Inactive,
}

/// Vector icon glyph drawn inside the 38×38 header tile (1.6 px line art).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardIconGlyph {
    Mic,
    SpeakerListen,
    TextInput,
    Ocr,
    Asr,
    Translate,
    Glossary,
    VoiceChanger,
    TalkAi,
    Voicevox,
    Irodori,
    Caption,
    Chatbox,
    VirtualMic,
    SpeakerOut,
    SubtitleFile,
    Plugin,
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
    pub title: &'a str,
    pub icon_glyph: CardIconGlyph,
    pub icon_color: Color,
    /// Small confirmation-required shield badge on the icon tile (without altering card height).
    pub needs_confirm_badge: bool,
    pub toggle_on: bool,
    /// Renders card contents at 52% opacity when the node is stopped or off.
    pub inactive_dimmed: bool,
    pub selected: bool,
    pub multi_selected: bool,
    pub hovered: bool,
    pub focused: bool,
    pub show_detail: bool,
    pub status_tone: CardStatusTone,
    pub status_text: &'a str,
    /// Real live audio level `0.0..=1.0`, if available; `None` hides the 5-bar meter.
    pub level_meter: Option<f32>,
    pub in_ports: &'a [CardPortSpec<'a>],
    pub out_ports: &'a [CardPortSpec<'a>],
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
    let x = match dir {
        PortDirection::In => 0.0,
        PortDirection::Out => CARD_WIDTH,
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
    // 1. Port circles get priority with a generous 18 px hit radius; pick the closest port when hit circles overlap.
    const PORT_HIT_RADIUS: f32 = 18.0;
    let mut best_port: Option<(f32, PortDirection, usize)> = None;
    for i in 0..in_count {
        let (px, py) = port_center_local(PortDirection::In, i);
        let d = (card_x - px).hypot(card_y - py);
        if d <= PORT_HIT_RADIUS && best_port.is_none_or(|(bd, ..)| d < bd) {
            best_port = Some((d, PortDirection::In, i));
        }
    }
    for i in 0..out_count {
        let (px, py) = port_center_local(PortDirection::Out, i);
        let d = (card_x - px).hypot(card_y - py);
        if d <= PORT_HIT_RADIUS && best_port.is_none_or(|(bd, ..)| d < bd) {
            best_port = Some((d, PortDirection::Out, i));
        }
    }
    if let Some((_, dir, index)) = best_port {
        return CardHitZone::Port { dir, index };
    }

    // 2. Header toggle pill (with 4 px vertical comfort padding).
    if card_x >= TOGGLE_X - 4.0
        && card_x <= TOGGLE_X + TOGGLE_W + 4.0
        && card_y >= TOGGLE_Y - 4.0
        && card_y <= TOGGLE_Y + TOGGLE_H + 4.0
    {
        return CardHitZone::Toggle;
    }

    // 3. Header title region (single click starts inline rename).
    if card_x >= TITLE_X
        && card_x <= TITLE_X + TITLE_W
        && card_y >= TITLE_Y
        && card_y <= TITLE_Y + TITLE_H
    {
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

/// Paints a full 3-tier node card inside its `CARD_WIDGET_WIDTH × card_height` canvas.
pub fn paint_card_frame(p: &mut cpui::Painter<'_>, theme: &SegalTheme, spec: &CardFrameSpec<'_>) {
    let palette = theme.palette;
    let h = card_height(spec.in_ports.len(), spec.out_ports.len());
    let ox = PORT_OVERHANG;
    let card_rect = Rect::new(ox, 0.0, CARD_WIDTH, h);
    let content_alpha = if spec.inactive_dimmed { INACTIVE_OPACITY } else { 1.0 };

    // Outer 2 px selection halo ring when selected or multi-selected.
    if spec.selected || spec.multi_selected {
        let ring_color = palette.primary.alpha(if spec.selected { 0.34 } else { 0.24 });
        let ring = Rect::new(ox - 2.0, 0.0, CARD_WIDTH + 4.0, h);
        p.rounded(ring, CARD_RADIUS + 1.5, ring_color);
    }

    // Card border + inner fill.
    let border_color = if spec.focused {
        palette.focus
    } else if spec.selected || spec.multi_selected {
        palette.primary
    } else if spec.hovered {
        palette.field_border
    } else {
        palette.border
    };
    let border_w = if spec.selected || spec.focused || spec.multi_selected { 2.0 } else { 1.0 };
    let fill = if spec.selected || spec.hovered {
        palette.surface_elevated
    } else {
        palette.surface
    };
    p.rounded(card_rect, CARD_RADIUS, border_color);
    let inner = Rect::new(
        ox + border_w,
        border_w,
        (CARD_WIDTH - border_w * 2.0).max(0.0),
        (h - border_w * 2.0).max(0.0),
    );
    p.rounded(inner, (CARD_RADIUS - border_w).max(0.0), fill);

    // Tier 1: Icon tile (38×38, radius 11) + Title (14.5 px semibold) + Toggle (42×24).
    let tile_rect = Rect::new(ox + ICON_TILE_X, ICON_TILE_Y, ICON_TILE_SIZE, ICON_TILE_SIZE);
    p.rounded(tile_rect, ICON_TILE_RADIUS, spec.icon_color.alpha(0.16 * content_alpha));
    if spec.show_detail {
        draw_kind_icon(
            p,
            spec.icon_glyph,
            (ox + ICON_TILE_X + ICON_TILE_SIZE * 0.5, ICON_TILE_Y + ICON_TILE_SIZE * 0.5),
            spec.icon_color.alpha(content_alpha),
        );
    }

    // Confirmation-required indicator badge on bottom-right corner of the icon tile (0 px height impact).
    if spec.needs_confirm_badge {
        let bx = ox + ICON_TILE_X + ICON_TILE_SIZE - 5.0;
        let by = ICON_TILE_Y + ICON_TILE_SIZE - 5.0;
        let badge_r = 6.5;
        p.rounded(
            Rect::new(bx - badge_r - 1.0, by - badge_r - 1.0, (badge_r + 1.0) * 2.0, (badge_r + 1.0) * 2.0),
            badge_r + 1.0,
            fill,
        );
        p.rounded(
            Rect::new(bx - badge_r, by - badge_r, badge_r * 2.0, badge_r * 2.0),
            badge_r,
            palette.state_warning.alpha(if spec.inactive_dimmed { 0.85 } else { 1.0 }),
        );
        if spec.show_detail {
            // Crisp exclamation mark inside the confirmation badge.
            let mark_color = palette.canvas;
            p.rect(Rect::new(bx - 0.9, by - 3.8, 1.8, 4.4), mark_color);
            p.rect(Rect::new(bx - 0.9, by + 1.8, 1.8, 1.8), mark_color);
        }
    }

    // Title (theme subheading semibold, 1-line truncated, follows UI scaling).
    let title_font = Font::ui(theme.typography.subheading).weight(FontWeight::SEMIBOLD);
    let fitted_title = fit_text_width(p, title_font, spec.title, TITLE_W);
    let title_y = ((CARD_HEADER_HEIGHT - theme.typography.subheading) * 0.5).max(6.0);
    p.text(
        title_font,
        (ox + TITLE_X, title_y),
        &fitted_title,
        palette.text.alpha(content_alpha),
    );

    // Toggle switch (42×24 px) — simplified to single pill below LOD threshold for CPU budget.
    if spec.show_detail {
        paint_card_toggle(
            p,
            ox + TOGGLE_X,
            TOGGLE_Y,
            spec.toggle_on,
            content_alpha,
            palette.primary,
            palette.field_border,
            palette.canvas,
            palette.text,
        );
    } else {
        let pill_c = if spec.toggle_on {
            palette.primary.alpha(content_alpha)
        } else {
            palette.border.alpha(0.75)
        };
        p.rounded(Rect::new(ox + TOGGLE_X, TOGGLE_Y, TOGGLE_W, TOGGLE_H), TOGGLE_H * 0.5, pill_c);
    }

    // Tier 2: 7 px status dot + 11.5 px status 1-line (+ optional 5-bar level meter).
    let dot_color = match spec.status_tone {
        CardStatusTone::Active => STATUS_ACTIVE_GREEN,
        CardStatusTone::Warning => palette.state_warning,
        CardStatusTone::Inactive => palette.secondary_text.alpha(content_alpha),
    };
    let dot_cx = ox + 15.5;
    let dot_cy = 67.5;
    p.rounded(Rect::new(dot_cx - 3.5, dot_cy - 3.5, 7.0, 7.0), 3.5, dot_color);

    if spec.show_detail {
        let meter_reserve = if spec.level_meter.is_some() { 34.0 } else { 0.0 };
        let status_font = Font::ui(theme.typography.description);
        let status_max_w = (CARD_WIDTH - 26.0 - 12.0 - meter_reserve).max(40.0);
        let fitted_status = fit_text_width(p, status_font, spec.status_text, status_max_w);
        let status_color = match spec.status_tone {
            CardStatusTone::Warning => palette.state_warning,
            CardStatusTone::Active => palette.secondary_text,
            CardStatusTone::Inactive => palette.secondary_text.alpha(content_alpha),
        };
        let status_y = (dot_cy - theme.typography.description * 0.55).max(CARD_HEADER_HEIGHT + 2.0);
        p.text(status_font, (ox + 26.0, status_y), &fitted_status, status_color);

        if let Some(level) = spec.level_meter {
            paint_level_meter(p, ox + CARD_WIDTH - 12.0 - 26.0, 61.0, level.clamp(0.0, 1.0), STATUS_ACTIVE_GREEN, palette.border);
        }
    }

    // Subtle hairline divider between Tier 2 and Tier 3.
    p.rect(
        Rect::new(ox + 1.0, CARD_PORTS_DIVIDER_Y, CARD_WIDTH - 2.0, 1.0),
        palette.border.alpha(0.55),
    );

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
            let max_w = CARD_WIDTH * 0.44;
            let fitted = fit_text_width(p, port_font, port.label, max_w);
            p.text(port_font, (ox + 14.0, cy - port_text_half), &fitted, palette.secondary_text.alpha(label_alpha));
        }
    }
    for (idx, port) in spec.out_ports.iter().enumerate() {
        let (cx, cy) = port_center_widget(PortDirection::Out, idx);
        paint_port_circle(p, (cx, cy), port, fill, content_alpha, palette.focus);
        if spec.show_detail {
            let label_alpha = match port.state {
                PortVisualState::Incompatible => INCOMPATIBLE_PORT_OPACITY,
                PortVisualState::Compatible | PortVisualState::KeyboardTarget => 1.0,
                PortVisualState::Normal => content_alpha,
            };
            let max_w = CARD_WIDTH * 0.44;
            let fitted = fit_text_width(p, port_font, port.label, max_w);
            let tw = p.measure(port_font, &fitted);
            p.text(
                port_font,
                (ox + CARD_WIDTH - 14.0 - tw, cy - port_text_half),
                &fitted,
                palette.secondary_text.alpha(label_alpha),
            );
        }
    }
}

/// Paints a translucent dashed-border ghost preview card for Placement Mode (snapped to 10 px grid).
pub fn paint_ghost_card(
    p: &mut cpui::Painter<'_>,
    theme: &SegalTheme,
    at: (f32, f32),
    zoom: f32,
    title: &str,
    icon_glyph: CardIconGlyph,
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
            draw_kind_icon(p, icon_glyph, (tile.x + tile.w * 0.5, tile.y + tile.h * 0.5), icon_color.alpha(0.85));
        }
        let font = Font::ui((theme.typography.body * zoom).clamp(9.0, 28.0)).weight(FontWeight::SEMIBOLD);
        let fitted = fit_text_width(p, font, title, (TITLE_W * zoom).max(40.0));
        p.text(font, (at.0 + TITLE_X * zoom, at.1 + 19.0 * zoom), &fitted, palette.text.alpha(0.85));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_card_toggle(
    p: &mut cpui::Painter<'_>,
    x: f32,
    y: f32,
    on: bool,
    alpha: f32,
    primary: Color,
    border: Color,
    canvas_bg: Color,
    knob_color: Color,
) {
    let track_bg = if on { primary.alpha(alpha) } else { canvas_bg.alpha(0.95) };
    let track_border = if on { primary.alpha(alpha) } else { border.alpha(0.85) };
    p.rounded(Rect::new(x, y, TOGGLE_W, TOGGLE_H), TOGGLE_H * 0.5, track_border);
    p.rounded(
        Rect::new(x + 1.0, y + 1.0, TOGGLE_W - 2.0, TOGGLE_H - 2.0),
        (TOGGLE_H - 2.0) * 0.5,
        track_bg,
    );
    let knob_d = 18.0;
    let knob_x = if on { x + TOGGLE_W - knob_d - 3.0 } else { x + 3.0 };
    let knob_y = y + (TOGGLE_H - knob_d) * 0.5;
    p.rounded(
        Rect::new(knob_x, knob_y, knob_d, knob_d),
        knob_d * 0.5,
        if on { knob_color.alpha(alpha.max(0.72)) } else { knob_color.alpha(0.65) },
    );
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
        PortVisualState::Normal => (PORT_RADIUS, if port.connected { card_alpha.max(0.75) } else { card_alpha }, port.connected),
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
        p.rounded(
            Rect::new(center.0 - inner_r, center.1 - inner_r, inner_r * 2.0, inner_r * 2.0),
            inner_r,
            card_bg,
        );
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
    if p.measure(font, s) <= max_width {
        return s.to_owned();
    }
    let ellipsis = "…";
    let ellipsis_w = p.measure(font, ellipsis);
    let budget = (max_width - ellipsis_w).max(0.0);
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        let next = idx + ch.len_utf8();
        if p.measure(font, &s[..next]) > budget {
            break;
        }
        end = next;
    }
    format!("{}{ellipsis}", &s[..end])
}

/// Draws a crisp 18×18 geometric line icon centered at `(cx, cy)` (1.6 px rounded strokes).
pub fn draw_kind_icon(p: &mut cpui::Painter<'_>, glyph: CardIconGlyph, center: (f32, f32), color: Color) {
    let (cx, cy) = center;
    let stroke = StrokeStyle::new(1.6).cap(LineCap::Round).join(LineJoin::Round);
    let mut path = Path::new();
    match glyph {
        CardIconGlyph::Mic => {
            // Capsule + stand arc + stem.
            p.rounded(Rect::new(cx - 3.2, cy - 8.0, 6.4, 10.0), 3.2, color.alpha(0.25));
            let mut cap = Path::new();
            cap.move_to(cx - 3.2, cy - 5.0)
                .line_to(cx - 3.2, cy - 1.0)
                .line_to(cx + 3.2, cy - 1.0)
                .line_to(cx + 3.2, cy - 5.0)
                .close();
            p.stroke_path(&cap, stroke, color);
            path.move_to(cx - 6.0, cy - 1.5)
                .cubic_to(cx - 6.0, cy + 4.5, cx + 6.0, cy + 4.5, cx + 6.0, cy - 1.5)
                .move_to(cx, cy + 3.5)
                .line_to(cx, cy + 7.5)
                .move_to(cx - 3.5, cy + 7.5)
                .line_to(cx + 3.5, cy + 7.5);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::SpeakerListen => {
            // Speaker cone + two sound waves.
            path.move_to(cx - 7.5, cy - 2.5)
                .line_to(cx - 4.0, cy - 2.5)
                .line_to(cx, cy - 6.0)
                .line_to(cx, cy + 6.0)
                .line_to(cx - 4.0, cy + 2.5)
                .line_to(cx - 7.5, cy + 2.5)
                .close()
                .move_to(cx + 3.0, cy - 3.0)
                .cubic_to(cx + 5.2, cy - 1.0, cx + 5.2, cy + 1.0, cx + 3.0, cy + 3.0)
                .move_to(cx + 5.5, cy - 5.5)
                .cubic_to(cx + 8.5, cy - 2.0, cx + 8.5, cy + 2.0, cx + 5.5, cy + 5.5);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::TextInput => {
            // Compact keyboard frame + cursor bar.
            path.move_to(cx - 8.0, cy - 5.0)
                .line_to(cx + 8.0, cy - 5.0)
                .line_to(cx + 8.0, cy + 5.0)
                .line_to(cx - 8.0, cy + 5.0)
                .close()
                .move_to(cx - 5.0, cy - 1.5)
                .line_to(cx - 2.5, cy - 1.5)
                .move_to(cx - 0.5, cy - 1.5)
                .line_to(cx + 2.0, cy - 1.5)
                .move_to(cx + 4.0, cy - 1.5)
                .line_to(cx + 5.5, cy - 1.5)
                .move_to(cx - 4.0, cy + 2.0)
                .line_to(cx + 4.0, cy + 2.0);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Ocr => {
            // Viewfinder brackets + text line.
            path.move_to(cx - 7.5, cy - 3.5)
                .line_to(cx - 7.5, cy - 7.0)
                .line_to(cx - 3.5, cy - 7.0)
                .move_to(cx + 3.5, cy - 7.0)
                .line_to(cx + 7.5, cy - 7.0)
                .line_to(cx + 7.5, cy - 3.5)
                .move_to(cx - 7.5, cy + 3.5)
                .line_to(cx - 7.5, cy + 7.0)
                .line_to(cx - 3.5, cy + 7.0)
                .move_to(cx + 3.5, cy + 7.0)
                .line_to(cx + 7.5, cy + 7.0)
                .line_to(cx + 7.5, cy + 3.5)
                .move_to(cx - 4.0, cy)
                .line_to(cx + 4.0, cy);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Asr => {
            // Five vertical waveform bars.
            for (dx, half_h) in [(-6.4, 2.5), (-3.2, 6.0), (0.0, 8.0), (3.2, 5.0), (6.4, 3.0)] {
                path.move_to(cx + dx, cy - half_h).line_to(cx + dx, cy + half_h);
            }
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Translate => {
            // Bidirectional horizontal arrows.
            path.move_to(cx - 7.0, cy - 3.0)
                .line_to(cx + 7.0, cy - 3.0)
                .line_to(cx + 3.5, cy - 6.5)
                .move_to(cx + 7.0, cy - 3.0)
                .line_to(cx + 3.5, cy + 0.5)
                .move_to(cx + 7.0, cy + 3.5)
                .line_to(cx - 7.0, cy + 3.5)
                .line_to(cx - 3.5, cy)
                .move_to(cx - 7.0, cy + 3.5)
                .line_to(cx - 3.5, cy + 7.0);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Glossary => {
            // Open book / dictionary pages.
            path.move_to(cx, cy - 5.5)
                .line_to(cx, cy + 6.5)
                .move_to(cx, cy - 5.5)
                .cubic_to(cx - 3.0, cy - 7.0, cx - 6.0, cy - 7.0, cx - 7.5, cy - 5.5)
                .line_to(cx - 7.5, cy + 5.5)
                .cubic_to(cx - 5.0, cy + 4.5, cx - 2.0, cy + 5.0, cx, cy + 6.5)
                .move_to(cx, cy - 5.5)
                .cubic_to(cx + 3.0, cy - 7.0, cx + 6.0, cy - 7.0, cx + 7.5, cy - 5.5)
                .line_to(cx + 7.5, cy + 5.5)
                .cubic_to(cx + 5.0, cy + 4.5, cx + 2.0, cy + 5.0, cx, cy + 6.5);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::VoiceChanger => {
            // Three audio mixer sliders.
            for (dx, knob_y) in [(-5.5, -2.5), (0.0, 2.5), (5.5, -1.5)] {
                path.move_to(cx + dx, cy - 7.0).line_to(cx + dx, cy + 7.0);
                p.rounded(Rect::new(cx + dx - 2.0, cy + knob_y - 2.0, 4.0, 4.0), 2.0, color);
            }
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::TalkAi => {
            // Four-point sparkle star.
            path.move_to(cx, cy - 8.0)
                .cubic_to(cx + 1.0, cy - 1.5, cx + 1.5, cy - 1.0, cx + 8.0, cy)
                .cubic_to(cx + 1.5, cy + 1.0, cx + 1.0, cy + 1.5, cx, cy + 8.0)
                .cubic_to(cx - 1.0, cy + 1.5, cx - 1.5, cy + 1.0, cx - 8.0, cy)
                .cubic_to(cx - 1.5, cy - 1.0, cx - 1.0, cy - 1.5, cx, cy - 8.0)
                .close();
            p.fill_path(&path, FillRule::NonZero, color.alpha(0.25));
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Voicevox => {
            // Speech bubble with waveform bars inside.
            path.move_to(cx - 7.0, cy - 5.5)
                .line_to(cx + 7.0, cy - 5.5)
                .line_to(cx + 7.0, cy + 3.5)
                .line_to(cx - 1.0, cy + 3.5)
                .line_to(cx - 5.0, cy + 7.0)
                .line_to(cx - 5.0, cy + 3.5)
                .line_to(cx - 7.0, cy + 3.5)
                .close()
                .move_to(cx - 3.0, cy - 1.0)
                .line_to(cx - 3.0, cy + 0.5)
                .move_to(cx, cy - 2.8)
                .line_to(cx, cy + 1.5)
                .move_to(cx + 3.0, cy - 1.5)
                .line_to(cx + 3.0, cy + 0.8);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Irodori => {
            // Music/voice note with curved wave.
            path.move_to(cx - 2.0, cy + 5.0)
                .line_to(cx - 2.0, cy - 6.0)
                .line_to(cx + 6.0, cy - 7.5)
                .line_to(cx + 6.0, cy + 3.0);
            p.stroke_path(&path, stroke, color);
            p.rounded(Rect::new(cx - 6.2, cy + 2.5, 5.2, 4.4), 2.2, color);
            p.rounded(Rect::new(cx + 1.8, cy + 0.8, 5.2, 4.4), 2.2, color);
        }
        CardIconGlyph::Caption => {
            // Subtitle frame with two caption lines at bottom.
            path.move_to(cx - 8.0, cy - 5.5)
                .line_to(cx + 8.0, cy - 5.5)
                .line_to(cx + 8.0, cy + 5.5)
                .line_to(cx - 8.0, cy + 5.5)
                .close()
                .move_to(cx - 5.0, cy + 0.5)
                .line_to(cx + 2.0, cy + 0.5)
                .move_to(cx - 5.0, cy + 3.2)
                .line_to(cx + 5.0, cy + 3.2);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Chatbox => {
            // Chat bubble with send arrow.
            path.move_to(cx - 7.5, cy - 1.0)
                .line_to(cx + 7.5, cy - 6.0)
                .line_to(cx + 2.0, cy + 7.0)
                .line_to(cx - 1.0, cy + 1.0)
                .close()
                .move_to(cx - 1.0, cy + 1.0)
                .line_to(cx + 7.5, cy - 6.0);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::VirtualMic => {
            // Audio jack / virtual cable routing.
            path.move_to(cx - 7.0, cy - 4.0)
                .line_to(cx - 2.0, cy - 4.0)
                .cubic_to(cx + 2.0, cy - 4.0, cx - 2.0, cy + 4.0, cx + 2.0, cy + 4.0)
                .line_to(cx + 7.0, cy + 4.0)
                .move_to(cx + 4.5, cy + 1.5)
                .line_to(cx + 7.0, cy + 4.0)
                .line_to(cx + 4.5, cy + 6.5);
            p.stroke_path(&path, stroke, color);
            p.rounded(Rect::new(cx - 8.5, cy - 6.0, 4.0, 4.0), 2.0, color);
        }
        CardIconGlyph::SpeakerOut => {
            // Headphone / speaker monitor arc.
            path.move_to(cx - 6.5, cy + 2.0)
                .line_to(cx - 6.5, cy - 1.0)
                .cubic_to(cx - 6.5, cy - 7.5, cx + 6.5, cy - 7.5, cx + 6.5, cy - 1.0)
                .line_to(cx + 6.5, cy + 2.0);
            p.stroke_path(&path, stroke, color);
            p.rounded(Rect::new(cx - 8.2, cy + 0.5, 3.6, 6.2), 1.5, color);
            p.rounded(Rect::new(cx + 4.6, cy + 0.5, 3.6, 6.2), 1.5, color);
        }
        CardIconGlyph::SubtitleFile => {
            // Document outline with folded corner and text lines.
            path.move_to(cx - 5.5, cy - 7.5)
                .line_to(cx + 2.0, cy - 7.5)
                .line_to(cx + 6.0, cy - 3.5)
                .line_to(cx + 6.0, cy + 7.5)
                .line_to(cx - 5.5, cy + 7.5)
                .close()
                .move_to(cx + 2.0, cy - 7.5)
                .line_to(cx + 2.0, cy - 3.5)
                .line_to(cx + 6.0, cy - 3.5)
                .move_to(cx - 3.0, cy)
                .line_to(cx + 3.2, cy)
                .move_to(cx - 3.0, cy + 3.2)
                .line_to(cx + 2.2, cy + 3.2);
            p.stroke_path(&path, stroke, color);
        }
        CardIconGlyph::Plugin => {
            // Electric plug icon.
            path.move_to(cx - 3.0, cy - 7.5)
                .line_to(cx - 3.0, cy - 3.0)
                .move_to(cx + 3.0, cy - 7.5)
                .line_to(cx + 3.0, cy - 3.0)
                .move_to(cx - 5.5, cy - 3.0)
                .line_to(cx + 5.5, cy - 3.0)
                .line_to(cx + 5.5, cy + 0.5)
                .cubic_to(cx + 5.5, cy + 4.5, cx - 5.5, cy + 4.5, cx - 5.5, cy + 0.5)
                .close()
                .move_to(cx, cy + 4.0)
                .line_to(cx, cy + 7.5);
            p.stroke_path(&path, stroke, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        assert_eq!(
            hit_test_card(2.0, 97.0, 1, 1),
            CardHitZone::Port { dir: PortDirection::In, index: 0 }
        );
        assert_eq!(
            hit_test_card(CARD_WIDTH - 2.0, 123.0, 1, 2),
            CardHitZone::Port { dir: PortDirection::Out, index: 1 }
        );
        assert_eq!(hit_test_card(TOGGLE_X + 10.0, TOGGLE_Y + 10.0, 1, 1), CardHitZone::Toggle);
        assert_eq!(hit_test_card(TITLE_X + 20.0, TITLE_Y + 12.0, 1, 1), CardHitZone::Title);
        assert_eq!(hit_test_card(120.0, 66.0, 1, 1), CardHitZone::Body);

        // When hit radii of two adjacent input ports (y=97 and y=123) overlap at (1, 115),
        // the closer port (index 1, dist 8.1) must win over index 0 (dist 18.0).
        assert_eq!(
            hit_test_card(1.0, 115.0, 2, 0),
            CardHitZone::Port { dir: PortDirection::In, index: 1 }
        );
    }
}
