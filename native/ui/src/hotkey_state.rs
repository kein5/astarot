//! What a hotkey press means when presses come faster than the app can show their result.
//!
//! A hotkey toggles: the window's visibility, translation, reading aloud. A toggle reads a state
//! and asks for its opposite, but the state only changes later (the window is minimized by the
//! next frame, a switch flips when the core answers). Two presses in between must still cancel
//! out. These two small types keep what was asked for, so that the next press starts from it.

use std::time::{Duration, Instant};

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
///
/// Whether the window is minimized is what CPUI tells (`AppControl::is_window_minimized`), so
/// no timing is guessed from its frames. Where the system does not tell, as on Wayland, CPUI
/// says it is not minimized; global hotkeys are not bound there yet.
#[derive(Debug, Default)]
pub struct VisibilityToggle {
    /// A minimize asked for and not carried out yet: the window's next frame minimizes it.
    requested: bool,
    /// The window is minimized by this key: the next press brings it back.
    minimized_by_key: bool,
    /// The window this key minimized has been seen minimized since.
    seen_minimized: bool,
}

impl VisibilityToggle {
    /// A press of the hotkey, while the window is `minimized` or not.
    pub fn press(&mut self, minimized: bool) -> VisibilityPress {
        if minimized {
            // Nothing to minimize, and a request kept for the next frame would minimize the
            // window when the user brings it back.
            self.requested = false;
            self.seen_minimized = false;
            return match std::mem::take(&mut self.minimized_by_key) {
                true => VisibilityPress::Restore,
                // Minimized by hand: the key leaves it to the user.
                false => VisibilityPress::Cancel,
            };
        }
        // Shown: one this key minimized was brought back by the user.
        (self.minimized_by_key, self.seen_minimized) = (false, false);
        if std::mem::take(&mut self.requested) {
            // The second press before the frame: back to where the first one started.
            return VisibilityPress::Cancel;
        }
        self.requested = true;
        VisibilityPress::Minimize
    }

    /// The window was shown by something else (the tray, a second launch): nothing waits to
    /// minimize it, and it is no longer the window this key minimized.
    pub fn shown(&mut self) {
        *self = Self::default();
    }

    /// One frame of the window. Answers whether this frame minimizes the window.
    pub fn frame(&mut self) -> bool {
        let minimizes = std::mem::take(&mut self.requested);
        if minimizes {
            (self.minimized_by_key, self.seen_minimized) = (true, false);
        }
        minimizes
    }

    /// Whether the window is minimized, as CPUI tells at each turn of the app. A window this key
    /// minimized that is seen shown after it was seen minimized was brought back by the user,
    /// and is no longer this key's to bring back: minimized by hand later, the key leaves it.
    pub fn observe(&mut self, minimized: bool) {
        if minimized {
            // Minimized before the frame that was to do it: by hand, and nothing is left to do.
            // The window brought back later must not be minimized by that frame.
            self.requested = false;
            self.seen_minimized |= self.minimized_by_key;
        } else if std::mem::take(&mut self.seen_minimized) {
            self.minimized_by_key = false;
        }
    }

    /// Whether a minimize waits for its frame.
    pub fn pending(&self) -> bool {
        self.requested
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

    /// A press at `now` when the caller tracks in-flight requests by request ID (`pending` is
    /// the target of the latest unanswered request, or `Some(true)` while the core reports a
    /// start under way). A start longer than [`SWITCH_WAITS`] stays cancellable and earlier
    /// responses cannot clear a newer request (#1955).
    pub fn press_tracked(&mut self, actual: bool, pending: Option<bool>, now: Instant) -> bool {
        let from = pending.unwrap_or(actual);
        let next = !from;
        self.asked = Some((next, now));
        self.seen_other = actual == from;
        next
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
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
        assert!(toggle.pending());
        assert!(toggle.frame(), "the frame minimizes");
        assert!(!toggle.pending());
        // The same frame laid out again changes nothing.
        assert!(!toggle.frame());
        assert_eq!(toggle.press(true), VisibilityPress::Restore);
        // Restored: the next press minimizes again.
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
    }

    #[test]
    fn two_presses_before_a_frame_leave_the_window_as_it_was() {
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
        assert_eq!(toggle.press(false), VisibilityPress::Cancel);
        assert!(!toggle.frame(), "nothing is minimized");
        assert_eq!(toggle.press(false), VisibilityPress::Minimize, "and the key still works");
    }

    #[test]
    fn a_window_the_user_brought_back_is_minimized_again_not_restored() {
        let mut toggle = VisibilityToggle::default();
        toggle.press(false);
        assert!(toggle.frame());
        // The user restores it from the taskbar, and presses before any frame of it.
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
        assert!(toggle.frame(), "and the frame minimizes it");
        assert_eq!(toggle.press(true), VisibilityPress::Restore);
    }

    #[test]
    fn a_window_brought_back_and_minimized_again_by_hand_is_left_to_the_user() {
        let mut toggle = VisibilityToggle::default();
        toggle.press(false);
        assert!(toggle.frame());
        // Shown again on the frame that asked for the minimize: still this key's.
        toggle.observe(false);
        toggle.observe(true);
        // The user restores it from the taskbar and minimizes it again, pressing nothing.
        toggle.observe(false);
        toggle.observe(true);
        assert_eq!(toggle.press(true), VisibilityPress::Cancel, "not brought back by the key");

        // Minimized by the key and not touched since: the key brings it back.
        toggle.press(false);
        assert!(toggle.frame());
        toggle.observe(true);
        assert_eq!(toggle.press(true), VisibilityPress::Restore);
    }

    #[test]
    fn a_window_minimized_by_hand_before_the_frame_is_not_minimized_when_brought_back() {
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
        // Minimized by hand before the frame came: no frame was drawn meanwhile.
        toggle.observe(true);
        assert!(!toggle.pending());
        // Brought back by hand: its first frame minimizes nothing.
        toggle.observe(false);
        assert!(!toggle.frame());
        // Two presses before the frame still take each other back on a shown window.
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
        toggle.observe(false);
        assert_eq!(toggle.press(false), VisibilityPress::Cancel);
        assert!(!toggle.frame());
    }

    #[test]
    fn a_press_on_a_window_minimized_by_hand_asks_for_nothing() {
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(true), VisibilityPress::Cancel);
        assert!(!toggle.pending());
        // The user brings it back: the frame does not minimize it.
        assert!(!toggle.frame());
        // Shown, the key minimizes it as ever.
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
    }

    #[test]
    fn a_press_while_minimized_drops_a_minimize_that_waits() {
        let mut toggle = VisibilityToggle::default();
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
        // Minimized by hand before the frame came: nothing is restored, and no frame of the
        // window brought back later minimizes it.
        assert_eq!(toggle.press(true), VisibilityPress::Cancel);
        assert!(!toggle.frame());
    }

    #[test]
    fn showing_the_window_by_other_means_takes_a_waiting_minimize_back() {
        let mut toggle = VisibilityToggle::default();
        toggle.press(false);
        toggle.shown();
        assert!(!toggle.frame(), "the tray's Open is not followed by a minimize");

        // And a window the key minimized, shown by the tray, is minimized by the next press.
        toggle.press(false);
        assert!(toggle.frame());
        toggle.shown();
        assert_eq!(toggle.press(false), VisibilityPress::Minimize);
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

    #[test]
    fn tracked_press_cancels_a_slow_start_past_three_seconds_and_retries_after_failure() {
        let start = Instant::now();
        let mut switch = PendingSwitch::default();
        // Press 1: off, nothing pending -> asks for on.
        assert!(switch.press_tracked(false, None, start));
        // 5 seconds later (past SWITCH_WAITS), the start is still pending -> second press cancels it.
        assert!(!switch.press_tracked(false, Some(true), start + Duration::from_secs(5)));
        // Once the core settles with a failure (pending is None, actual is still false), a press retries on.
        assert!(switch.press_tracked(false, None, start + Duration::from_secs(6)));
    }
}
