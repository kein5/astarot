//! Keeps Tab going through the controls of a scroll area.
//!
//! CPUI's Tab goes only to what is in sight: a control scrolled out of view is passed over, and
//! Tab leaves the scroll area for whatever comes after it. [`TabStops`] is the fallback on this
//! side. A screen hands it the controls of its scroll area in Tab order, every frame. When the
//! keyboard reaches one of them, the next one is scrolled into view (the one before it on the
//! way back), so the Tab that follows finds it. The settings' menu has done the same for its own
//! rows; this is that rule for any list of controls.
//!
//! It only scrolls: it never moves the focus, and a pointer that scrolls the area is not
//! followed.

use cpui::{Response, Ui};

/// The controls of one scroll area, and where the keyboard last was among them.
#[derive(Debug, Default)]
pub struct TabStops {
    stops: Vec<Response>,
    /// The stop that had the keyboard in the last frame.
    last: Option<usize>,
}

impl TabStops {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a frame: the stops are declared again, in Tab order.
    pub fn begin(&mut self) {
        self.stops.clear();
    }

    /// Adds the next control in Tab order.
    pub fn add(&mut self, control: &Response) {
        self.stops.push(control.clone());
    }

    /// Ends the frame, after the last stop was added: brings the neighbour of the stop the
    /// keyboard just reached into view. Returns whether one of the stops has the keyboard.
    pub fn end(&mut self, ui: &mut Ui<'_>) -> bool {
        let at = self.stops.iter().position(Response::focused);
        if let Some(neighbour) = neighbour(self.last, at, self.stops.len()) {
            ui.scroll_into_view(&self.stops[neighbour]);
        }
        self.last = at;
        at.is_some()
    }
}

/// The stop to bring into view when the keyboard moved from `before` to `at` among `count`
/// stops: the one after `at`, or the one before it when the keyboard came back from further on.
/// None while the keyboard stays where it was, is elsewhere, or is at the end it moved towards.
fn neighbour(before: Option<usize>, at: Option<usize>, count: usize) -> Option<usize> {
    let at = at.filter(|at| before != Some(*at))?;
    if before.is_some_and(|before| before > at) { at.checked_sub(1) } else { Some(at + 1).filter(|next| *next < count) }
}

#[cfg(test)]
mod tests {
    use super::neighbour;

    #[test]
    fn the_next_stop_comes_into_view_on_the_way_forward_and_the_one_before_on_the_way_back() {
        assert_eq!(neighbour(None, Some(0), 4), Some(1), "arriving from outside goes on forward");
        assert_eq!(neighbour(Some(0), Some(1), 4), Some(2));
        assert_eq!(neighbour(Some(2), Some(3), 4), None, "nothing after the last stop");
        assert_eq!(neighbour(Some(3), Some(2), 4), Some(1));
        assert_eq!(neighbour(Some(1), Some(0), 4), None, "nothing before the first stop");
    }

    #[test]
    fn nothing_scrolls_while_the_keyboard_stays_or_is_elsewhere() {
        assert_eq!(neighbour(Some(2), Some(2), 4), None);
        assert_eq!(neighbour(Some(2), None, 4), None);
        assert_eq!(neighbour(None, None, 4), None);
    }
}
