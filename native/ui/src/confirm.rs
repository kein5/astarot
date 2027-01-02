//! Destructive actions share the same safe initial focus and Escape behavior.
use astarot_i18n::keys::cpui::safeguard;
use cpui::{Rect, Sizing, Theme, Ui};
use segal_cpui::{SegalTheme, danger_theme, dialog};

/// The answers stand as a pair in the same edge: the one that acts is the app's danger button, with
/// red words. CPUI's alert draws that answer without an edge and has no way to give it one. This is
/// the dialog of the app's other questions, which keeps what the alert does: the keyboard starts on
/// the way back, and a press outside is no answer.
pub(crate) fn ask(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    key: &'static str,
    title: &str,
    description: Option<&str>,
    confirm: &str,
) -> bool {
    if !ui.is_dialog_open(key) {
        return false;
    }
    let answer = dialog(ui, theme, key, title, |ui| {
        if let Some(description) = description {
            // As close under the title as in an alert.
            let gap = ui.theme().spacing;
            ui.column().w_fill().mt(-1.25 * gap).children(|ui| {
                segal_cpui::view!(ui, theme, {
                    <text class="text-muted">{description}</text>
                });
            });
        }
        answers(ui, theme, |ui| {
            let back = ui.button(safeguard::BACK.to_string()).outline().response();
            ui.focus_on_open(&back);
            let confirm = ui.with_theme(danger_theme(&ui.theme(), theme), |ui| ui.button(confirm).outline().response());
            // A press on the panel leaves the keyboard with the answers.
            if ui.input().released && !back.focused() && !confirm.focused() {
                ui.focus(&back);
            }
            (back.clicked(), confirm.clicked())
        })
    });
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

/// The answers at the end of a question, side by side where they fit. Each is drawn with an
/// outline on the dialog's own ground, so that all of them have the same edge.
pub(crate) fn answers<R>(ui: &mut Ui<'_>, theme: &SegalTheme, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let base = ui.theme();
    ui.key("dialog-footer", |ui| {
        ui.with_theme(Theme { surface: theme.palette.dialog, ..base }, |ui| {
            segal_cpui::dialog_footer(ui, theme, body)
        })
    })
}

/// Inline confirmation button that replaces Stop all or Quit in place for a short window.
/// `remaining` is `1.0` when just armed and shrinks to `0.0` as the timeout elapses, drawn
/// directly on the button as a subtle wash and a bottom countdown bar.
pub(crate) fn armed_button(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    remaining: f32,
    small: bool,
) -> cpui::Response {
    let base_danger = danger_theme(&ui.theme(), theme);
    let accent = base_danger.foreground;
    let scoped = Theme {
        surface: segal_cpui::tint_over(accent.alpha(0.18), base_danger.surface),
        border: accent.alpha(0.8),
        border_strong: accent,
        foreground: accent,
        ..base_danger
    };
    let radius = scoped.radius;
    let remaining = remaining.clamp(0.0, 1.0);
    ui.stack().children(|ui| {
        let response = ui.with_theme(scoped, |ui| {
            let mut button = ui.button(label).outline().aria_label(label);
            if small {
                button = button.small();
            }
            if let Some(desc) = description {
                button = button.aria_description(desc);
            }
            button.response()
        });
        if let Some(desc) = description {
            segal_cpui::tooltip(ui, theme, &response, desc).side(cpui::Side::Top);
        }
        ui.canvas(Sizing::FILL, Sizing::FILL)
            .pointer_events_none()
            .rounded(radius)
            .paint(move |p| {
                let (w, h) = p.size();
                if w <= 0.0 || h <= 0.0 || remaining <= 0.0 {
                    return;
                }
                let inner = (h - 4.).max(0.);
                let fill = (w - 4.).max(0.) * remaining;
                let r = (radius - 2.).max(0.).min(inner * 0.5);
                p.rounded(Rect::new(2., 2., fill, inner), r.min(fill * 0.5), accent.alpha(0.16));
                let track = (w - 4. - 2. * r).max(0.) * remaining;
                p.rounded(Rect::new(2. + r, h - 5., track, 3.), 1.5_f32.min(track * 0.5), accent);
            });
        response
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::accesskit::Role;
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
            let (theme, title, scope) = (SegalTheme::lilac(), safeguard::QUIT.to_string(), safeguard::QUIT_UNSAVED.to_string());
            self.accepted += usize::from(ask(ui, &theme, "test", &title, Some(&scope), "OK"));
        }
    }

    fn asked() -> (Prompt, Context, Offscreen) {
        let mut ctx = Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(640., 480., 1.).unwrap();
        let mut app = Prompt { open: true, accepted: 0 };
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        (app, ctx, target)
    }

    /// The bounds of the way back and of the confirmation, while the dialog is open.
    fn places(ctx: &mut Context) -> Vec<cpui::accesskit::Rect> {
        let nodes = ctx.accessibility().nodes;
        [safeguard::BACK.to_string(), "OK".to_owned()].iter().filter_map(|name| {
            nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(name)).and_then(|(_, n)| n.bounds())
        }).collect()
    }

    #[test]
    fn escape_and_default_enter_cancel_and_explicit_confirmation_fires_once() {
        let _lang = astarot_i18n::testing::use_language("ja");
        for (keys, expected) in [(vec![Key::Escape], 0), (vec![Key::Enter], 0), (vec![Key::Tab, Key::Enter, Key::Enter], 1)] {
            let (mut app, mut ctx, mut target) = asked();
            assert_eq!(places(&mut ctx).len(), 2);
            for key in &keys {
                ctx.input.push_key(*key);
                let _ = ctx.frame(&mut target, &mut app);
            }
            assert_eq!(app.accepted, expected, "{keys:?}");
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            assert!(places(&mut ctx).is_empty(), "{keys:?}: the question is gone");
        }
    }

    #[test]
    fn a_press_outside_or_on_the_panel_is_no_answer_and_leaves_the_keyboard_on_the_way_back() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let (mut app, mut ctx, mut target) = asked();
        let back = places(&mut ctx)[0];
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
            assert_eq!(places(&mut ctx).len(), 2, "{at:?}: still asked");
            let tree = ctx.accessibility();
            let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().map(str::to_owned));
            assert_eq!(focused, Some(safeguard::BACK.to_string()), "{at:?}");
            assert_eq!(app.accepted, 0, "{at:?}");
        }
    }

    /// The two answers of [`ask`] stand as a pair, and only the one that stops is red.
    #[test]
    fn both_answers_have_an_edge_and_the_dangerous_one_keeps_its_color() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let (_, mut ctx, target) = asked();
        let shot = target.snapshot();
        let pixel = |x: f64, y: f64| {
            let argb = shot.pixels[y as usize * shot.width as usize + x as usize];
            [16, 8, 0].map(|shift| i32::from((argb >> shift) as u8))
        };
        let bounds = places(&mut ctx);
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
