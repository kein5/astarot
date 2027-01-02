//! The sidebar opens one panel over the current workspace. CPUI owns focus, the
//! backdrop, dismissal with Escape and restoration of the previous focus.
use astarot_i18n::keys::node_graph::sidebar;
use cpui::{IconName, Ui};
use segal_cpui::{SegalTheme, focus_when_shown};

use super::PageId;

pub(crate) const SIDEBAR_DIALOG: &str = "sidebar-panel";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SidebarDialog {
    Settings,
    Models,
    Resources,
    Hotkeys,
}

impl SidebarDialog {
    pub(super) fn size(self, width: f32, height: f32, scale: f32) -> (f32, f32) {
        // Every sidebar modal matches the Settings modal dimensions so switching between
        // Settings, Models, Resources, and Hotkeys keeps one consistent frame.
        let _ = self;
        let (max_width, max_height) = (1000., 800.);
        let margin = if width < 900. || height < 700. { 16. } else { 48. };
        ((width - 2. * margin).clamp(1., max_width * scale), (height - 2. * margin).clamp(1., max_height * scale))
    }
}

pub(super) fn show_sidebar_dialog(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    dialog: SidebarDialog,
    (width, height): (f32, f32),
    body: impl FnOnce(&mut Ui<'_>),
) {
    let title = match dialog {
        SidebarDialog::Settings => sidebar::SETTINGS,
        SidebarDialog::Models => sidebar::MODELS,
        SidebarDialog::Resources => sidebar::RESOURCES,
        SidebarDialog::Hotkeys => PageId::Hotkeys.label(),
    };
    let pad = theme.spacing.medium;
    ui.dialog(SIDEBAR_DIALOG).title(title.to_string())
        .panel(|style| theme.panel_background(style).w(width).h(height).p(pad)
            .gap(theme.spacing.medium).bg(theme.palette.canvas)
            .rounded(theme.radii.dialog).border(1., theme.palette.dialog_border))
        .children(|ui| {
            ui.column().absolute().top(pad * 0.5).right(pad).children(|ui| {
                let close = sidebar::CLOSE_DIALOG.to_string();
                let (style, side) = crate::icon_square(ui, true);
                let button = ui.with_theme(style, |ui| {
                    ui.button("").w(side).icon(IconName::Close).ghost().small()
                        .aria_label(&close).response()
                });
                segal_cpui::tooltip(ui, theme, &button, &close);
                focus_when_shown(ui, &button);
                if button.clicked() {
                    ui.close_dialog(SIDEBAR_DIALOG);
                }
            });
            body(ui);
        });
}
