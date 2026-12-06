//! Segal design system redesigned for CPUI.
//!
//! This crate maps ASTAROT's Dark Studio visual language (`DESIGN.md`) onto CPUI's
//! immediate-mode primitives using a two-layer design:
//!
//! 1. [`SegalTheme`] holds ASTAROT's full palette, typography scale, spacing, radii, and
//!    motion tokens and projects the core semantic subset onto [`cpui::Theme`] via
//!    [`SegalTheme::to_cpui_theme`] so built-in CPUI widgets stay visually aligned.
//! 2. [`fonts`] configures explicit Japanese-first font stacks for [`cpui::Options::fonts`] so
//!    Windows does not fall back to Simplified Chinese glyphs (`msyh.ttc`), while keeping the
//!    font source strategy swappable (OS fonts, bundled font bytes, or custom file path).
//! 3. [`components`] provides Segal-specific layout primitives built on CPUI containers
//!    (setting groups, responsive setting rows that stack below 700 logical px, and status
//!    readouts), while deferring complex interactive/IME/AccessKit widgets to CPUI's built-ins.

pub mod components;
pub mod fonts;
pub mod tokens;

pub use components::{
    NARROW_BREAKPOINT, ReadoutTone, section_header, setting_group, setting_row,
    setting_row_label_width, setting_row_with_focus, status_readout,
};
pub use fonts::{
    DEFAULT_LINUX_UI_FONTS, DEFAULT_MACOS_UI_FONTS, DEFAULT_MONO_FONTS, DEFAULT_WINDOWS_UI_FONTS,
    FontConfig, FontStrategy, PRESET_JAPANESE_FAMILIES,
};
pub use tokens::{
    SegalMotion, SegalPalette, SegalRadii, SegalSpacing, SegalTheme, SegalTypography,
    UI_SCALING_MAX, UI_SCALING_MIN, contrast_ratio,
};
