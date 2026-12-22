//! Destructive actions share the same safe initial focus and Escape behavior.
use astarot_i18n::keys::cpui::safeguard;
use cpui::Ui;
use segal_cpui::{ConfirmDialog, SegalTheme, confirm_dialog};

/// The key of the question before Stop all, which each window asks over everything else in it.
pub(crate) const STOP_ALL: &str = "stop-all";

pub(crate) fn ask(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    key: &'static str,
    title: &str,
    description: Option<&str>,
    confirm: &str,
) -> bool {
    ui.is_dialog_open(key)
        && confirm_dialog(
            ui,
            theme,
            key,
            ConfirmDialog {
                title,
                description,
                cancel: &safeguard::BACK.to_string(),
                confirm,
                destructive: true,
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Key, Offscreen};

    struct Prompt {
        open: bool,
        accepted: usize,
    }

    impl App for Prompt {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if std::mem::take(&mut self.open) {
                ui.open_dialog("test");
            }
            if ask(ui, &SegalTheme::dark_studio(), "test", &safeguard::QUIT.to_string(),
                Some(&safeguard::QUIT_SCOPE.to_string()), "OK") {
                self.accepted += 1;
            }
        }
    }

    #[test]
    fn escape_and_default_enter_cancel_and_explicit_confirmation_fires_once() {
        for (keys, expected) in [(vec![Key::Escape], 0), (vec![Key::Enter], 0), (vec![Key::Tab, Key::Enter, Key::Enter], 1)] {
            let mut ctx = Context::new(SegalTheme::dark_studio().with_reduced_motion(true).to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(480., 320., 1.).unwrap();
            let mut app = Prompt { open: true, accepted: 0 };
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            for key in keys {
                ctx.input.keys.push(key);
                let _ = ctx.frame(&mut target, &mut app);
            }
            assert_eq!(app.accepted, expected);
        }
    }
}
