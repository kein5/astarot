//! Segal-specific layout and display primitives built on CPUI containers.
//!
//! Following the two-tier split from the UI framework PoC report:
//! - Complex interactive/IME/accessibility controls (`TextInput`, `Switch`, `Slider`, `Select`,
//!   `Button`, `List`, `Dialog`) use CPUI's built-in widgets styled through [`SegalTheme::to_cpui_theme`].
//! - Domain layout shells (`setting_group`, `setting_row`, `status_readout`, `section_header`)
//!   live here so ASTAROT's spacing, borders, and narrow-width stacking rules stay consistent.

use cpui::{FontWeight, Ui};

use crate::tokens::SegalTheme;

/// Width threshold (logical px) below which [`setting_row`] stacks the control beneath its label
/// (`DESIGN.md`: "Field labels stack below 700px").
pub const NARROW_BREAKPOINT: f32 = 700.0;

const MIN_LABEL_WIDTH_AT_100: f32 = 300.0;
const MAX_LABEL_WIDTH_AT_100: f32 = 380.0;
const MIN_CONTROL_WIDTH_AT_100: f32 = 240.0;
const LABEL_WIDTH_RATIO: f32 = 0.42;

/// Computes the label column width (logical px) for a two-column [`setting_row`], or returns
/// `None` when the row should stack vertically.
///
/// Stacks whenever `available_width` is below [`NARROW_BREAKPOINT`] or cannot fit both a scaled
/// label column and a usable control column side by side.
pub fn setting_row_label_width(available_width: f32, theme: &SegalTheme) -> Option<f32> {
    if available_width < NARROW_BREAKPOINT {
        return None;
    }
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let gap = theme.spacing.medium;
    let min_label = (MIN_LABEL_WIDTH_AT_100 * scale).round();
    let max_label = (MAX_LABEL_WIDTH_AT_100 * scale).round();
    let min_control = (MIN_CONTROL_WIDTH_AT_100 * scale).round();
    if available_width < min_label + gap + min_control {
        return None;
    }
    let max_for_row = (available_width - gap - min_control).min(max_label);
    Some(
        (available_width * LABEL_WIDTH_RATIO)
            .clamp(min_label, max_for_row)
            .round(),
    )
}

/// Semantic tone for [`status_readout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadoutTone {
    Info,
    Active,
    Warning,
    Failed,
}

/// Top-level page or section heading with an optional muted subtitle.
pub fn section_header(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str, subtitle: Option<&str>) {
    ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
        ui.text(title)
            .text_size(theme.typography.heading)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.palette.text);
        if let Some(sub) = subtitle {
            ui.text(sub)
                .text_size(theme.typography.description)
                .text_color(theme.palette.description_text);
        }
    });
}

/// Raised Dark Studio setting group card with a section title and hairline border.
pub fn setting_group(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    title: &str,
    body: impl FnOnce(&mut Ui<'_>),
) {
    ui.column()
        .w_fill()
        .px(theme.spacing.medium)
        .py(theme.spacing.small + 2.0)
        .gap(theme.spacing.xsmall)
        .bg(theme.palette.surface)
        .border(1.0, theme.palette.border)
        .rounded(theme.radii.group)
        .children(|ui| {
            ui.text(title)
                .text_size(theme.typography.subheading)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.palette.secondary_text);
            body(ui);
        });
}

/// One settings row with a label, optional description, and right-aligned control.
///
/// Automatically stacks the control under the label when the available width is narrower than
/// [`NARROW_BREAKPOINT`] or too tight for a scaled two-column layout.
pub fn setting_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>),
) {
    match setting_row_label_width(ui.available_width(), theme) {
        None => {
            ui.column()
                .w_fill()
                .py(2.0)
                .gap(theme.spacing.xsmall)
                .children(|ui| {
                    row_label(ui, theme, label, description, None);
                    control(ui);
                });
        }
        Some(label_width) => {
            ui.row()
                .w_fill()
                .py(2.0)
                .gap(theme.spacing.medium)
                .items_center()
                .children(|ui| {
                    row_label(ui, theme, label, description, Some(label_width));
                    control(ui);
                });
        }
    }
}

fn row_label(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    fixed_width: Option<f32>,
) {
    let col = match fixed_width {
        None => ui.column().w_fill(),
        Some(width) => ui.column().w(width),
    };
    // `.w_fill()` on each text node binds wrapping to the label column's width rather than
    // letting an unbroken token's `min_content` width overflow across the row gap into the control.
    col.gap(2.0).children(|ui| {
        ui.text(label)
            .w_fill()
            .text_size(theme.typography.body)
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.palette.text);
        if let Some(desc) = description {
            ui.text(desc)
                .w_fill()
                .text_size(theme.typography.description)
                .text_color(theme.palette.description_text);
        }
    });
}

/// Environment/status readout modeled after `DESIGN.md`'s `env-readout` (surface card with a
/// 3 px colored accent bar on the left).
pub fn status_readout(ui: &mut Ui<'_>, theme: &SegalTheme, tone: ReadoutTone, text: &str) {
    let (rule_color, text_color, bg_color) = match tone {
        ReadoutTone::Info => (
            theme.palette.readout_rule,
            theme.palette.secondary_text,
            theme.palette.surface,
        ),
        ReadoutTone::Active => (
            theme.palette.state_active,
            theme.palette.state_active,
            theme.palette.surface.mix(theme.palette.primary, 0.10),
        ),
        ReadoutTone::Warning => (
            theme.palette.state_warning,
            theme.palette.state_warning,
            theme.palette.surface.mix(theme.palette.state_warning, 0.12),
        ),
        ReadoutTone::Failed => (
            theme.palette.state_failed,
            theme.palette.state_failed,
            theme.palette.surface.mix(theme.palette.danger, 0.14),
        ),
    };

    ui.row()
        .w_fill()
        .bg(bg_color)
        .border(1.0, theme.palette.border)
        .rounded(theme.radii.control)
        .items_stretch()
        .children(|ui| {
            // 3 px vertical rule on the left edge (DESIGN.md: env-readout borderLeft).
            ui.column()
                .w(3.0)
                .bg(rule_color)
                .rounded(theme.radii.hairline);
            ui.row()
                .w_fill()
                .px(12.0)
                .py(8.0)
                .items_center()
                .children(|ui| {
                    ui.text(text)
                        .text_size(theme.typography.readout)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_color);
                });
        });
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
                        ui.switch(&mut self.checked, "オン");
                    });
                });
                status_readout(ui, &self.theme, ReadoutTone::Active, "設定を読み込みました");
            });
        }
    }

    #[test]
    fn components_render_at_wide_and_narrow_widths() {
        let theme = SegalTheme::dark_studio();
        for width in [860.0_f32, 480.0_f32] {
            let mut target = Offscreen::new(width, 400.0, 1.0).expect("offscreen");
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut app = LayoutHarness {
                theme,
                checked: true,
            };
            let out = ctx.frame(&mut target, &mut app);
            assert!(out.drawn);
            let snap = target.snapshot();
            assert_eq!(snap.width, width as u32);
            assert_eq!(snap.height, 400);
        }
    }

    #[test]
    fn setting_row_label_width_scales_and_stacks_cleanly() {
        let normal = SegalTheme::dark_studio();
        assert_eq!(setting_row_label_width(480.0, &normal), None);
        assert_eq!(setting_row_label_width(699.0, &normal), None);
        // 860 logical px window (1077 physical px at 125% DPI) has ~802 px inside the group card.
        let at_860_inner = setting_row_label_width(802.0, &normal).expect("two-column at 802px");
        assert!((300.0..=380.0).contains(&at_860_inner));
        // Wide window caps label width so the control keeps generous horizontal room.
        assert_eq!(setting_row_label_width(1400.0, &normal), Some(380.0));
        // High UI scaling on a compact window stacks rather than crushing label/control.
        let high_scale = SegalTheme::dark_studio().with_ui_scaling(150);
        assert_eq!(setting_row_label_width(802.0, &high_scale), None);
        assert!(setting_row_label_width(1280.0, &high_scale).is_some());
    }

    #[test]
    fn long_unbroken_description_never_touches_adjacent_select_control() {
        use cpui::Rect;

        struct ComputeDeviceRowHarness {
            theme: SegalTheme,
            selected: String,
            options: Vec<(String, String)>,
            description: &'static str,
            row_rect: Rect,
            control_rect: Rect,
            row_available: f32,
        }

        impl App for ComputeDeviceRowHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "翻訳・日本語入力（IME・演算デバイス）", |ui| {
                        self.row_available = ui.available_width();
                        let (_, r) = ui.column().w_fill().children_with_response(|ui| {
                            setting_row(
                                ui,
                                &self.theme,
                                "翻訳演算デバイス",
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

        let descriptions = [
            "起動時に列挙した ONNX Runtime デバイス（SELECTED_TRANSLATION_COMPUTE_DEVICE）",
            "非常に長い識別子（VERY_LONG_UNBROKEN_SETTING_KEY_NAME_THAT_EXCEEDS_STANDARD_LABEL_WIDTH）",
        ];

        // Cover narrow stacked, breakpoint, default 860 (1077px @ 125% DPI), 1077 logical px, and wide.
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        for &desc in &descriptions {
            for &scale in &[100_i64, 125, 150] {
                let theme = SegalTheme::dark_studio().with_ui_scaling(scale);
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
                        description: desc,
                        row_rect: Rect::default(),
                        control_rect: Rect::default(),
                        row_available: 0.0,
                    };
                    // Two frames so `available_width()` and responses reflect laid-out bounds.
                    let _ = ctx.frame(&mut target, &mut app);
                    let out = ctx.frame(&mut target, &mut app);
                    assert!(out.drawn);

                    let expected_label_w = setting_row_label_width(app.row_available, &theme);
                    match expected_label_w {
                        Some(label_w) => {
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
                            // Stacked layout: control fills the row width underneath the label.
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
}
