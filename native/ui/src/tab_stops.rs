//! Keeps Tab going through the controls of a scroll area.
//!
//! CPUI's Tab goes only to what is in sight: a control scrolled out of view is passed over, and
//! Tab leaves the scroll area for whatever comes after it. [`TabStops`] is the fallback on this
//! side. A screen hands it the controls of its scroll area in Tab order, every frame, and it
//! does two things:
//!
//! - When the keyboard reaches one of them, the next one is scrolled into view (the one before
//!   it on the way back), so the Tab that follows finds it. The settings' menu has done the same
//!   for its own rows; this is that rule for any list of controls.
//! - When Tab was pressed on one of them and CPUI still passed the next one over (it came after
//!   the keyboard arrived, or the pointer scrolled it away), the keyboard is put on it.
//!
//! A screen whose every control is a stop is [closed](TabStops::closed): there Tab also goes
//! round from the last stop to the first and back, and a Tab that enters the stops lands on
//! their first, or on their last on the way back, wherever the area is scrolled to.
//!
//! It scrolls when the keyboard arrives at a control and when another control takes the place
//! after it, not every frame, so the pointer can still scroll the area while the keyboard rests.

use std::time::Duration;

use cpui::{Id, Key, Response, Ui};

/// The controls of one scroll area, and where the keyboard last was among them.
#[derive(Debug, Default)]
pub struct TabStops {
    stops: Vec<Response>,
    /// The stop that had the keyboard in the last frame: its place, itself, the way the
    /// keyboard came to it, and the neighbour that was brought into view for it.
    last: Option<Last>,
    /// Where the Tab that was just pressed is to land, checked once CPUI has moved the keyboard.
    expected: Option<Expected>,
    /// The frame, by its time, whose Tab was taken: a frame is built more than once.
    tab_taken: Option<Duration>,
    /// Whether every control of the area is a stop.
    closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Last {
    at: usize,
    stop: Id,
    back: bool,
    neighbour: Option<Id>,
}

/// Where a Tab is to land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expected {
    /// On this stop: the one after, or before, the stop Tab was pressed on.
    Stop(Id),
    /// On the first stop: Tab entered the stops from outside.
    First,
    /// On the last stop: Shift+Tab entered the stops from outside.
    Last,
}

impl TabStops {
    pub fn new() -> Self {
        Self::default()
    }

    /// Says that every control of the area that takes the keyboard is a stop. Tab then goes
    /// round among the stops, and enters them at their first or their last.
    #[must_use]
    pub fn closed(mut self) -> Self {
        self.closed = true;
        self
    }

    /// Starts a frame: the stops are declared again, in Tab order.
    pub fn begin(&mut self) {
        self.stops.clear();
    }

    /// Adds the next control in Tab order. Only controls that take the keyboard are stops: a
    /// disabled one is left out by its screen, so that the stop after it is the next enabled one.
    pub fn add(&mut self, control: &Response) {
        self.stops.push(control.clone());
    }

    /// Ends the frame, after the last stop was added. Returns whether one of the stops has the
    /// keyboard.
    pub fn end(&mut self, ui: &mut Ui<'_>) -> bool {
        let count = self.stops.len();
        let mut at = self.stops.iter().position(Response::focused);

        // The Tab of an earlier pass: CPUI has moved the keyboard by now. Where it passed the
        // stop over that was to take it, the keyboard is put there.
        let fresh_tab = ui.input().keys.contains(&Key::Tab) && self.tab_taken != Some(ui.elapsed());
        if !fresh_tab && let Some(expected) = self.expected.take() {
            let target = match expected {
                Expected::Stop(id) => self.stops.iter().position(|stop| stop.id() == id),
                Expected::First => (count > 0).then_some(0),
                Expected::Last => count.checked_sub(1),
            };
            // In an area with other controls among the stops, a Tab that landed on none of the
            // stops may be on one of those, and is left there.
            let landed_elsewhere = at.is_none() && !self.closed;
            if let Some(target) = target.filter(|target| at != Some(*target) && !landed_elsewhere) {
                ui.focus(&self.stops[target]);
                ui.scroll_into_view(&self.stops[target]);
                ui.request_repaint();
                at = Some(target);
            }
        }
        if fresh_tab {
            self.tab_taken = Some(ui.elapsed());
            let back = ui.input().shift;
            self.expected = match at {
                Some(at) => step(at, back, count, self.closed).map(|next| Expected::Stop(self.stops[next].id())),
                None if self.closed && count > 0 => Some(if back { Expected::Last } else { Expected::First }),
                None => None,
            };
        }

        let Some(at) = at else {
            self.last = None;
            return false;
        };
        let stop = self.stops[at].id();
        // The way the keyboard came: kept while it stays on the same control.
        let back = match self.last {
            Some(last) if last.stop == stop => last.back,
            Some(last) => last.at > at,
            None => false,
        };
        let neighbour = step(at, back, count, false);
        let neighbour_id = neighbour.map(|index| self.stops[index].id());
        // Brought into view when the keyboard arrives, and again when another control took the
        // neighbour's place (a button that appeared under the control).
        let arrived = self.last.is_none_or(|last| last.stop != stop);
        let replaced = self.last.is_some_and(|last| last.neighbour != neighbour_id);
        if let Some(index) = neighbour.filter(|_| arrived || replaced) {
            ui.scroll_into_view(&self.stops[index]);
        }
        self.last = Some(Last { at, stop, back, neighbour: neighbour_id });
        true
    }
}

/// The stop one step from `at` among `count` stops: the one after it, or the one before it going
/// `back`. At the end it moved towards there is none, unless the stops go `round`.
fn step(at: usize, back: bool, count: usize, round: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    if back {
        at.checked_sub(1).or_else(|| round.then(|| count - 1).filter(|last| *last != at))
    } else {
        Some(at + 1).filter(|next| *next < count).or_else(|| round.then_some(0).filter(|first| *first != at))
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn the_next_stop_is_the_one_after_and_the_one_before_on_the_way_back() {
        assert_eq!(step(0, false, 4, false), Some(1));
        assert_eq!(step(1, false, 4, false), Some(2));
        assert_eq!(step(3, false, 4, false), None, "nothing after the last stop");
        assert_eq!(step(2, true, 4, false), Some(1));
        assert_eq!(step(0, true, 4, false), None, "nothing before the first stop");
    }

    #[test]
    fn stops_that_go_round_join_the_last_to_the_first() {
        assert_eq!(step(3, false, 4, true), Some(0));
        assert_eq!(step(0, true, 4, true), Some(3));
        assert_eq!(step(1, false, 4, true), Some(2), "in the middle nothing changes");
        assert_eq!(step(0, false, 1, true), None, "a single stop has no other to go to");
        assert_eq!(step(0, true, 1, true), None);
        assert_eq!(step(0, false, 0, true), None);
    }
}
