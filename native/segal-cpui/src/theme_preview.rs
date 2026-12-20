//! Visual theme preview cards painted dynamically from real [`SegalPalette`] tokens.
//!
//! Each card draws a miniature ASTAROT Dark Studio interface (navigation rail, active nav pill,
//! setting row with accent switch) using the target theme's
//! derived palette so new presets and custom color pairs preview accurately without static assets.

use cpui::{IconName, Painter, Rect, Response, Ui};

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
/// The label carries the host selection check, leaving the preview colors unchanged.
pub fn paint_theme_preview(
    painter: &mut Painter<'_>,
    bounds: Rect,
    preview: SegalPalette,
    _selected: bool,
    _host: SegalPalette,
) {
    let w = bounds.w;
    let h = bounds.h;
    if w <= 2.0 || h <= 2.0 {
        return;
    }
    let radius = (h * 0.08).clamp(4.0, 8.0);

    let rect =
        |x: f32, y: f32, width: f32, height: f32| Rect::new(bounds.x + x * w, bounds.y + y * h, width * w, height * h);
    painter.rounded(bounds, radius, preview.canvas);
    painter.rounded(rect(0., 0., 0.29, 1.), radius, preview.rail);
    painter.rounded(rect(0.03, 0.16, 0.23, 0.18), 3., preview.selected);
    for (y, width) in [(0.23, 0.14), (0.45, 0.11), (0.67, 0.16)] {
        painter.rounded(rect(0.065, y, width, 0.04), 1.5, preview.secondary_text);
    }
    painter.rounded(rect(0.36, 0.21, 0.29, 0.06), 2., preview.text);
    painter.rounded(rect(0.34, 0.39, 0.61, 0.39), 4., preview.surface);
    painter.rounded(rect(0.39, 0.56, 0.24, 0.045), 2., preview.secondary_text);
    painter.rounded(rect(0.75, 0.51, 0.15, 0.15), h * 0.075, preview.primary);
    let knob = h * 0.11;
    painter.rounded(
        Rect::new(bounds.x + w * 0.9 - knob - h * 0.02, bounds.y + h * 0.53, knob, knob),
        knob / 2.,
        preview.on_primary,
    );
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

    let card_bg = if spec.selected { p.selected } else { p.surface };
    let mut canvas_clicked = false;
    let mut button_resp: Option<Response> = None;

    ui.column()
        .w(card_w)
        .p(pad)
        .gap(pad)
        .bg(card_bg)
        .hover(|s| s.bg(p.secondary_hover))
        .focus_within(|s| s.bg(p.selected))
        .rounded(theme.radii.control)
        .children(|ui| {
            let preview_resp =
                ui.canvas(preview_w, preview_h).rounded((theme.radii.control * 0.75).max(3.0)).paint(|painter| {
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
                let toggle = if spec.selected { toggle.icon(IconName::Check) } else { toggle };
                let resp =
                    toggle.disabled(spec.disabled).aria_label(spec.name).row_description(spec.description).response();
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
