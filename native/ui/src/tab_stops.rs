//! Keeps Tab going through the controls of a scroll area.
//!
//! CPUI's Tab goes only to what is in sight: a control scrolled out of view is passed over, and
//! Tab leaves the scroll area for whatever comes after it. [`TabStops`] is the fallback on this
//! side. A screen hands it the controls of its scroll area in Tab order, every frame. When the
//! keyboard reaches one of them, the next one is scrolled into view (the one before it on the
//! way back), so the Tab that follows finds it. The settings' menu has done the same for its own
//! rows; this is that rule for any list of controls.
//!
//! It only scrolls: it never moves the focus. It scrolls when the keyboard arrives at a control
//! and when another control takes the place after it, not every frame, so the pointer can still
//! scroll the area while the keyboard rests.

use cpui::{Id, Response, Ui};

/// The controls of one scroll area, and where the keyboard last was among them.
#[derive(Debug, Default)]
pub struct TabStops {
    stops: Vec<Response>,
    /// The stop that had the keyboard in the last frame: its place, itself, the way the
    /// keyboard came to it, and the neighbour that was brought into view for it.
    last: Option<Last>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Last {
    at: usize,
    stop: Id,
    back: bool,
    neighbour: Option<Id>,
}

impl TabStops {
    pub fn new() -> Self {
        Self::default()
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

    /// Ends the frame, after the last stop was added: brings the neighbour of the stop the
    /// keyboard just reached into view. Returns whether one of the stops has the keyboard.
    pub fn end(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(at) = self.stops.iter().position(Response::focused) else {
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
        let neighbour = neighbour(at, back, self.stops.len());
        let neighbour_id = neighbour.map(|index| self.stops[index].id());
        // Brought into view when the keyboard arrives, and again when another control took the
        // neighbour's place (a button that appeared under the control). Not every frame: the
        // pointer may scroll the area while the keyboard rests.
        let arrived = self.last.is_none_or(|last| last.stop != stop);
        let replaced = self.last.is_some_and(|last| last.neighbour != neighbour_id);
        if let Some(index) = neighbour.filter(|_| arrived || replaced) {
            ui.scroll_into_view(&self.stops[index]);
        }
        self.last = Some(Last { at, stop, back, neighbour: neighbour_id });
        true
    }
}

/// The stop to keep in view for the keyboard at `at` among `count` stops: the one after it,
/// or the one before it when the keyboard came `back` from further on. None at the end it
/// moved towards.
fn neighbour(at: usize, back: bool, count: usize) -> Option<usize> {
    if back { at.checked_sub(1) } else { Some(at + 1).filter(|next| *next < count) }
}

#[cfg(test)]
mod tests {
    use super::neighbour;

    #[test]
    fn the_next_stop_is_kept_in_view_on_the_way_forward_and_the_one_before_on_the_way_back() {
        assert_eq!(neighbour(0, false, 4), Some(1));
        assert_eq!(neighbour(1, false, 4), Some(2));
        assert_eq!(neighbour(3, false, 4), None, "nothing after the last stop");
        assert_eq!(neighbour(2, true, 4), Some(1));
        assert_eq!(neighbour(0, true, 4), None, "nothing before the first stop");
    }
}