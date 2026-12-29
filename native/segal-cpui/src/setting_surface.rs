//! Shared settings surfaces. The control keeps its own hit target and focus indicator.
use crate::tokens::SegalTheme;
use cpui::{FontWeight, Ui, accesskit::Role};

/// Group rows by heading and spacing on a rounded surface card.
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

/// Fade only edges with more rows beyond the viewport. The overlay never takes input.
pub fn scroll_edges(ui: &mut Ui<'_>, background: cpui::Color, area: &cpui::Response, content: &cpui::Response) {
    let view = area.rect();
    let rows = content.rect();
    let more_above = ui.scroll_offset(area) > 0.5;
    let more_below = rows.y + rows.h > view.y + view.h + 0.5;
    ui.canvas(cpui::Sizing::FILL, cpui::Sizing::FILL).pointer_events_none().paint(move |p| {
        let (w, h) = p.size();
        let depth = 26_f32.min(h / 2.);
        for i in 0..depth as usize {
            let y = i as f32;
            let tint = background.alpha(0.86 * (1. - y / depth));
            if more_above { p.rect(cpui::Rect::new(0., y, w, 1.), tint); }
            if more_below { p.rect(cpui::Rect::new(0., h - y - 1., w, 1.), tint); }
        }
    });
}
