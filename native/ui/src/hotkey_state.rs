//! What a hotkey press means when presses come faster than the app can show their result.
//!
//! A hotkey toggles: the window's visibility, translation, reading aloud. A toggle reads a state
//! and asks for its opposite, but the state only changes later (the window is minimized by the
//! next frame, a switch flips when the core answers). Two presses in between must still cancel
//! out. These two small types keep what was asked for, so that the next press starts from it.

use std::time::{Duration, Instant};

/// How long a request to minimize waits for its frame. A window minimized by hand draws no
/// frame: a press made then must not minimize the window when the user brings it back later.
const MINIMIZE_WAITS: Duration = Duration::from_secs(2);
/// The longest pause between two layouts of one frame. CPUI lays a frame out several times, and
/// the OS minimizes the window after them: a layout that follows the one before it sooner than
/// this can still be the frame that minimized the window. A minimized window draws no frame, so
/// a frame with the keyboard after a longer pause is the window the user brought back.
const MINIMIZE_SETTLES: Duration = Duration::from_millis(500);
/// How long a switch asked for is taken as on its way. Past this, the state the core reports is
/// the truth again: the request failed or was lost.
const SWITCH_WAITS: Duration = Duration::from_secs(3);

/// What a press of the visibility hotkey asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibilityPress {
    /// The window is minimized by the next frame.
    Minimize,
    /// A minimize that had not happened yet is taken back: the window stays as it is.
    Cancel,
    /// The window this key minimized comes back.
    Restore,
}

/// The visibility hotkey: minimizes the window, and brings back the window it minimized.
#[derive(Debug, Default)]
pub struct VisibilityToggle {
    /// A minimize asked for and not carried out yet, and when it was asked.
    requested_at: Option<Instant>,
    /// While this key's next press restores the window it minimized: when it minimized it, and
    /// when the window was last laid out since.
    minimized_at: Option<(Instant, Instant)>,
    /// Whether the window has been seen without the keyboard since this key minimized it. A
    /// frame can still report the keyboard right after the minimize was asked for.
    seen_unfocused: bool,
}

impl VisibilityToggle {
    /// A press of the hotkey at `now`. `minimized` says whether the window is minimized now,
    /// where the OS tells (`None` where it does not).
    pub fn press(&mut self, now: Instant, minimized: Option<bool>) -> VisibilityPress {
        if self.minimized_at.is_some() {
            *self = Self::default();
            if minimized != Some(false) {
                return VisibilityPress::Restore;
            }
            // The OS says the window is shown: the user brought it back, and no frame has
            // told so yet. This press minimizes it, as on any shown window.
        }
        if minimized == Some(true) {
            // Minimized by hand: there is nothing to minimize, and a request kept for the next
            // frame would minimize the window when the user brings it back.
            self.requested_at = None;
            return VisibilityPress::Cancel;
        }
        let waiting = self.requested_at.take().is_some_and(|at| now.saturating_duration_since(at) < MINIMIZE_WAITS);
        if waiting {
            // The second press before the frame: back to where the first one started.
            return VisibilityPress::Cancel;
        }
        self.requested_at = Some(now);
        VisibilityPress::Minimize
    }

    /// The window was shown by something else (the tray, a second launch): nothing waits to
    /// minimize it, and it is no longer the window this key minimized.
    pub fn shown(&mut self) {
        *self = Self::default();
    }

    /// One frame of the window, which has the keyboard or not. Answers whether this frame
    /// minimizes the window.
    pub fn frame(&mut self, focused: bool, now: Instant) -> bool {
        if let Some(at) = self.requested_at.take() {
            if now.saturating_duration_since(at) < MINIMIZE_WAITS {
                self.minimized_at = Some((now, now));
                self.seen_unfocused = false;
                return true;
            }
            // Asked while no frame was drawn, long ago: dropped.
            return false;
        }
        if let Some((at, last)) = self.minimized_at {
            // A window that draws again after a pause, or still draws this long after it was
            // minimized, is not minimized. The layouts of the frame that minimized it follow
            // one another without a pause, however long they take together.
            let draws_again = now.saturating_duration_since(last) >= MINIMIZE_SETTLES
                || now.saturating_duration_since(at) >= MINIMIZE_WAITS;
            if !focused {
                self.seen_unfocused = true;
                self.minimized_at = Some((at, now));
            } else if self.seen_unfocused || draws_again {
                // The user brought the window back themselves.
                self.minimized_at = None;
                self.seen_unfocused = false;
            } else {
                self.minimized_at = Some((at, now));
            }
        }
        false
    }

    /// Whether a minimize waits for its frame.
    pub fn pending(&self) -> bool {
        self.requested_at.is_some()
    }
}

/// A switch a hotkey flips, whose new state arrives later.
#[derive(Debug, Default)]
pub struct PendingSwitch {
    /// What was last asked for, and when.
    asked: Option<(bool, Instant)>,
    /// Whether the core has reported the other state since that was asked for. Only then does
    /// a report of the state asked for mean the request arrived: before, it is the old state.
    seen_other: bool,
}

impl PendingSwitch {
    /// A press at `now`, while the core reports the switch as `actual`. Answers what to ask
    /// for: the opposite of what the last press asked for while that is still on its way, and
    /// the opposite of `actual` otherwise.
    pub fn press(&mut self, actual: bool, now: Instant) -> bool {
        let from = match self.asked {
            Some((target, at)) if target != actual && now.saturating_duration_since(at) < SWITCH_WAITS => target,
            _ => actual,
        };
        self.asked = Some((!from, now));
        self.seen_other = actual == from;
        !from
    }

    /// The control on the screen asked for `target` at `now`: a press that comes before the
    /// core answers starts from it, as it does after a press.
    pub fn ask(&mut self, target: bool, now: Instant) {
        self.asked = Some((target, now));
        // The control showed the other state when it was changed.
        self.seen_other = true;
    }

    /// The core reports the switch as `actual`. What was asked for has arrived once the core
    /// reports it after it reported the other state: a change made after that is a new state,
    /// not a request still on its way. The state asked for, reported with no other state seen
    /// since, may be the old one (off, pressed twice: the core still reports off).
    pub fn reported(&mut self, actual: bool) {
        let Some((target, _)) = self.asked else { return };
        if target != actual {
            self.seen_other = true;
        } else if self.seen_other {
            self.asked = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_press_minimizes_in_the_next_frame_and_the_next_press_restores() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(start, None), VisibilityPress::Minimize);
        assert!(toggle.pending());
        assert!(toggle.frame(true, start), "the frame minimizes");
        assert!(!toggle.pending());
        // The same frame laid out again, still with the keyboard, changes nothing.
        assert!(!toggle.frame(true, start));
        assert_eq!(toggle.press(start + Duration::from_secs(5), None), VisibilityPress::Restore);
        // Restored: the next press minimizes again.
        assert_eq!(toggle.press(start + Duration::from_secs(6), None), VisibilityPress::Minimize);
    }

    #[test]
    fn two_presses_before_a_frame_leave_the_window_as_it_was() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(start, None), VisibilityPress::Minimize);
        assert_eq!(toggle.press(start, None), VisibilityPress::Cancel);
        assert!(!toggle.frame(true, start), "nothing is minimized");
        assert_eq!(toggle.press(start, None), VisibilityPress::Minimize, "and the key still works");
    }

    #[test]
    fn a_window_the_user_brought_back_is_minimized_again_not_restored() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        toggle.press(start, None);
        assert!(toggle.frame(true, start));
        // Minimized: no keyboard. Then the user restores it from the taskbar.
        assert!(!toggle.frame(false, start));
        assert!(!toggle.frame(true, start));
        assert_eq!(toggle.press(start, None), VisibilityPress::Minimize);
    }

    #[test]
    fn a_window_brought_back_with_no_frame_in_between_is_minimized_by_the_next_press() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        toggle.press(start, None);
        assert!(toggle.frame(true, start));
        // The frame is laid out again before the OS minimizes the window, slowly but without
        // a long pause between two layouts: still this key's.
        for step in 1..=3 {
            assert!(!toggle.frame(true, start + Duration::from_millis(300 * step)));
        }
        assert_eq!(toggle.press(start + Duration::from_secs(1), None), VisibilityPress::Restore);
        assert_eq!(toggle.press(start + Duration::from_secs(1), None), VisibilityPress::Minimize);
        assert!(toggle.frame(true, start + Duration::from_secs(1)));
        // Minimized: no frame at all. The user restores it from the taskbar, and the first
        // frame already has the keyboard.
        assert!(!toggle.frame(true, start + Duration::from_secs(5)));
        assert_eq!(toggle.press(start + Duration::from_secs(6), None), VisibilityPress::Minimize);
    }

    #[test]
    fn a_press_on_a_window_minimized_by_hand_asks_for_nothing() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(start, Some(true)), VisibilityPress::Cancel);
        assert!(!toggle.pending());
        // The user brings it back a second later: the frame does not minimize it.
        assert!(!toggle.frame(true, start + Duration::from_secs(1)));
        // Shown, the key minimizes it as ever; and it restores the window it minimized even
        // though that window is minimized.
        assert_eq!(toggle.press(start + Duration::from_secs(2), Some(false)), VisibilityPress::Minimize);
        assert!(toggle.frame(true, start + Duration::from_secs(2)));
        assert_eq!(toggle.press(start + Duration::from_secs(3), Some(true)), VisibilityPress::Restore);
    }

    #[test]
    fn a_press_on_a_window_the_os_says_is_shown_again_minimizes_it() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        toggle.press(start, Some(false));
        assert!(toggle.frame(true, start));
        // Brought back by hand, pressed before any frame of the window that is back.
        assert_eq!(toggle.press(start + Duration::from_secs(1), Some(false)), VisibilityPress::Minimize);
        assert!(toggle.frame(true, start + Duration::from_secs(1)), "and the frame minimizes it");
    }

    #[test]
    fn a_press_made_while_no_frame_is_drawn_does_not_minimize_the_window_later() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        // The window was minimized by hand: no frame comes.
        assert_eq!(toggle.press(start, None), VisibilityPress::Minimize);
        // Much later the user restores it: the old request is dropped.
        assert!(!toggle.frame(true, start + Duration::from_secs(60)));
        assert!(!toggle.pending());
        // An old request does not cancel a new press either.
        toggle.press(start, None);
        assert_eq!(toggle.press(start + Duration::from_secs(60), None), VisibilityPress::Minimize);
    }

    #[test]
    fn showing_the_window_by_other_means_takes_a_waiting_minimize_back() {
        let start = Instant::now();
        let mut toggle = VisibilityToggle::default();
        toggle.press(start, None);
        toggle.shown();
        assert!(!toggle.frame(true, start), "the tray's Open is not followed by a minimize");

        // And a window the key minimized, shown by the tray, is minimized by the next press.
        toggle.press(start, None);
        assert!(toggle.frame(true, start));
        toggle.shown();
        assert_eq!(toggle.press(start, None), VisibilityPress::Minimize);
    }

    #[test]
    fn two_presses_before_the_core_answers_flip_the_switch_twice() {
        let start = Instant::now();
        let mut switch = PendingSwitch::default();
        // Off, and still reported off after the first press.
        assert!(switch.press(false, start), "the first press asks for on");
        assert!(!switch.press(false, start), "the second asks for off again");
        assert!(switch.press(false, start), "the third for on");
    }

    #[test]
    fn once_the_core_reports_what_was_asked_the_next_press_starts_from_it() {
        let start = Instant::now();
        let mut switch = PendingSwitch::default();
        assert!(switch.press(false, start));
        // The core answered: on.
        assert!(!switch.press(true, start + Duration::from_millis(500)));
        // The user turned it on again on the screen meanwhile.
        assert!(!switch.press(true, start + Duration::from_secs(10)));
    }

    #[test]
    fn a_switch_changed_on_the_screen_after_the_core_answered_is_flipped_from_the_screen() {
        let start = Instant::now();
        let mut switch = PendingSwitch::default();
        assert!(switch.press(false, start));
        // The core answered: on. Then the user turns it off on the screen.
        switch.reported(true);
        switch.ask(false, start + Duration::from_secs(1));
        // Pressed before the core answers the screen (it still reports on): on again.
        assert!(switch.press(true, start + Duration::from_secs(2)));

        // And once the core has answered the screen, with the first press still recent.
        let mut switch = PendingSwitch::default();
        assert!(switch.press(false, start));
        switch.reported(true);
        switch.ask(false, start + Duration::from_secs(1));
        switch.reported(false);
        assert!(switch.press(false, start + Duration::from_secs(2)));
    }

    #[test]
    fn a_request_still_on_its_way_is_kept_when_the_core_reports_the_old_state() {
        let start = Instant::now();
        let mut switch = PendingSwitch::default();
        assert!(switch.press(false, start));
        switch.reported(false);
        assert!(!switch.press(false, start), "the second press still flips the first one back");
    }

    #[test]
    fn the_old_state_reported_between_two_presses_does_not_end_the_second_request() {
        let start = Instant::now();
        let mut switch = PendingSwitch::default();
        // Off. Two presses: on, then off again. A frame reports the old state, off.
        assert!(switch.press(false, start));
        assert!(!switch.press(false, start));
        switch.reported(false);
        // The core answers the first press: on. The third press comes before it answers the
        // second, and asks for on: three presses leave the switch on.
        switch.reported(true);
        assert!(switch.press(true, start + Duration::from_millis(200)));
    }

    #[test]
    fn a_request_that_never_took_effect_is_forgotten() {
        let start = Instant::now();
        let mut switch = PendingSwitch::default();
        assert!(switch.press(false, start));
        // Still off long after: the request failed. The press asks for on again, not for off.
        assert!(switch.press(false, start + Duration::from_secs(10)));
    }
}
