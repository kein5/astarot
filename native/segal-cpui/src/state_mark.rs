//! The mark of a state: one ring for every state, told apart by what is inside it. A list, a node
//! card, a bar and whatever stands in their place while they are folded draw the same one.
//!
//! The shape alone says the state, and the color repeats it. The words stay with the caller: in
//! the accessible name and the hint, or beside the mark.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use cpui::{Color, LineCap, MotionEffect, Painter, Path, Rect, StrokeStyle, Ui};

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
            Self::Running => STATUS_ACTIVE_GREEN,
            Self::Failed => c.state_failed,
        }
    }
}

/// How long the arc of [`ItemMark::Starting`] takes for one turn.
const TURN: Duration = Duration::from_millis(1200);
/// How often it is drawn again. It turns only while something starts.
const STEP: Duration = Duration::from_millis(40);

/// How far the arc of `mark` has turned, from 0 to 1, for [`paint_item_mark`]. It asks for the
/// next frame while `mark` turns: nothing else does, and none of them with less motion.
pub fn mark_turn(ui: &mut Ui<'_>, theme: &SegalTheme, mark: ItemMark) -> f32 {
    static SINCE: OnceLock<Instant> = OnceLock::new();
    if mark != ItemMark::Starting || theme.motion.reduced || !ui.theme().motion_enabled(MotionEffect::Feedback) {
        return 0.;
    }
    let now = ui.input().time.unwrap_or_else(Instant::now);
    ui.request_repaint_after(STEP);
    let since = now.saturating_duration_since(*SINCE.get_or_init(|| now));
    (since.as_secs_f32() / TURN.as_secs_f32()).fract()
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
