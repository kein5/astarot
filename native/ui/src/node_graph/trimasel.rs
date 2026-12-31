//! One installer per settings window, shared by every VR Keyboard node.
use std::path::PathBuf;
use std::thread::JoinHandle;

use astarot_i18n::{keys::node_graph::stage2 as text, tr};
use astarot_ops::downloads::trimasel::{self, SIZE, SUPPORTED, VERSION};
use cpui::Ui;

use super::inspector::InspectorRowLayout;

#[derive(Clone, Copy)]
enum Action { Install, Launch, Uninstall }

#[derive(Default)]
pub(crate) struct Installer {
    pub data: Option<PathBuf>,
    installed: Option<bool>,
    worker: Option<(Action, JoinHandle<bool>)>,
    failed: Option<Action>,
}

impl Installer {
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, rows: &InspectorRowLayout<'_>, unlocked: bool) {
        rows.section(ui, "TRIMASEL", |ui| {
            let Some(data) = self.data.as_deref().filter(|_| SUPPORTED) else {
                ui.text(text::TRIMASEL_UNAVAILABLE.to_string()).w_fill();
                return;
            };
            if let Some((action, worker)) = self.worker.take() {
                if !worker.is_finished() {
                    self.worker = Some((action, worker));
                    ui.text(text::TRIMASEL_BUSY.to_string()).w_fill();
                    ui.request_repaint_after(crate::fetch_flow::POLL_EVERY);
                    return;
                }
                self.failed = (!matches!(worker.join(), Ok(true))).then_some(action);
                self.installed = None;
            }
            let installed = *self.installed.get_or_insert_with(|| trimasel::installed(data));
            if let Some(failure) = self.failed {
                let message = match failure {
                    Action::Install => text::TRIMASEL_INSTALL_FAILED.to_string(),
                    Action::Launch => text::TRIMASEL_LAUNCH_FAILED.to_string(),
                    Action::Uninstall => text::TRIMASEL_REMOVE_FAILED.to_string(),
                };
                ui.text(message).w_fill();
            }
            let mut request = None;
            if installed {
                let label = tr!(text::TRIMASEL_INSTALLED, version = VERSION).to_string();
                if rows.action_row(ui, "trimasel-launch", &label, None,
                    &text::TRIMASEL_LAUNCH.to_string(), None, true, !unlocked).clicked() {
                    request = Some(Action::Launch);
                }
                rows.divider(ui);
                rows.stacked_row(ui, &text::TRIMASEL_REMOVE_HINT.to_string(), None, |ui| {
                    if ui.button(text::TRIMASEL_REMOVE.to_string()).small().outline().disabled(!unlocked).response().clicked() {
                        request = Some(Action::Uninstall);
                    }
                });
            } else {
                let source = tr!(text::TRIMASEL_SOURCE, version = VERSION, size = format!("{:.1}", SIZE as f64 / 1_000_000.0)).to_string();
                rows.stacked_row(ui, &text::TRIMASEL_GUIDE.to_string(), Some(&source), |ui| {
                    if ui.button(text::TRIMASEL_INSTALL.to_string()).small().primary().disabled(!unlocked).response().clicked() {
                        request = Some(Action::Install);
                    }
                });
            }
            if let Some(action) = request.filter(|_| unlocked) {
                let data = data.to_owned();
                let worker = std::thread::spawn(move || match action {
                    Action::Install => trimasel::install(&data),
                    Action::Launch => trimasel::launch(&data),
                    Action::Uninstall => trimasel::uninstall(&data),
                }.is_ok());
                self.worker = Some((action, worker));
                ui.request_repaint();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, accesskit::Role};
    use segal_cpui::SegalTheme;

    #[test]
    fn trimasel_controls_follow_installation_without_starting_work_on_render() {
        struct Panel(Installer, SegalTheme);
        impl App for Panel {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &InspectorRowLayout::new(&self.1, true), true);
            }
        }
        let temp = tempfile::tempdir().unwrap();
        for lang in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(lang);
            for installed in [false, true] {
                let mut app = Panel(Installer {
                    data: Some(temp.path().to_owned()), installed: Some(installed), ..Default::default()
                }, SegalTheme::lilac());
                let mut ctx = Context::new(app.1.to_cpui_theme());
                let fonts = segal_cpui::FontConfig::default().to_cpui_font_set();
                let mut target = Offscreen::with_fonts(310., 500., 1., &fonts).unwrap();
                for _ in 0..2 { let _ = ctx.frame(&mut target, &mut app); }
                let tree = ctx.accessibility();
                let button = |label: String| tree.nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(&label));
                assert_eq!(button(text::TRIMASEL_INSTALL.to_string()), SUPPORTED && !installed);
                assert_eq!(button(text::TRIMASEL_LAUNCH.to_string()), SUPPORTED && installed);
                assert_eq!(button(text::TRIMASEL_REMOVE.to_string()), SUPPORTED && installed);
                assert!(app.0.worker.is_none());
            }
        }
    }
}
