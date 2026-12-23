//! The pages of the app inside VR: a launcher on the left wrist and the panel it opens.
//!
//! The app draws each page as a picture and hands it to [`Overlay::show_pane`]; the engine says
//! where it hangs, when it shows and what the controllers do on it ([`Overlay::pane_events`]).
//! A page knows nothing of SteamVR, and the engine nothing of what a page shows.
//!
//! The launcher shows while the user looks at the wrist. The panel opens before the eyes and
//! stays there in the play space.
//!
//! [`Overlay::show_pane`]: crate::engine::Overlay::show_pane
//! [`Overlay::pane_events`]: crate::engine::Overlay::pane_events

use crate::math::{self, Mat34, Mat4, Tracker};
use crate::pose;

/// A page of the app inside VR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Launcher,
    Panel,
}

impl Pane {
    pub const ALL: [Pane; 2] = [Pane::Launcher, Pane::Panel];

    /// The name of its overlay in SteamVR.
    pub fn overlay_key(self) -> &'static str {
        match self {
            Self::Launcher => "ASTAROT_launcher",
            Self::Panel => "ASTAROT_panel",
        }
    }

    pub fn width_m(self) -> f64 {
        match self {
            Self::Launcher => 0.18,
            Self::Panel => 0.5,
        }
    }

    /// Drawn over the captions, and under the pointer's marks.
    pub(crate) fn sort_order(self) -> u32 {
        match self {
            Self::Panel => 40,
            Self::Launcher => 50,
        }
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// What a page shows: RGBA with straight alpha, from the top left.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// What the laser and the trigger do on a page. A place is a share of the page's width and
/// height, from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaneInput {
    Move { x: f64, y: f64 },
    /// The trigger was pressed there.
    Down { x: f64, y: f64 },
    Up { x: f64, y: f64 },
    /// The stick scrolls by this share of the page's height, positive downwards.
    Scroll { x: f64, y: f64, by: f64 },
    /// The laser left. A press that was held is given up, not let go: it is no click.
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneEvent {
    pub pane: Pane,
    pub input: PaneInput,
}

/// Whether the panel is there to be seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelView {
    #[default]
    Closed,
    /// Open. `in_sight` is false once the user turned away from it or went far from it.
    Open { in_sight: bool },
}

/// How the pages stand now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneView {
    /// SteamVR has the pages, so a picture given now can be seen.
    pub connected: bool,
    /// The launcher is looked at.
    pub launcher: bool,
    pub panel: PanelView,
    /// The captions are out of sight for now.
    pub captions_hidden: bool,
}

/// Where the launcher hangs on the left wrist, from the hand's base ([`Tracker::base`]), in
/// metres and degrees: that of the VR UI up to 0.9.0.
const LAUNCHER_POSITION: [f64; 6] = [0.0641, -0.0416, -0.0063, 9.3648, -22.0338, -17.1646];

/// The launcher from the left controller.
pub fn launcher_pose() -> Mat34 {
    math::relative_pose(Tracker::LeftHand, LAUNCHER_POSITION)
}

/// The launcher shows when its face turns to the head within this angle and it is within the show
/// angle of the gaze. It hides past the face angle plus the margin, or past the hide angle.
const FACE_DEG: f64 = 45.0;
const FACE_MARGIN_DEG: f64 = 10.0;
const GAZE_SHOW_DEG: f64 = 40.0;
const GAZE_HIDE_DEG: f64 = 45.0;
const SHOW_AFTER_SEC: f64 = 0.05;
const HIDE_AFTER_SEC: f64 = 0.3;
const FADE_SEC: f64 = 0.1;
/// Fresh on screen the launcher takes no press, so that turning the wrist does not press it.
const INPUT_DELAY_SEC: f64 = 0.2;
/// The longest step the fade takes in one tick.
const MAX_STEP_SEC: f64 = 0.1;

/// The launcher on the wrist: shown while the user looks at the wrist, after a short wait each
/// way, fading in and out. Times are seconds given by the caller, so tests step through time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LauncherSight {
    pub shown: bool,
    pub alpha: f64,
    /// Whether it takes a press.
    pub interactive: bool,
    shown_at: f64,
    change_since: Option<f64>,
    previous: Option<f64>,
}

impl LauncherSight {
    /// One tick. `launcher` and `head` are poses in the room; without either it goes away.
    /// `pointed` is whether the laser is on it: it then stays as it is.
    pub fn update(&mut self, now: f64, launcher: Option<&Mat4>, head: Option<&Mat4>, pointed: bool) {
        let step = self.previous.map_or(0.0, |previous| (now - previous).clamp(0.0, MAX_STEP_SEC));
        self.previous = Some(now);
        let want = match (launcher, head) {
            (Some(_), Some(_)) if pointed => self.shown,
            (Some(launcher), Some(head)) if self.shown => pose::is_looked_at(launcher, head, FACE_DEG + FACE_MARGIN_DEG, GAZE_HIDE_DEG),
            (Some(launcher), Some(head)) => pose::is_looked_at(launcher, head, FACE_DEG, GAZE_SHOW_DEG),
            _ => false,
        };
        if want == self.shown {
            self.change_since = None;
        } else {
            let since = *self.change_since.get_or_insert(now);
            if now - since >= if want { SHOW_AFTER_SEC } else { HIDE_AFTER_SEC } {
                self.shown = want;
                self.change_since = None;
                if want {
                    self.shown_at = now;
                }
            }
        }
        self.alpha = if self.shown { (self.alpha + step / FADE_SEC).min(1.0) } else { (self.alpha - step / FADE_SEC).max(0.0) };
        self.interactive = self.shown && self.alpha >= 1.0 && now - self.shown_at >= INPUT_DELAY_SEC;
    }

    /// Whether it is on its way in or out, which wants quicker ticks.
    pub fn fading(&self) -> bool {
        self.change_since.is_some() || self.alpha > 0.0 && self.alpha < 1.0
    }
}

/// Where the laser meets a page, as a share of the page's width and height from its top left.
/// SteamVR's `v` counts in widths from the page's middle ([`uv_to_pixel`](crate::layout::uv_to_pixel)).
pub(crate) fn place_on(uv: (f64, f64), width: u32, height: u32) -> (f64, f64) {
    let across = f64::from(width) / f64::from(height.max(1));
    (uv.0.clamp(0.0, 1.0), (0.5 - (uv.1 - 0.5) * across).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The launcher half a metre before the eyes, its face turned away from them by `degrees`.
    fn turned(degrees: f64) -> Mat4 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut pose = math::IDENTITY;
        math::set_axis(&mut pose, 0, [cos, 0.0, -sin]);
        math::set_axis(&mut pose, 2, [sin, 0.0, cos]);
        math::set_axis(&mut pose, 3, [0.0, 0.0, -0.5]);
        pose
    }

    fn run(sight: &mut LauncherSight, from: f64, to: f64, launcher: Option<Mat4>, pointed: bool) {
        let mut now = from;
        while now < to {
            now += 0.02;
            sight.update(now, launcher.as_ref(), Some(&math::IDENTITY), pointed);
        }
    }

    #[test]
    fn the_launcher_shows_while_looked_at_and_takes_a_press_a_moment_later() {
        let mut sight = LauncherSight::default();
        run(&mut sight, 0.0, 1.0, Some(turned(50.0)), false);
        assert!(!sight.shown && sight.alpha == 0.0, "turned too far");
        run(&mut sight, 1.0, 1.18, Some(turned(40.0)), false);
        assert!(sight.shown && sight.alpha == 1.0 && !sight.interactive);
        run(&mut sight, 1.18, 1.5, Some(turned(40.0)), false);
        assert!(sight.interactive);
        // It stays up to the wider angle, and goes past it after the wait.
        run(&mut sight, 1.5, 2.5, Some(turned(52.0)), false);
        assert!(sight.shown);
        run(&mut sight, 2.5, 2.7, Some(turned(60.0)), false);
        assert!(sight.shown, "it waits before it goes");
        run(&mut sight, 2.7, 3.2, Some(turned(60.0)), false);
        assert!(!sight.shown && sight.alpha == 0.0 && !sight.interactive);
    }

    #[test]
    fn the_launcher_stays_while_pointed_at_and_goes_with_its_controller() {
        let mut sight = LauncherSight::default();
        run(&mut sight, 0.0, 1.0, Some(turned(0.0)), false);
        run(&mut sight, 1.0, 3.0, Some(turned(80.0)), true);
        assert!(sight.interactive, "the laser on it keeps it");
        run(&mut sight, 3.0, 4.0, None, true);
        assert!(!sight.shown && sight.alpha == 0.0, "a controller that is off has no wrist to look at");
    }

    #[test]
    fn the_launcher_fades_evenly_and_asks_for_quick_ticks_only_meanwhile() {
        let mut sight = LauncherSight::default();
        run(&mut sight, 0.0, 1.0, Some(turned(80.0)), false);
        assert!(!sight.fading(), "away and at rest");
        let mut now = 1.0;
        let mut tick = |sight: &mut LauncherSight| {
            now += 0.02;
            sight.update(now, Some(&turned(0.0)), Some(&math::IDENTITY), false);
        };
        tick(&mut sight);
        assert!(sight.fading() && !sight.shown, "about to come");
        while !sight.shown {
            tick(&mut sight);
        }
        let first = sight.alpha;
        assert!(first > 0.0 && first < 1.0 && sight.fading());
        tick(&mut sight);
        assert!((sight.alpha - first - 0.02 / FADE_SEC).abs() < 1e-6, "{first} {}", sight.alpha);
        for _ in 0..20 {
            tick(&mut sight);
        }
        assert!(sight.shown && !sight.fading(), "there and at rest");
    }

    #[test]
    fn a_place_is_a_share_of_the_page_whatever_its_shape() {
        // The middle, and the edges of a page twice as wide as high.
        assert_eq!(place_on((0.5, 0.5), 200, 100), (0.5, 0.5));
        assert_eq!(place_on((0.0, 0.75), 200, 100), (0.0, 0.0));
        assert_eq!(place_on((1.0, 0.25), 200, 100), (1.0, 1.0));
        assert_eq!(place_on((0.5, 0.625), 200, 100), (0.5, 0.25));
        // Past an edge counts as on it.
        assert_eq!(place_on((1.2, 0.9), 200, 100), (1.0, 0.0));
    }
}
