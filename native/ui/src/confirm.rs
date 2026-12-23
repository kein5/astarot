//! Destructive actions share the same safe initial focus and Escape behavior.
use astarot_i18n::keys::cpui::safeguard;
use cpui::{Theme, Ui};
use segal_cpui::{ConfirmDialog, SegalTheme, confirm_dialog, danger_theme, dialog};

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

/// [`ask`] with both answers in the same edge, so that they stand as a pair: the one that stops is
/// the app's danger button, with red words. CPUI's alert draws that answer without an edge and has
/// no way to give it one. This is the dialog of the app's other questions, which keeps what the
/// alert does: the keyboard starts on the way back, and a press outside is no answer.
pub(crate) fn ask_with_edges(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    key: &'static str,
    title: &str,
    description: &str,
    confirm: &str,
) -> bool {
    if !ui.is_dialog_open(key) {
        return false;
    }
    let outer = ui.theme();
    let on_dialog = Theme { surface: theme.palette.dialog, ..outer };
    let gap = outer.spacing;
    let body = |ui: &mut Ui<'_>| {
        // As close under the title as in an alert.
        ui.column().w_fill().mt(-1.25 * gap).children(|ui| {
            ui.text(description).text_color(theme.palette.description_text);
        });
        ui.row().w_fill().gap(gap).justify_end().children(|ui| {
            let back = ui.button(safeguard::BACK.to_string()).outline().response();
            ui.focus_on_open(&back);
            let confirm = ui.with_theme(danger_theme(&on_dialog, theme), |ui| ui.button(confirm).outline().response());
            // A press on the panel leaves the keyboard with the answers.
            if ui.input().released && !back.focused() && !confirm.focused() {
                ui.focus(&back);
            }
            (back.clicked(), confirm.clicked())
        })
    };
    let answer = dialog(ui, theme, key, title, |ui| ui.with_theme(on_dialog, body));
    let (back, confirmed) = answer.unwrap_or_default();
    if back || confirmed {
        ui.close_dialog(key);
    } else if ui.dialog_dismissed(key) && ui.input().released {
        // A press outside closed it, which is not an answer. Escape is one.
        ui.open_dialog(key);
        ui.request_repaint();
    }
    confirmed
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::accesskit::Role;
    use cpui::{App, Context, Key, Offscreen};

    /// [`ask`], or with `edges` [`ask_with_edges`].
    struct Prompt {
        edges: bool,
        open: bool,
        accepted: usize,
    }

    impl App for Prompt {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if std::mem::take(&mut self.open) {
                ui.open_dialog("test");
            }
            let (theme, title, scope) = (SegalTheme::dark_studio(), safeguard::QUIT.to_string(), safeguard::QUIT_SCOPE.to_string());
            self.accepted += usize::from(if self.edges {
                ask_with_edges(ui, &theme, "test", &title, &scope, "OK")
            } else {
                ask(ui, &theme, "test", &title, Some(&scope), "OK")
            });
        }
    }

    fn asked(edges: bool) -> (Prompt, Context, Offscreen) {
        let mut ctx = Context::new(SegalTheme::dark_studio().with_reduced_motion(true).to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(640., 480., 1.).unwrap();
        let mut app = Prompt { edges, open: true, accepted: 0 };
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        (app, ctx, target)
    }

    /// The bounds of the way back and of the confirmation, while the dialog is open.
    fn answers(ctx: &mut Context) -> Vec<cpui::accesskit::Rect> {
        let nodes = ctx.accessibility().nodes;
        [safeguard::BACK.to_string(), "OK".to_owned()].iter().filter_map(|name| {
            nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(name)).and_then(|(_, n)| n.bounds())
        }).collect()
    }

    #[test]
    fn escape_and_default_enter_cancel_and_explicit_confirmation_fires_once() {
        for edges in [false, true] {
            for (keys, expected) in [(vec![Key::Escape], 0), (vec![Key::Enter], 0), (vec![Key::Tab, Key::Enter, Key::Enter], 1)] {
                let (mut app, mut ctx, mut target) = asked(edges);
                assert_eq!(answers(&mut ctx).len(), 2, "{edges}");
                for key in &keys {
                    ctx.input.push_key(*key);
                    let _ = ctx.frame(&mut target, &mut app);
                }
                assert_eq!(app.accepted, expected, "{edges} {keys:?}");
                for _ in 0..3 {
                    let _ = ctx.frame(&mut target, &mut app);
                }
                assert!(answers(&mut ctx).is_empty(), "{edges} {keys:?}: the question is gone");
            }
        }
    }

    #[test]
    fn a_press_outside_or_on_the_panel_is_no_answer_and_leaves_the_keyboard_on_the_way_back() {
        for edges in [false, true] {
            let (mut app, mut ctx, mut target) = asked(edges);
            let back = answers(&mut ctx)[0];
            for at in [(4., 4.), (back.x0 as f32 - 40., back.y0 as f32 + 4.)] {
                ctx.input.pointer = Some(at);
                (ctx.input.pressed, ctx.input.down) = (true, true);
                let _ = ctx.frame(&mut target, &mut app);
                (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
                let _ = ctx.frame(&mut target, &mut app);
                ctx.input.released = false;
                for _ in 0..4 {
                    let _ = ctx.frame(&mut target, &mut app);
                }
                assert_eq!(answers(&mut ctx).len(), 2, "{edges} {at:?}: still asked");
                let tree = ctx.accessibility();
                let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().map(str::to_owned));
                assert_eq!(focused, Some(safeguard::BACK.to_string()), "{edges} {at:?}");
                assert_eq!(app.accepted, 0, "{edges} {at:?}");
            }
        }
    }

    /// The two answers of [`ask_with_edges`] stand as a pair, and only the one that stops is red.
    #[test]
    fn both_answers_have_an_edge_and_the_dangerous_one_keeps_its_color() {
        let (_, mut ctx, target) = asked(true);
        let shot = target.snapshot();
        let pixel = |x: f64, y: f64| {
            let argb = shot.pixels[y as usize * shot.width as usize + x as usize];
            [16, 8, 0].map(|shift| i32::from((argb >> shift) as u8))
        };
        let bounds = answers(&mut ctx);
        assert_eq!((bounds[0].y0, bounds[0].y1), (bounds[1].y0, bounds[1].y1), "side by side");
        let red = bounds.iter().map(|b| {
            let (ground, y) = (pixel(b.x0 - 6., b.y0 - 6.), (b.y0 + b.y1) / 2.);
            for x in [b.x0, b.x1 - 1.] {
                let edge = (-1..=1).map(|dx| pixel(x + f64::from(dx), y)).any(|c| c.iter().zip(ground).any(|(a, b)| (a - b).abs() > 12));
                assert!(edge, "no edge at {x}, {y}");
            }
            // The strongest red among the words.
            (b.x0 as u32 + 6..b.x1 as u32 - 6).flat_map(|x| (b.y0 as u32 + 6..b.y1 as u32 - 6).map(move |y| (x, y)))
                .map(|(x, y)| pixel(x.into(), y.into())).map(|[r, g, b]| r - g.max(b)).max().unwrap()
        }).collect::<Vec<_>>();
        assert!(red[0] < 30 && red[1] > 60, "{red:?}");
    }
}
