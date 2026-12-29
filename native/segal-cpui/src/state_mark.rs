//! The mark of a state: one ring for every state, told apart by what is inside it. A list, a node
//! card, a bar and whatever stands in their place while they are folded draw the same one.
//!
//! The shape alone says the state, and the color repeats it. The words stay with the caller: in
//! the accessible name and the hint, or beside the mark.

use std::f32::consts::{FRAC_PI_2, TAU};

use cpui::{Color, LineCap, Painter, Path, Rect, StrokeStyle, Ui};

use crate::SegalTheme;
use crate::node_card::{INACTIVE_OPACITY, STATUS_ACTIVE_GREEN};

/// What a mark says about its item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemMark {
    /// A pale ring: the item is off.
    Off,
    /// A ring in the warning color: the item is on and none of it runs.
    Stopped,
    /// A turning arc on a faint ring: the item is on its way to run.
    Starting,
    /// A ring in the active color with a dot: the item is on and running.
    Running,
    /// An exclamation mark in a ring in the warning color: the item stands for a reason that can
    /// be put right.
    Attention,
    /// A cross in a ring in the failed color: the item failed, or its state is not known.
    Failed,
}

impl ItemMark {
    pub fn color(self, theme: &SegalTheme) -> Color {
        let c = theme.palette;
        match self {
            Self::Off => c.secondary_text.alpha(INACTIVE_OPACITY),
            Self::Stopped | Self::Attention => c.state_warning,
            Self::Starting => c.state_active,
            Self::Running => {
                if theme.to_cpui_theme().is_dark() {
                    STATUS_ACTIVE_GREEN
                } else {
                    c.success
                }
            }
            Self::Failed => c.state_failed,
        }
    }
}

/// How long the arc of [`ItemMark::Starting`] takes for one turn, in seconds.
const TURN_SECONDS: f32 = 1.2;

/// How far the arc of `mark` has turned, from 0 to 1, for [`paint_item_mark`]. It requests
/// display-synced frames only while `mark` turns in a focused window with motion enabled.
pub fn mark_turn(ui: &mut Ui<'_>, theme: &SegalTheme, mark: ItemMark) -> f32 {
    if mark != ItemMark::Starting || !theme.motion.continuous_enabled(ui) {
        return 0.;
    }
    ui.request_repaint();
    (ui.elapsed().as_secs_f32() / TURN_SECONDS).fract()
}

/// Below this size a ring leaves no room for what stands inside it.
const RINGED: f32 = 12.;

/// Draws `mark` in the square box of `size` at `at`. `turn` is that of [`mark_turn`]. A mark too
/// small for its ring keeps what stands inside it: a disc, an exclamation mark or a cross.
pub fn paint_item_mark(p: &mut Painter<'_>, theme: &SegalTheme, mark: ItemMark, at: (f32, f32), size: f32, turn: f32) {
    paint_mark_in(p, mark, mark.color(theme), at, size, turn);
}

/// [`paint_item_mark`] in a color of the caller's own, for a mark on a dimmed card.
pub fn paint_mark_in(p: &mut Painter<'_>, mark: ItemMark, color: Color, at: (f32, f32), size: f32, turn: f32) {
    let radius = size / 2.;
    let (x, y) = (at.0 + radius, at.1 + radius);
    let line = (size * 0.12).max(1.4);
    let ringed = size >= RINGED;
    // How far what stands inside the ring reaches.
    let inner = if ringed { radius } else { radius * 1.7 };
    let ring = radius - line / 2.;
    let disc = |p: &mut Painter<'_>, x: f32, y: f32, r: f32| p.rounded(Rect::new(x - r, y - r, 2. * r, 2. * r), r, color);
    match mark {
        ItemMark::Off | ItemMark::Stopped => p.circle((x, y), ring, line, color),
        ItemMark::Starting => {
            p.circle((x, y), ring, line, color.alpha(0.28));
            let mut arc = Path::new();
            let from = turn * TAU - FRAC_PI_2;
            arc.arc((x, y), ring, from, from + TAU * 0.3);
            p.stroke_path(&arc, StrokeStyle::new(line).cap(LineCap::Round), color);
        }
        ItemMark::Running if ringed => {
            p.circle((x, y), ring, line, color.alpha(0.6));
            disc(p, x, y, radius * 0.48);
        }
        ItemMark::Running => disc(p, x, y, radius),
        ItemMark::Attention => {
            if ringed {
                p.circle((x, y), ring, line, color);
            }
            let bar = (inner * 0.26).max(1.4);
            p.line((x, y - inner * 0.42), (x, y + inner * 0.06), bar, color);
            disc(p, x, y + inner * 0.42, bar * 0.62);
        }
        ItemMark::Failed => {
            if ringed {
                p.circle((x, y), ring, line, color);
            }
            let (reach, bar) = (inner * 0.28, (inner * 0.24).max(1.4));
            p.line((x - reach, y - reach), (x + reach, y + reach), bar, color);
            p.line((x - reach, y + reach), (x + reach, y - reach), bar, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, MotionEffect, Offscreen};
    use std::time::{Duration, Instant};

    struct Spinner {
        theme: SegalTheme,
        mark: ItemMark,
        turn: f32,
    }

    impl App for Spinner {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.turn = mark_turn(ui, &self.theme, self.mark);
        }
    }

    #[test]
    fn mark_turn_syncs_to_display_refresh_only_while_starting_and_focused() {
        let theme = SegalTheme::lilac();
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut target = Offscreen::new(32., 32., 1.).unwrap();
        let mut app = Spinner { theme, mark: ItemMark::Starting, turn: 0. };
        let start = Instant::now();

        ctx.set_window_focused(true);
        ctx.input.time = Some(start);
        let out0 = ctx.frame(&mut target, &mut app);
        assert!(out0.repaint && out0.wake.is_none());
        let t0 = app.turn;

        ctx.input.time = Some(start + Duration::from_millis(300));
        let out1 = ctx.frame(&mut target, &mut app);
        assert!(out1.repaint && out1.wake.is_none());
        assert!((app.turn - t0 - 0.25).abs() < 0.01, "expected quarter turn, got {t0} -> {}", app.turn);

        // Unfocused window pauses spinning and stops requesting repaints.
        ctx.set_window_focused(false);
        ctx.input.time = Some(start + Duration::from_millis(600));
        let out_bg = ctx.frame(&mut target, &mut app);
        assert!(!out_bg.repaint && out_bg.wake.is_none() && app.turn == 0.);

        // Non-starting marks never animate.
        ctx.set_window_focused(true);
        app.mark = ItemMark::Running;
        let out_idle = ctx.frame(&mut target, &mut app);
        assert!(!out_idle.repaint && out_idle.wake.is_none() && app.turn == 0.);

        // Feedback motion off pauses spinning even while focused and starting.
        let mut ctx_no_fb = Context::new(theme.to_cpui_theme().with_motion_effect(MotionEffect::Feedback, false));
        ctx_no_fb.set_window_focused(true);
        app.mark = ItemMark::Starting;
        let out_no_fb = ctx_no_fb.frame(&mut target, &mut app);
        assert!(!out_no_fb.repaint && out_no_fb.wake.is_none() && app.turn == 0.);
    }
}
