//! Shared settings surfaces. The control keeps its own hit target and focus indicator.
use crate::tokens::SegalTheme;
use cpui::{FontWeight, Ui, accesskit::Role};

/// Group rows by heading and spacing without drawing a box or dividing lines.
pub fn setting_group(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
        // The heading starts where its card does, under the page's own name.
        ui.row().w_fill().children(|ui| {
            ui.text(title)
                .aria_role(Role::Heading)
                .aria_label(title)
                .text_size(theme.typography.subheading)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.palette.secondary_text);
        });
        ui.column()
            .w_fill()
            .px(theme.spacing.medium)
            .py(theme.spacing.small)
            .gap(theme.spacing.xsmall)
            .bg(theme.palette.surface)
            .rounded(theme.radii.group)
            .children(body);
    });
}

/// The background belongs to the whole row, including the trailing switch and its padding. It
/// reaches a little past what the row holds, so that the words do not touch its edge. It is one
/// neutral shade for the pointer and the keyboard: what goes wrong is said in color on it, and the
/// control that has the keyboard has its ring.
pub fn setting_surface(ui: &mut Ui<'_>, theme: &SegalTheme, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column()
        .w_fill()
        .mx(-theme.spacing.small)
        .px(theme.spacing.small)
        .rounded(theme.radii.control)
        .hover(|s| s.bg(theme.palette.secondary_hover))
        .focus_within(|s| s.bg(theme.palette.secondary_hover))
        .children(body);
}
