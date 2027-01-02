//! One transient keyboard draft in the foreground settings window.
use super::{Arc, Duration, SegalTheme, SettingsApp, Ui, focus_when_shown};
use crate::node_graph::catalog::display_kind_name;
use astarot_i18n::keys::node_graph::stage2 as text;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) const DIALOG: &str = "focused-text-input";

pub(super) struct Draft {
    epoch: u64,
    project: u64,
    id: String,
    route: Option<String>,
    body: String,
    composing: bool,
    pending: Option<Receiver<bool>>,
    unknown: bool,
}

impl SettingsApp {
    pub(super) fn open_focused_text(&mut self, ui: &mut Ui<'_>, project: u64, id: String) {
        let Some(link) = &self.core_link else { return };
        let core = link.backend().core();
        let epoch = core.delivery_epoch();
        let route = core
            .focused_text_target(epoch, project, &id)
            .map(|applied| {
                let label =
                    |n: &astarot_core::controller::messages::plan::free_graph::GraphNode| {
                        let kind = display_kind_name(&n.kind);
                        format!("{} ({})", n.custom_name().unwrap_or(&kind), n.id)
                    };
                let nodes = &applied.graph.nodes;
                let target = nodes.iter().find(|n| n.id == id).expect("validated input");
                let destinations = nodes
                    .iter()
                    .filter(|n| n.id != id && applied.graph.has_enabled_path_in_graph(&id, &n.id))
                    .map(label)
                    .collect::<Vec<_>>();
                format!("{} → {}", label(target), destinations.join(" / "))
            });
        self.focused_text = Some(Draft {
            epoch,
            project,
            id,
            route,
            body: String::new(),
            composing: false,
            pending: None,
            unknown: false,
        });
        ui.open_dialog(DIALOG);
    }

    pub(super) fn show_focused_text(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        let Some(mut draft) = self.focused_text.take() else {
            return;
        };
        let Some(link) = &self.core_link else {
            ui.close_dialog(DIALOG);
            return;
        };
        let core = link.backend().core();
        if !ui.is_dialog_open(DIALOG) || core.delivery_epoch() != draft.epoch {
            ui.close_dialog(DIALOG);
            return;
        }
        let mut delivered = false;
        if let Some(rx) = &draft.pending {
            match rx.try_recv() {
                Ok(true) => {
                    delivered = true;
                    draft.body.clear();
                    draft.pending = None;
                }
                Err(TryRecvError::Empty) => ui.request_repaint_after(Duration::from_millis(50)),
                _ => {
                    draft.unknown = true;
                    draft.pending = None;
                }
            }
        }
        let mut cancel = false;
        let mut submit = false;
        let title = text::KIND_FOCUSED_TEXT_INPUT.to_string();
        let options = segal_cpui::DialogOptions {
            size: segal_cpui::DialogSize::Small,
            close_button: false,
            close_label: None,
        };
        segal_cpui::dialog_with(ui, theme, DIALOG, &title, options, |ui| {
            ui.column()
                .w_fill()
                .gap(theme.spacing.small)
                .children(|ui| {
                    let mut can_submit = None;
                    if let Some(route) = &draft.route {
                        ui.text(route).w_fill();
                        ui.text(text::FOCUSED_WARNING.to_string()).w_fill();
                        let preedit = !ui.input().preedit.is_empty();
                        let composing = std::mem::replace(&mut draft.composing, preedit) || preedit;
                        let foreground = ui.window_focused();
                        let field = ui
                            .text_input(&mut draft.body)
                            .multiline(3)
                            .max_rows(6)
                            .aria_label(title.clone())
                            .w_fill();
                        let field = if draft.pending.is_some() || !foreground {
                            field.read_only()
                        } else {
                            field
                        }
                        .response();
                        if delivered && foreground {
                            ui.focus(&field);
                        } else {
                            focus_when_shown(ui, &field);
                        }
                        if draft.unknown {
                            ui.text(text::FOCUSED_UNKNOWN.to_string()).w_fill();
                        }
                        let invalid = draft.body.trim().is_empty()
                            || draft.body.contains('\0')
                            || draft.body.len() > 16 * 1024;
                        if draft.pending.is_some() {
                            ui.text(text::FOCUSED_SENDING.to_string()).w_fill();
                        } else if invalid && !draft.body.is_empty() {
                            ui.text(text::FOCUSED_INVALID.to_string()).w_fill();
                        }
                        can_submit = Some(
                            foreground
                                && !composing
                                && !invalid
                                && draft.pending.is_none(),
                        );
                    } else {
                        ui.text(text::FOCUSED_APPLY.to_string()).w_fill();
                    }
                    segal_cpui::dialog_footer(ui, theme, |ui| {
                        cancel = ui
                            .button(text::FOCUSED_CANCEL.to_string())
                            .outline()
                            .clicked();
                        if let Some(ready) = can_submit {
                            submit = segal_cpui::widgets::primary_action(
                                ui,
                                &text::FOCUSED_SEND.to_string(),
                                !ready,
                            )
                            .clicked()
                                && ready;
                        }
                    });
                });
        });
        if !ui.is_dialog_open(DIALOG)
            && draft.composing
            && ui.input().keys.contains(&cpui::Key::Escape)
        {
            // Escape belongs to the IME before it belongs to the dialog.
            draft.composing = false;
            ui.open_dialog(DIALOG);
        }
        if cancel || !ui.is_dialog_open(DIALOG) {
            ui.close_dialog(DIALOG);
            return;
        }
        if submit {
            let core = Arc::clone(core);
            let (epoch, project, id, body) = (
                draft.epoch,
                draft.project,
                draft.id.clone(),
                draft.body.clone(),
            );
            let (tx, rx) = mpsc::channel();
            draft.pending = Some(rx);
            draft.unknown = false;
            // A failed spawn drops the sender. Treat it like any other missing acknowledgement.
            let _ = std::thread::Builder::new()
                .name("focused-text".into())
                .spawn(move || {
                    let _ = tx.send(core.send_focused_text(epoch, project, &id, &body));
                });
            ui.request_repaint();
        }
        self.focused_text = Some(draft);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::{CoreLink, Hooks};
    use astarot_core::config::{Environment, Platform as CorePlatform};
    use astarot_platform::Platform;
    use cpui::{App, Context, Key, Offscreen};
    use segal_cpui::FontConfig;

    struct Host(SettingsApp, Option<(u64, String)>);

    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some((project, id)) = self.1.take() {
                self.0.open_focused_text(ui, project, id);
            }
            let theme = *self.0.theme();
            self.0.show_focused_text(ui, &theme);
        }
    }

    fn with_keyboard(
        exercise: impl FnOnce(&mut Context, &mut Offscreen, &mut Host, Receiver<String>),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().into(),
            app_dir: dir.path().into(),
            data_dir: dir.path().into(),
            platform: CorePlatform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        let link = CoreLink::start(options, Hooks::default());
        let core = link.backend().core();
        let mut project = core.default_project().duplicate("Keyboard".into());
        let id = project
            .graph
            .add_node("core.focused_text_input", [0, 0])
            .unwrap();
        project
            .graph
            .connect_ports(&id, "text", "tts.self", "text")
            .unwrap();
        project.graph.set_node_enabled(&id, true).unwrap();
        let saved = core.save_project(project).unwrap();
        let target = (saved.id, id);
        assert!(core.select_project(saved, core.revoke_delivery()));
        let (tx, rx) = mpsc::channel();
        core.set_message_hooks(
            None,
            Some(Arc::new(move |msg| {
                tx.send(msg.message.clone()).unwrap();
                Ok(())
            })),
        );
        let app = SettingsApp::new(
            Arc::clone(core.config()),
            Platform::noop("0.10.0-test", true),
            FontConfig::default(),
        )
        .with_core_link(Arc::clone(&link))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        let mut screen = Offscreen::new(480., 640., 1.).unwrap();
        let mut host = Host(app, Some(target));
        for _ in 0..3 {
            let _ = ctx.frame(&mut screen, &mut host);
        }
        exercise(&mut ctx, &mut screen, &mut host, rx);
        core.revoke_delivery();
        let _ = ctx.frame(&mut screen, &mut host);
        assert!(host.0.focused_text.is_none());
        let _ = link.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn focused_text_mock_keyboard_commits_to_draft_and_only_send_delivers() {
        with_keyboard(|ctx, screen, host, rx| {
            ctx.input.preedit = "きょう".into();
            let _ = ctx.frame(screen, host);
            ctx.input.preedit.clear();
            ctx.input.text = "今日🐈".into();
            ctx.input.push_key(Key::Enter);
            let _ = ctx.frame(screen, host);
            let _ = ctx.frame(screen, host);
            let body = host.0.focused_text.as_ref().unwrap().body.clone();
            assert_eq!(body.trim(), "今日🐈");
            assert!(rx.try_recv().is_err());
            // dialog_footer places Cancel before Send; two Tabs move from the draft field to Send.
            ctx.input.push_key(Key::Tab);
            let _ = ctx.frame(screen, host);
            ctx.input.push_key(Key::Tab);
            let _ = ctx.frame(screen, host);
            ctx.input.push_key(Key::Enter);
            let _ = ctx.frame(screen, host);
            assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), body);
        });
    }

    #[test]
    fn focused_text_accepts_repeated_unicode_input_without_an_enter_key() {
        with_keyboard(|ctx, screen, host, rx| {
            ctx.set_window_focused(false);
            ctx.input.text = "ignored".into();
            let _ = ctx.frame(screen, host);
            assert!(host.0.focused_text.as_ref().unwrap().body.is_empty());
            ctx.set_window_focused(true);
            let _ = ctx.frame(screen, host);

            // A keyboard can commit a whole phrase or send it in chunks across frames.
            for chunks in [&["日本語", " ", "ABC"][..], &["次の文🐈"][..]] {
                let message = chunks.concat();
                for chunk in chunks {
                    ctx.input.text.push_str(chunk);
                    let _ = ctx.frame(screen, host);
                }
                assert_eq!(host.0.focused_text.as_ref().unwrap().body, message);
                assert!(rx.try_recv().is_err());
                // dialog_footer places Cancel before Send; two Tabs move from the draft field to Send.
                ctx.input.push_key(Key::Tab);
                let _ = ctx.frame(screen, host);
                ctx.input.push_key(Key::Tab);
                let _ = ctx.frame(screen, host);
                ctx.input.push_key(Key::Enter);
                let _ = ctx.frame(screen, host);
                assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), message);
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                while host.0.focused_text.as_ref().unwrap().pending.is_some() {
                    assert!(std::time::Instant::now() < deadline);
                    let _ = ctx.frame(screen, host);
                }
                assert!(host.0.focused_text.as_ref().unwrap().body.is_empty());
            }
        });
    }
}
