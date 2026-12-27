//! Segal design system redesigned for CPUI.
//!
//! This crate maps ASTAROT's visual language (`DESIGN.md`) onto CPUI's
//! immediate-mode primitives using a two-layer design:
//!
//! 1. [`SegalTheme`] holds ASTAROT's full palette, typography scale, spacing, radii, and
//!    motion tokens and projects the core semantic subset onto [`cpui::Theme`] via
//!    [`SegalTheme::to_cpui_theme`] so built-in CPUI widgets stay visually aligned.
//! 2. [`fonts`] configures explicit Japanese-first font stacks for [`cpui::Options::fonts`],
//!    led by the app's own font, while keeping the font source strategy swappable (OS fonts,
//!    bundled font bytes, or custom file path).
//! 3. [`components`] provides Segal-specific layout primitives built on CPUI containers
//!    (setting groups, responsive setting rows that stack below 700 logical px, and status
//!    readouts), while deferring complex interactive/IME/AccessKit widgets to CPUI's built-ins.
//! 4. [`title_bar`] draws the title bar and border of a window without the system's decorations.
//! 5. [`themes`] derives the palette of a theme from its two colors: the presets and the user's
//!    own, as the shipping UI does.
//! 6. [`widgets`] gives CPUI's tabs, sidebar, combobox, dialogs, toasts and progress bar Segal's
//!    colors and sizes, each through a theme scoped to that widget.

mod color;
#[cfg(test)]
mod rules;
pub mod components;
pub mod setting_surface;
pub mod fonts;
// From kein5/segal#238, e77ed3a.
pub mod compact_controls;
pub mod state_mark;
pub mod step_meter;
pub use step_meter::step_meter;
// Made for the log page and kept free of the app, so that kein5/segal can take the file as it is.
pub mod waterfall;
pub use waterfall::{SpanKind, Waterfall, WaterfallLane, WaterfallSpan, shared_axis, waterfall_strip};
pub use compact_controls::{IconTools,notification_button,percent_slider};
pub mod tool_strip;
pub use tool_strip::{ToolStrip, island_cell, island_command, island_height, tool_island};
pub mod item_list;
pub mod point_menu;
pub mod working_field;
pub use working_field::{FieldWork, working_field};
pub use point_menu::{PointMenu, PointMenuItem, PointMenuResult};
pub mod theme_preview;
mod named_choice;
pub mod node_card;
pub mod themes;
pub mod title_bar;
pub mod tokens;
pub mod widgets;
pub mod compact_text;

pub use compact_text::{centered_line_top, identifier_label, middle_ellipsis, sentence_prefix};
pub use components::{
    NARROW_BREAKPOINT, ReadoutTone, RowDescription, RowInteraction, SETTING_CONTENT_MAX_WIDTH_BASE, TrailingControl,
    lead_description, loading_readout, restart_offer, section_header, setting_content_max_width, setting_group, setting_group_with_hint, setting_row,
    setting_row_label_width, setting_row_trailing, setting_row_trailing_with_lead, setting_row_with_focus,
    setting_row_with_lead, setting_toggle_row, setting_toggle_row_with_lead, status_readout, text_link, text_link_if, trailing_row_label_width,
};
pub use fonts::{
    DEFAULT_LINUX_UI_FONTS, DEFAULT_MACOS_UI_FONTS, DEFAULT_MONO_FONTS, DEFAULT_WINDOWS_UI_FONTS,
    FontConfig, FontStrategy, PRESET_JAPANESE_FAMILIES, PackagedFont, chosen_family, packaged_font,
};
pub use theme_preview::{
    THEME_CARD_WIDTH_BASE, THEME_PREVIEW_HEIGHT_BASE, ThemeCardResponse, ThemePreviewCard,
    paint_theme_preview, theme_preview_card,
};
pub use themes::{CUSTOM_PRESET, DEFAULT_PRESET, PRESETS, ThemeColors, ThemePreset};
pub use title_bar::{
    TITLE_BAR_BUTTON_WIDTH_BASE, TITLE_BAR_HEIGHT_BASE, TitleBarActions, TitleBarButton,
    TitleBarConfig, TitleBarLabels, TitleBarMetrics, TitleBarPointer, TitleBarState, window_border_color,
    window_frame,
};
pub use tokens::{
    SegalMotion, SegalPalette, SegalRadii, SegalScale, SegalSpacing, SegalTheme, SegalTypography, Step,
    UI_SCALING_MAX, UI_SCALING_MIN, contrast_ratio, tint_over,
};
pub use widgets::{
    ConfirmDialog, DangerButton, SIDEBAR_COMPACT_WIDTH_BASE, SIDEBAR_WIDTH_BASE, SidebarEntry, SwitchOptions,
    ToastPlacement, ToastTone,
    combobox, confirm_dialog, danger_button, danger_theme, dialog, focus_when_shown, fold, group, idle_danger_theme, on_raised, place_toasts, progress,
    scaled_switch, separator, sidebar, sidebar_action, sidebar_compact_width, sidebar_entry, sidebar_group,
    sidebar_group_rule, sidebar_item, sidebar_width, tab_panel, tabs, toast,
};
pub use named_choice::{NamedOption, named_choice};
pub use item_list::{
    ItemCommand, ItemConfirmation, ItemEvent, ItemFace, ItemLabels, ItemLine, ItemList, ItemRow, StatusCard, StatusLine,
    item_name_room, item_sidebar_width,
};
pub use state_mark::{ItemMark, mark_turn, paint_item_mark, paint_mark_in};
