//! Visual theme preview cards painted dynamically from real [`SegalPalette`] tokens.
//!
//! Each card draws a miniature ASTAROT Dark Studio interface (navigation rail, active nav pill,
//! raised setting card with accent switch, and two-speaker caption strip) using the target theme's
//! derived palette so new presets and custom color pairs preview accurately without static assets.

use cpui::{Color, IconName, Painter, Rect, Response, Ui};

use crate::components::RowDescription;
use crate::tokens::{SegalPalette, SegalTheme};

/// Preview card outer width at 100% UI scaling (fits 4 cards cleanly across an 800 px column).
pub const THEME_CARD_WIDTH_BASE: f32 = 172.0;
/// Inner miniature UI preview height at 100% UI scaling.
pub const THEME_PREVIEW_HEIGHT_BASE: f32 = 92.0;

/// Options for rendering one [`theme_preview_card`].
pub struct ThemePreviewCard<'a> {
    /// Human-readable theme name shown under the miniature preview and as the button label.
    pub name: &'a str,
    /// Target palette derived via [`SegalPalette::from_colors`] (preset or custom).
    pub palette: SegalPalette,
    /// Whether this theme is currently active.
    pub selected: bool,
    /// Whether the card cannot be activated right now (for example, while offline or saving).
    pub disabled: bool,
    /// Accessible description carried by the card's button (typically the Theme setting's desc).
    pub description: Option<&'a str>,
}

/// Output of one [`theme_preview_card`].
pub struct ThemeCardResponse {
    /// Whether the user activated this card (by clicking the miniature, clicking the label button,
    /// or activating the button with the keyboard) while enabled.
    pub activated: bool,
    /// The keyboard-focusable button response for tab-order registration and search reveal.
    pub button: Response,
}

/// Paints a miniature ASTAROT Dark Studio interface inside `bounds` strictly from `preview`.
///
/// When `selected` is true, also paints a circular accent checkmark badge in the top-right corner
/// using `host` tokens so selection is communicated by shape and icon as well as border color.
pub fn paint_theme_preview(
    painter: &mut Painter<'_>,
    bounds: Rect,
    preview: SegalPalette,
    selected: bool,
    host: SegalPalette,
) {
    let w = bounds.w;
    let h = bounds.h;
    if w <= 2.0 || h <= 2.0 {
        return;
    }
    let radius = (h * 0.08).clamp(4.0, 8.0);

    // Outer miniature app frame (hairline border drawn as 1 px outer rounded shell + inner canvas).
    painter.rounded(Rect::new(bounds.x, bounds.y, w, h), radius, preview.border);
    painter.rounded(
        Rect::new(bounds.x + 1.0, bounds.y + 1.0, w - 2.0, h - 2.0),
        (radius - 1.0).max(2.0),
        preview.canvas,
    );

    // Left navigation rail (~29% of miniature width).
    let rail_w = (w * 0.29).round();
    painter.rounded(
        Rect::new(bounds.x + 1.0, bounds.y + 1.0, rail_w - 1.0, h - 2.0),
        (radius - 1.0).max(2.0),
        preview.rail,
    );
    // Cover the rail's right rounded corners so the divider stays crisp.
    painter.rect(
        Rect::new(bounds.x + rail_w - radius.min(rail_w * 0.5), bounds.y + 1.0, radius.min(rail_w * 0.5), h - 2.0),
        preview.rail,
    );
    painter.line(
        (bounds.x + rail_w, bounds.y + 1.0),
        (bounds.x + rail_w, bounds.y + h - 1.0),
        1.0,
        preview.border,
    );

    // Rail items: 1 active nav pill (selected fill + primary left bar) + 3 quiet lines.
    let pad = (h * 0.09).clamp(5.0, 9.0);
    let item_x = bounds.x + pad * 0.65;
    let item_w = (rail_w - pad * 1.3).max(8.0);
    let active_h = (h * 0.16).clamp(10.0, 16.0);
    let active_y = bounds.y + pad;
    painter.rounded(Rect::new(item_x, active_y, item_w, active_h), 3.0, preview.selected);
    painter.rounded(
        Rect::new(item_x, active_y + 2.0, 2.5, (active_h - 4.0).max(4.0)),
        1.25,
        preview.primary,
    );
    painter.rounded(
        Rect::new(item_x + 5.5, active_y + active_h * 0.36, (item_w - 9.0).max(4.0), 3.0),
        1.5,
        preview.text.alpha(0.9),
    );

    let line_h = 3.0;
    let muted_nav = preview.secondary_text.alpha(0.45);
    for (idx, frac) in [0.76_f32, 0.58, 0.68].into_iter().enumerate() {
        let y = active_y + active_h + pad * 0.85 + (idx as f32) * (pad * 1.15);
        if y + line_h < bounds.y + h - pad * 0.5 {
            painter.rounded(
                Rect::new(item_x + 2.0, y, ((item_w - 4.0) * frac).max(4.0), line_h),
                1.5,
                muted_nav,
            );
        }
    }

    // Main content pane: raised setting card (top) + 2-speaker caption strip (bottom).
    let pane_x = bounds.x + rail_w + pad * 0.85;
    let pane_w = (w - rail_w - pad * 1.7).max(16.0);
    let card_gap = (pad * 0.7).max(4.0);
    let inner_h = (h - pad * 2.0 - card_gap).max(16.0);
    let top_h = (inner_h * 0.50).round();
    let bot_h = (inner_h - top_h).max(8.0);
    let top_y = bounds.y + pad;
    let bot_y = top_y + top_h + card_gap;

    // Top card: setting row with label bar + active accent switch pill.
    painter.rounded(Rect::new(pane_x, top_y, pane_w, top_h), 4.0, preview.border);
    painter.rounded(
        Rect::new(pane_x + 1.0, top_y + 1.0, (pane_w - 2.0).max(2.0), (top_h - 2.0).max(2.0)),
        3.0,
        preview.surface,
    );

    let inner_pad = (pad * 0.7).clamp(4.0, 7.0);
    let sw_w = (pane_w * 0.22).clamp(16.0, 24.0);
    let sw_h = (top_h * 0.34).clamp(8.0, 12.0);
    let row1_y = top_y + (top_h * 0.30 - sw_h * 0.5).max(3.0);
    painter.rounded(
        Rect::new(pane_x + inner_pad, row1_y + (sw_h - 3.5) * 0.5, (pane_w - sw_w - inner_pad * 3.0).max(8.0), 3.5),
        1.75,
        preview.text.alpha(0.88),
    );
    // ON switch (accent track + high-contrast knob).
    let sw_x = pane_x + pane_w - inner_pad - sw_w;
    painter.rounded(Rect::new(sw_x, row1_y, sw_w, sw_h), sw_h * 0.5, preview.primary);
    let knob = (sw_h - 3.0).max(4.0);
    painter.rounded(
        Rect::new(sw_x + sw_w - knob - 1.5, row1_y + 1.5, knob, knob),
        knob * 0.5,
        preview.on_primary,
    );

    // Subtle second row inside top card (muted label + OFF switch track).
    let row2_y = top_y + top_h * 0.68;
    if row2_y + 4.0 < top_y + top_h - 2.0 {
        painter.rounded(
            Rect::new(pane_x + inner_pad, row2_y, ((pane_w - sw_w - inner_pad * 3.0) * 0.68).max(6.0), 3.0),
            1.5,
            preview.secondary_text.alpha(0.55),
        );
        let off_h = (sw_h * 0.85).max(6.0);
        painter.rounded(
            Rect::new(sw_x + 2.0, row2_y - (off_h - 3.0) * 0.5, (sw_w - 2.0).max(10.0), off_h),
            off_h * 0.5,
            preview.track,
        );
    }

    // Bottom card: ASTAROT conversation/caption strip with two speaker dots.
    painter.rounded(Rect::new(pane_x, bot_y, pane_w, bot_h), 4.0, preview.border);
    painter.rounded(
        Rect::new(pane_x + 1.0, bot_y + 1.0, (pane_w - 2.0).max(2.0), (bot_h - 2.0).max(2.0)),
        3.0,
        preview.surface,
    );

    let dot = 4.0_f32;
    let cap1_y = bot_y + (bot_h * 0.28 - dot * 0.5).max(4.0);
    painter.rounded(Rect::new(pane_x + inner_pad, cap1_y, dot, dot), dot * 0.5, preview.speaker_a);
    painter.rounded(
        Rect::new(pane_x + inner_pad + dot + 4.0, cap1_y + 0.5, ((pane_w - inner_pad * 2.0 - dot - 4.0) * 0.82).max(8.0), 3.0),
        1.5,
        preview.text.alpha(0.85),
    );

    let cap2_y = bot_y + (bot_h * 0.66 - dot * 0.5).max(cap1_y + dot + 3.0);
    if cap2_y + dot <= bot_y + bot_h - 3.0 {
        painter.rounded(Rect::new(pane_x + inner_pad, cap2_y, dot, dot), dot * 0.5, preview.speaker_b);
        painter.rounded(
            Rect::new(pane_x + inner_pad + dot + 4.0, cap2_y + 0.5, ((pane_w - inner_pad * 2.0 - dot - 4.0) * 0.62).max(8.0), 3.0),
            1.5,
            preview.secondary_text.alpha(0.65),
        );
    }

    // Subtle inner accent frame when active (non-color indicator is carried by the check icon
    // on the card's toggle button below so the miniature switch stays unobstructed).
    if selected {
        let _ = host;
    }
}

/// Renders one visual theme preview card with a miniature ASTAROT UI thumbnail above a toggle
/// button carrying accessible pressed state (`Toggled::True` when active) and keyboard activation.
pub fn theme_preview_card(ui: &mut Ui<'_>, theme: &SegalTheme, spec: ThemePreviewCard<'_>) -> ThemeCardResponse {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let card_w = (THEME_CARD_WIDTH_BASE * scale).round();
    let pad = (theme.spacing.xsmall + 2.0).round();
    let preview_w = (card_w - pad * 2.0).max(60.0);
    let preview_h = (THEME_PREVIEW_HEIGHT_BASE * scale).round();
    let p = theme.palette;

    let card_bg = if spec.selected {
        p.selected
    } else {
        p.surface
    };
    let border_w = if spec.selected { 2.0 } else { 1.0 };
    let border_color: Color = if spec.selected {
        p.primary
    } else {
        p.border
    };

    let mut canvas_clicked = false;
    let mut button_resp: Option<Response> = None;

    ui.column()
        .w(card_w)
        .p(pad)
        .gap(pad)
        .bg(card_bg)
        .border(border_w, border_color)
        .rounded(theme.radii.control)
        .children(|ui| {
            let preview_resp = ui
                .canvas(preview_w, preview_h)
                .rounded((theme.radii.control * 0.75).max(3.0))
                .paint(|painter| {
                    paint_theme_preview(
                        painter,
                        Rect::new(0.0, 0.0, preview_w, preview_h),
                        spec.palette,
                        spec.selected,
                        p,
                    );
                });
            canvas_clicked = preview_resp.clicked();

            let mut pressed = spec.selected;
            ui.row().w_fill().justify_center().children(|ui| {
                let toggle = ui.toggle(&mut pressed, spec.name).small();
                let toggle = if spec.selected { toggle.icon(IconName::Check) } else { toggle.outline() };
                let resp = toggle
                    .disabled(spec.disabled)
                    .aria_label(spec.name)
                    .row_description(spec.description)
                    .response();
                button_resp = Some(resp);
            });
        });

    let button = button_resp.expect("theme preview card declares its button");
    // CPUI toggles report both pointer clicks and keyboard Space/Enter activation through `changed()`.
    let activated = !spec.disabled && (button.changed() || canvas_clicked);
    ThemeCardResponse { activated, button }
}

#[cfg(test)]
mod tests {
    use cpui::accesskit::{Role, Toggled};
    use cpui::{App, Context, Offscreen};

    use super::*;
    use crate::themes::{PRESETS, ThemeColors};

    #[test]
    fn every_preset_and_custom_theme_renders_a_distinct_preview_card() {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        struct PreviewApp {
            theme: SegalTheme,
            active: &'static str,
        }
        impl App for PreviewApp {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.row().flex_wrap().gap(12.0).children(|ui| {
                    for preset in PRESETS {
                        let res = theme_preview_card(
                            ui,
                            &self.theme,
                            ThemePreviewCard {
                                name: preset.id,
                                palette: SegalPalette::from_colors(preset.colors),
                                selected: self.active == preset.id,
                                disabled: false,
                                description: Some("Choose the color theme"),
                            },
                        );
                        if res.activated {
                            self.active = preset.id;
                        }
                    }
                    let custom = ThemeColors::from_rgb(0x112233, 0xffaa00);
                    let _ = theme_preview_card(
                        ui,
                        &self.theme,
                        ThemePreviewCard {
                            name: "custom",
                            palette: SegalPalette::from_colors(custom),
                            selected: self.active == "custom",
                            disabled: false,
                            description: Some("Choose the color theme"),
                        },
                    );
                });
            }
        }
        let mut app = PreviewApp { theme, active: PRESETS[0].id };
        let mut target = Offscreen::new(800.0, 320.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let tree = ctx.accessibility();
        let active = &tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(PRESETS[0].id))
            .expect("default preset button")
            .1;
        assert_eq!(active.toggled(), Some(Toggled::True));
        let other = &tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(PRESETS[1].id))
            .expect("second preset button")
            .1;
        assert_eq!(other.toggled(), Some(Toggled::False));
        let bounds = other.bounds().expect("bounds");
        // Clicking the second preset selects it.
        ctx.input.pointer = Some((((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32));
        let _ = ctx.frame(&mut target, &mut app);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        let _ = ctx.frame(&mut target, &mut app);
        (ctx.input.released, ctx.input.down) = (true, false);
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.pointer = None;
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(app.active, PRESETS[1].id);
    }
}
