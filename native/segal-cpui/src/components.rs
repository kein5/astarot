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
/// [`NARROW_BREAKPOINT`].
pub fn setting_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>),
) {
    let narrow = ui.available_width() < NARROW_BREAKPOINT;
    if narrow {
        ui.column()
            .w_fill()
            .py(2.0)
            .gap(theme.spacing.xsmall)
            .children(|ui| {
                row_label(ui, theme, label, description, true);
                control(ui);
            });
    } else {
        ui.row()
            .w_fill()
            .py(2.0)
            .gap(theme.spacing.medium)
            .items_center()
            .children(|ui| {
                row_label(ui, theme, label, description, false);
                control(ui);
            });
    }
}

fn row_label(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    full_width: bool,
) {
    let col = if full_width {
        ui.column().w_fill()
    } else {
        ui.column().w(260.0)
    };
    col.gap(2.0).children(|ui| {
        ui.text(label)
            .text_size(theme.typography.body)
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.palette.text);
        if let Some(desc) = description {
            ui.text(desc)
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
}
