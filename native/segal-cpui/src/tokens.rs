//! ASTAROT Dark Studio tokens for CPUI.
//!
//! Values derive from `DESIGN.md` and `src-ui/views/app/_index_css/variables.css`:
//! Dark Plum (`#261633`), Lilac (`#a47af5`), and Off-White (`#fafafc`). The palettes of the
//! other themes are derived from two colors in [`crate::themes`].

use cpui::{Color, Theme};

/// Minimum allowed UI scaling percentage.
pub const UI_SCALING_MIN: i64 = 40;
/// Maximum allowed UI scaling percentage.
pub const UI_SCALING_MAX: i64 = 200;

/// Full semantic palette of a theme: [`SegalPalette::dark_studio`] for the default one,
/// [`SegalPalette::from_colors`] for any other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalPalette {
    /// Main workspace background (`--vox_canvas`, Dark Plum).
    pub canvas: Color,
    /// Navigation rail background (`--vox_rail`).
    pub rail: Color,
    /// Raised surfaces: cards, inputs, groups (`--vox_surface`).
    pub surface: Color,
    /// Subtle elevated fill (`--dark_850_color`).
    pub surface_elevated: Color,
    /// Ground of a modal dialog (`--dark_875_color`).
    pub dialog: Color,
    /// Groove of a progress bar (`--dark_825_color`).
    pub track: Color,
    /// Hairline dividers between working regions (`--vox_border`).
    pub border: Color,
    /// Edge of a modal dialog (`--dark_600_color`).
    pub dialog_border: Color,
    /// Stronger edge, and the fill of a switch's track while it is off (`--dark_775_color`).
    pub border_strong: Color,
    /// Outlined control and field edge (`--vox_field_border`, >= 3.5:1 on surface).
    pub field_border: Color,
    /// Primary accent fill (`--primary_600_color`, Lilac).
    pub primary: Color,
    /// Hovered primary fill (`--primary_550_color`).
    pub primary_hover: Color,
    /// Pressed primary fill (`--primary_700_color`).
    pub primary_active: Color,
    /// Fill of the selected item of a navigation list (`--primary_900_color`); the text on it
    /// reaches 4.5:1.
    pub selected: Color,
    /// Text and icons drawn on a primary Lilac fill (`--vox_on_primary`, Dark Plum, 5.4:1).
    pub on_primary: Color,
    /// Keyboard focus ring (`--vox_focus`).
    pub focus: Color,
    /// Primary body text (`--dark_basic_text_color`, Off-White).
    pub text: Color,
    /// Secondary labels and values (`--vox_secondary_text`).
    pub secondary_text: Color,
    /// Descriptions and helper text (`--vox_description_text`).
    pub description_text: Color,
    /// Active readout accent (`--vox_state_active`).
    pub state_active: Color,
    /// Warning text and accent (`--vox_state_warning`).
    pub state_warning: Color,
    /// Failed/error readout text (`--vox_state_failed`).
    pub state_failed: Color,
    /// Destructive action fill (`--error_bc_color`).
    pub danger: Color,
    /// Hovered destructive action fill.
    pub danger_hover: Color,
    /// Pressed destructive action fill (`--error_bc_active_color`).
    pub danger_active: Color,
    /// Text on destructive action fill.
    pub on_danger: Color,
    /// Positive/success indicator (matches speaker-c hue for dark studio balance).
    pub success: Color,
    /// Text on success fill.
    pub on_success: Color,
    /// Speaker A..D label colors (`--vox_speaker_a`..`d`).
    pub speaker_a: Color,
    pub speaker_b: Color,
    pub speaker_c: Color,
    pub speaker_d: Color,
    /// Left border rule for environment readouts (`--vox_readout_rule`).
    pub readout_rule: Color,
    /// Neutral secondary hover fill (`--vox_secondary_hover`).
    pub secondary_hover: Color,
    /// Subtle lilac highlight surface (`--vox_highlight_tint`).
    pub highlight_tint: Color,
    /// Subtle amber warning surface (`--vox_warning_tint`).
    pub warning_tint: Color,
    /// Overlay shadow (`--vox_shadow_overlay` base).
    pub shadow: Color,
    /// Backdrop scrim beneath modal dialogs (`--dark_1000_color_aa`).
    pub scrim: Color,
    /// Text selection fill (`--primary_600_color_44`).
    pub selection: Color,
}

impl SegalPalette {
    /// The canonical ASTAROT Dark Studio palette from `DESIGN.md`.
    pub const fn dark_studio() -> Self {
        Self {
            canvas: Color::hex(0x261633),
            rail: Color::hex(0x1c0f27),
            surface: Color::hex(0x332341),
            surface_elevated: Color::hex(0x3f2f4e),
            dialog: Color::hex(0x382745),
            track: Color::hex(0x463655),
            border: Color::hex(0x4e3d5d),
            dialog_border: Color::hex(0x988ba5),
            border_strong: Color::hex(0x584767),
            field_border: Color::hex(0x877a94),
            primary: Color::hex(0xa47af5),
            primary_hover: Color::hex(0xb897f7),
            primary_active: Color::hex(0x9a70ea),
            selected: Color::hex(0x4e2888),
            on_primary: Color::hex(0x261633),
            focus: Color::hex(0xd9c8fc),
            text: Color::hex(0xfafafc),
            secondary_text: Color::hex(0xcfc4d6),
            description_text: Color::hex(0xaba0b5),
            state_active: Color::hex(0xb797f8),
            state_warning: Color::hex(0xd4a162),
            state_failed: Color::hex(0xe4938e),
            danger: Color::hex(0xbb4448),
            danger_hover: Color::hex(0xcf565a),
            danger_active: Color::hex(0x9c3938),
            on_danger: Color::hex(0xfafafc),
            success: Color::hex(0x5fcf8c),
            on_success: Color::hex(0x12081a),
            speaker_a: Color::hex(0xcf86e6),
            speaker_b: Color::hex(0xe6a84a),
            speaker_c: Color::hex(0x5fcf8c),
            speaker_d: Color::hex(0xee7f95),
            readout_rule: Color::hex(0xa47af5),
            secondary_hover: Color::hex(0x4e3d5d),
            highlight_tint: Color::hex(0xa47af5).alpha(0x29 as f32 / 255.0),
            warning_tint: Color::hex(0xd4a162).alpha(0x26 as f32 / 255.0),
            shadow: Color::hex(0x000000).alpha(0.60),
            scrim: Color::hex(0x12081a).alpha(0xaa as f32 / 255.0),
            selection: Color::hex(0xa47af5).alpha(0x44 as f32 / 255.0),
        }
    }
}

/// Spacing scale in logical pixels (`DESIGN.md` front matter).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalSpacing {
    pub xsmall: f32,
    pub small: f32,
    pub medium: f32,
    pub large: f32,
    pub section: f32,
}

impl SegalSpacing {
    pub const fn default_scale() -> Self {
        Self {
            xsmall: 4.0,
            small: 8.0,
            medium: 16.0,
            large: 24.0,
            section: 40.0,
        }
    }

    pub fn scaled(self, factor: f32) -> Self {
        Self {
            xsmall: (self.xsmall * factor).round().max(2.0),
            small: (self.small * factor).round().max(4.0),
            medium: (self.medium * factor).round().max(8.0),
            large: (self.large * factor).round().max(12.0),
            section: (self.section * factor).round().max(20.0),
        }
    }
}

/// Corner radii in logical pixels (`DESIGN.md` front matter).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalRadii {
    pub hairline: f32,
    pub small: f32,
    pub control: f32,
    pub dialog: f32,
    pub group: f32,
}

impl SegalRadii {
    pub const fn default_scale() -> Self {
        Self {
            hairline: 2.0,
            small: 4.0,
            control: 8.0,
            dialog: 12.0,
            group: 12.0,
        }
    }
}

/// Typography steps in logical pixels (`DESIGN.md` front matter: 1.2rem..2.4rem at 10px base).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalTypography {
    pub description: f32,
    pub readout: f32,
    pub body: f32,
    pub subheading: f32,
    pub body_large: f32,
    pub title: f32,
    pub heading: f32,
    pub display: f32,
}

impl SegalTypography {
    pub const fn default_scale() -> Self {
        Self {
            description: 12.0,
            readout: 13.0,
            body: 14.0,
            subheading: 15.0,
            body_large: 16.0,
            title: 18.0,
            heading: 20.0,
            display: 24.0,
        }
    }

    pub fn scaled(self, factor: f32) -> Self {
        Self {
            description: (self.description * factor).round().max(10.0),
            readout: (self.readout * factor).round().max(10.0),
            body: (self.body * factor).round().max(11.0),
            subheading: (self.subheading * factor).round().max(12.0),
            body_large: (self.body_large * factor).round().max(12.0),
            title: (self.title * factor).round().max(14.0),
            heading: (self.heading * factor).round().max(15.0),
            display: (self.display * factor).round().max(18.0),
        }
    }
}

/// Motion timings in seconds (`DESIGN.md` / `variables.css`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalMotion {
    pub fast: f32,
    pub normal: f32,
    pub reduced: bool,
}

impl SegalMotion {
    pub const fn default_motion() -> Self {
        Self {
            fast: 0.12,
            normal: 0.22,
            reduced: false,
        }
    }

    /// Effective transition duration in seconds (`0.0` when reduced motion is active).
    pub const fn effective_fast(self) -> f32 {
        if self.reduced { 0.0 } else { self.fast }
    }
}

/// Complete Segal for CPUI design token bundle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalTheme {
    pub palette: SegalPalette,
    pub spacing: SegalSpacing,
    pub radii: SegalRadii,
    pub typography: SegalTypography,
    pub motion: SegalMotion,
    pub ui_scaling_percent: i64,
}

impl Default for SegalTheme {
    fn default() -> Self {
        Self::dark_studio()
    }
}

impl SegalTheme {
    /// Creates the canonical ASTAROT Dark Studio theme at 100% UI scaling.
    pub const fn dark_studio() -> Self {
        Self {
            palette: SegalPalette::dark_studio(),
            spacing: SegalSpacing::default_scale(),
            radii: SegalRadii::default_scale(),
            typography: SegalTypography::default_scale(),
            motion: SegalMotion::default_motion(),
            ui_scaling_percent: 100,
        }
    }

    /// Returns a copy scaled by `percent` (clamped to `40..=200`).
    #[must_use]
    pub fn with_ui_scaling(mut self, percent: i64) -> Self {
        let clamped = percent.clamp(UI_SCALING_MIN, UI_SCALING_MAX);
        let factor = clamped as f32 / 100.0;
        self.ui_scaling_percent = clamped;
        self.spacing = SegalSpacing::default_scale().scaled(factor);
        self.typography = SegalTypography::default_scale().scaled(factor);
        self
    }

    /// Applies the OS or user reduced-motion preference (`Theme::motion = 0.0` when true).
    #[must_use]
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.motion.reduced = reduced;
        self
    }

    /// Projects Segal tokens onto CPUI's global [`Theme`] so built-in CPUI widgets
    /// (`TextInput`, `Switch`, `Slider`, `Select`, `Button`, `Dialog`, `Tooltip`, `List`)
    /// match the theme.
    pub fn to_cpui_theme(&self) -> Theme {
        let p = self.palette;
        let factor = self.ui_scaling_percent as f32 / 100.0;
        let even = |v: f32| ((v * factor) / 2.0).round().max(12.0) * 2.0;

        Theme {
            background: p.canvas,
            foreground: p.text,
            surface: p.surface,
            muted: p.surface_elevated,
            muted_foreground: p.description_text,
            border: p.field_border,
            // CPUI's Switch paints its OFF track with `border_strong` (`paint.rs:422`), so keep it
            // a muted step of the base color (`dark_775_color`) rather than the bright focus color.
            border_strong: p.border_strong,
            accent: p.primary,
            accent_hover: p.primary_hover,
            accent_active: p.primary_active,
            accent_foreground: p.on_primary,
            secondary: p.surface_elevated,
            secondary_foreground: p.text,
            danger: p.danger,
            danger_hover: p.danger_hover,
            danger_active: p.danger_active,
            danger_foreground: p.on_danger,
            success: p.success,
            success_foreground: p.on_success,
            warning: p.state_warning,
            warning_foreground: p.on_primary,
            ring: p.focus.alpha(0.55),
            shadow: p.shadow,
            scrim: p.scrim,
            tooltip: p.rail,
            tooltip_foreground: p.text,
            selection: p.selection,
            font_size: self.typography.body,
            font_size_sm: self.typography.description,
            font_size_heading: self.typography.heading,
            font_size_title: self.typography.display,
            text_scale: 1.0,
            radius_sm: self.radii.small,
            radius: self.radii.control,
            // CPUI rounds its popovers and toasts with `radius_lg`, and the kit gives both the
            // control radius. A dialog gets `radii.dialog` from its own scoped theme.
            radius_lg: self.radii.control,
            // `DESIGN.md` "Components": a button and a field are 40 px high, and the compact
            // ones beside a field 32 px (`packages/segal/src/Button.css.ts`, `Field.css.ts`).
            control_height_sm: even(32.0),
            control_height: even(40.0),
            control_height_lg: even(40.0),
            row_height: even(32.0),
            spacing: self.spacing.small,
            motion: self.motion.effective_fast(),
            disabled_opacity: 0.5,
        }
    }
}

/// Computes the WCAG 2.x contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    fn relative_luminance(c: Color) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_studio_palette_meets_design_md_contrast_targets() {
        let p = SegalPalette::dark_studio();
        // Text tiers >= 4.5:1 against canvas, surface, and rail.
        for ground in [p.canvas, p.surface, p.rail] {
            assert!(contrast_ratio(p.text, ground) >= 4.5);
            assert!(contrast_ratio(p.secondary_text, ground) >= 4.5);
            assert!(contrast_ratio(p.description_text, ground) >= 4.5);
            assert!(contrast_ratio(p.state_active, ground) >= 4.5);
            assert!(contrast_ratio(p.state_warning, ground) >= 4.5);
            assert!(contrast_ratio(p.state_failed, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_a, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_b, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_c, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_d, ground) >= 4.5);
        }
        // Dark Plum on Lilac reaches >= 5.0:1 (DESIGN.md quotes 5.4:1).
        assert!(contrast_ratio(p.on_primary, p.primary) >= 5.0);
        // Field border reaches >= 3.5:1 on surface and >= 3.0:1 on canvas and rail.
        assert!(contrast_ratio(p.field_border, p.surface) >= 3.5);
        assert!(contrast_ratio(p.field_border, p.canvas) >= 3.0);
        assert!(contrast_ratio(p.field_border, p.rail) >= 3.0);
    }

    #[test]
    fn cpui_theme_projection_preserves_brand_colors_and_scaling() {
        let segal = SegalTheme::dark_studio().with_ui_scaling(125).with_reduced_motion(true);
        let cpui = segal.to_cpui_theme();
        assert!(cpui.is_dark());
        assert_eq!(cpui.background, SegalPalette::dark_studio().canvas);
        assert_eq!(cpui.accent, SegalPalette::dark_studio().primary);
        assert_eq!(cpui.accent_foreground, SegalPalette::dark_studio().on_primary);
        assert_eq!(cpui.motion, 0.0);
        assert!(cpui.font_size > SegalTypography::default_scale().body);
        assert!(cpui.spacing > SegalSpacing::default_scale().small);
    }

    #[test]
    fn controls_and_panels_take_the_sizes_of_design_md() {
        let at = |percent: i64| SegalTheme::dark_studio().with_ui_scaling(percent).to_cpui_theme();
        let normal = at(100);
        // A button and a field are 40 px high, and the compact ones beside a field 32 px.
        assert_eq!((normal.control_height_sm, normal.control_height, normal.control_height_lg), (32.0, 40.0, 40.0));
        assert_eq!(normal.row_height, 32.0);
        // Controls, popovers and toasts take the control radius.
        assert_eq!((normal.radius_sm, normal.radius, normal.radius_lg), (4.0, 8.0, 8.0));
        assert_eq!((at(200).control_height_sm, at(200).control_height), (64.0, 80.0));
        // At the smallest scaling a control can still be hit, and every height is even, which
        // keeps centered text off half pixels.
        for percent in [40, 70, 90, 110, 125, 150, 175, 200] {
            let t = at(percent);
            for height in [t.control_height_sm, t.control_height, t.control_height_lg, t.row_height] {
                assert!(height >= 24.0 && height % 2.0 == 0.0, "{height} at {percent}%");
            }
            assert!(t.control_height_sm <= t.control_height && t.control_height <= t.control_height_lg);
        }
    }

    #[test]
    fn ui_scaling_clamps_to_safe_bounds() {
        let low = SegalTheme::dark_studio().with_ui_scaling(5);
        assert_eq!(low.ui_scaling_percent, UI_SCALING_MIN);
        let high = SegalTheme::dark_studio().with_ui_scaling(999);
        assert_eq!(high.ui_scaling_percent, UI_SCALING_MAX);
    }
}
