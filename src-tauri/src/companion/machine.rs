//! Where the tray companion's hexagram is, changed in one place and numbered (#1352).
//!
//! The hexagram goes through four states: off (no window), starting (its window is being made),
//! in (hidden at its edge) and out (half over the edge, its window shown). Every change takes the
//! next generation. A window call is asked for at the generation of the change that needs it and
//! is carried out on the main thread only while that generation is still the latest: a show asked
//! for before the hexagram went in again, or before it was turned off, does nothing. Before
//! #1352, on Linux, the show of a hexagram coming out went to the main thread in two hops and
//! could come after the hide of it going in, which left the hexagram on the screen.
//!
//! [`Watch`] decides from the pointer when the hexagram comes out and when it goes in; it holds
//! only the times the pointer has stayed near the edge or away from the hexagram.

use super::{depth, held_near, inside, near_edge, Edge, Out, Rect, HIDE_AFTER, STAY_MARGIN, STAY_STILL};
use std::time::Instant;

/// A change of the hexagram, by its number.
pub(super) type Generation = u64;

/// Where the hexagram is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Hexagram {
    /// Its switch is off: it has no window.
    #[default]
    Off,
    /// Its window is being made.
    Starting,
    /// On, hidden at its edge.
    In,
    /// On, half over its edge.
    Out(Out),
}

#[derive(Debug, Default)]
pub(super) struct Machine {
    generation: Generation,
    hexagram: Hexagram,
}

impl Machine {
    pub(super) fn hexagram(&self) -> Hexagram {
        self.hexagram
    }

    /// On: its window is made, and it is in or out.
    pub(super) fn is_on(&self) -> bool {
        matches!(self.hexagram, Hexagram::In | Hexagram::Out(_))
    }

    pub(super) fn out(&self) -> Option<Out> {
        match self.hexagram {
            Hexagram::Out(out) => Some(out),
            _ => None,
        }
    }

    /// Whether a window call asked for at `generation` may still be carried out.
    pub(super) fn is_current(&self, generation: Generation) -> bool {
        self.generation == generation
    }

    fn change(&mut self, hexagram: Hexagram) -> Generation {
        self.generation += 1;
        self.hexagram = hexagram;
        self.generation
    }

    /// Turning it on: it starts, at the generation answered. `None` when it is not off.
    pub(super) fn begin_start(&mut self) -> Option<Generation> {
        (self.hexagram == Hexagram::Off).then(|| self.change(Hexagram::Starting))
    }

    /// The window of the start at `generation` was made (`made`) or not. Answers whether it is
    /// on now: hidden at its edge. A start that failed leaves it off.
    pub(super) fn started(&mut self, generation: Generation, made: bool) -> bool {
        if !(self.is_current(generation) && self.hexagram == Hexagram::Starting) {
            return false;
        }
        self.change(if made { Hexagram::In } else { Hexagram::Off });
        made
    }

    /// Turning it off, at the generation answered. `None` when it is off already.
    pub(super) fn stop(&mut self) -> Option<Generation> {
        (self.hexagram != Hexagram::Off).then(|| self.change(Hexagram::Off))
    }

    /// It comes out as `out`: its window is shown, at the generation answered. Only from in.
    pub(super) fn come_out(&mut self, out: Out) -> Option<Generation> {
        (self.hexagram == Hexagram::In).then(|| self.change(Hexagram::Out(out)))
    }

    /// It goes in: its window is hidden, at the generation answered. Only from out.
    pub(super) fn go_in(&mut self) -> Option<Generation> {
        matches!(self.hexagram, Hexagram::Out(_)).then(|| self.change(Hexagram::In))
    }
}

/// What the pointer asks of the hexagram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Move {
    Stay,
    ComeOut,
    GoIn,
}

/// The pointer's watch: how long it has stayed near the hidden hexagram's edge, or away from the
/// hexagram that is out.
#[derive(Debug, Default)]
pub(super) struct Watch {
    near_since: Option<(Instant, f64)>,
    away_since: Option<Instant>,
}

impl Watch {
    /// What the pointer at `cursor` asks, now, of the hexagram at `hexagram`, which hides at `edge`
    /// of the work area `work` at `scale`. Near the edge for a moment it comes out; away from it
    /// for a moment it goes in, and it goes in at once when its edge or its monitor changed.
    pub(super) fn decide(&mut self, hexagram: Hexagram, edge: Edge, work: Rect, scale: f64, cursor: (f64, f64), now: Instant) -> Move {
        match hexagram {
            Hexagram::In => {
                self.away_since = None;
                let near = near_edge(edge, work, scale, cursor).then(|| depth(edge, work, cursor));
                if held_near(near, &mut self.near_since, now, STAY_STILL * scale) {
                    self.near_since = None;
                    Move::ComeOut
                } else {
                    Move::Stay
                }
            }
            Hexagram::Out(out) => {
                self.near_since = None;
                if out.edge != edge || out.work != work {
                    self.away_since = None;
                    return Move::GoIn;
                }
                if inside(out.rect, cursor, STAY_MARGIN * scale) {
                    self.away_since = None;
                    return Move::Stay;
                }
                match self.away_since {
                    Some(since) if now.duration_since(since) >= HIDE_AFTER => {
                        self.away_since = None;
                        Move::GoIn
                    }
                    Some(_) => Move::Stay,
                    None => {
                        self.away_since = Some(now);
                        Move::Stay
                    }
                }
            }
            Hexagram::Off | Hexagram::Starting => {
                *self = Self::default();
                Move::Stay
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{out_rect, COME_OUT_AFTER, WATCH_EVERY};
    use super::*;

    const WORK: Rect = (0, 0, 1920, 1032);

    fn out_at(edge: Edge, work: Rect) -> Out {
        let ((x, y, width, height), (cx, cy)) = out_rect(edge, work, 1.0);
        Out { edge, work, rect: (x, y, width, height), centre: (x + cx, y + cy), local: (f64::from(cx), f64::from(cy)) }
    }

    #[test]
    fn a_show_asked_for_before_the_hexagram_went_in_again_does_nothing() {
        // #1352: the pointer touched the edge and left it at once. The show of the hexagram coming
        // out reached the main thread after the hide of it going in; it must not show it again.
        let mut machine = Machine::default();
        let start = machine.begin_start().unwrap();
        assert!(machine.started(start, true));
        let shown = machine.come_out(out_at(Edge::Right, WORK)).unwrap();
        let hidden = machine.go_in().unwrap();
        assert!(!machine.is_current(shown), "the late show is stale");
        assert!(machine.is_current(hidden), "the hide is carried out");
        assert_eq!(machine.hexagram(), Hexagram::In);
    }

    #[test]
    fn turning_it_off_makes_every_call_asked_for_before_stale() {
        let mut machine = Machine::default();
        let start = machine.begin_start().unwrap();
        machine.started(start, true);
        let shown = machine.come_out(out_at(Edge::Left, WORK)).unwrap();
        machine.stop().unwrap();
        assert!(!machine.is_current(shown));
        assert!(!machine.is_on());
        assert_eq!(machine.out(), None);
        // Off already: nothing to stop, nothing to bring out or in.
        assert_eq!(machine.stop(), None);
        assert_eq!(machine.come_out(out_at(Edge::Left, WORK)), None);
        assert_eq!(machine.go_in(), None);
    }

    #[test]
    fn it_is_on_only_once_its_window_is_made_and_a_failed_start_leaves_it_off() {
        let mut machine = Machine::default();
        let start = machine.begin_start().unwrap();
        assert_eq!(machine.hexagram(), Hexagram::Starting);
        assert!(!machine.is_on(), "the hexagram's commands wait for its window");
        assert_eq!(machine.begin_start(), None, "one start at a time");
        assert!(!machine.started(start, false));
        assert_eq!(machine.hexagram(), Hexagram::Off);
        // Turned off while its window was being made: the window made for it is not taken.
        let again = machine.begin_start().unwrap();
        machine.stop();
        assert!(!machine.started(again, true));
        assert_eq!(machine.hexagram(), Hexagram::Off);
    }

    #[test]
    fn it_comes_out_only_from_in_and_goes_in_only_from_out() {
        let mut machine = Machine::default();
        assert_eq!(machine.come_out(out_at(Edge::Top, WORK)), None, "off");
        let start = machine.begin_start().unwrap();
        assert_eq!(machine.come_out(out_at(Edge::Top, WORK)), None, "starting");
        machine.started(start, true);
        assert_eq!(machine.go_in(), None, "in already");
        let out = out_at(Edge::Top, WORK);
        machine.come_out(out).unwrap();
        assert_eq!(machine.come_out(out), None, "out already");
        assert_eq!(machine.out(), Some(out));
    }

    #[test]
    fn the_pointer_resting_at_the_edge_brings_it_out_and_leaving_it_puts_it_back() {
        let mut watch = Watch::default();
        let start = Instant::now();
        let edge = (1919.0, 516.0);
        assert_eq!(watch.decide(Hexagram::In, Edge::Right, WORK, 1.0, edge, start), Move::Stay);
        assert_eq!(watch.decide(Hexagram::In, Edge::Right, WORK, 1.0, edge, start + WATCH_EVERY), Move::Stay);
        assert_eq!(watch.decide(Hexagram::In, Edge::Right, WORK, 1.0, edge, start + COME_OUT_AFTER), Move::ComeOut);
        let out = Hexagram::Out(out_at(Edge::Right, WORK));
        let then = start + COME_OUT_AFTER;
        // On its window it stays; away for a moment it goes in.
        assert_eq!(watch.decide(out, Edge::Right, WORK, 1.0, (1800.0, 516.0), then), Move::Stay);
        assert_eq!(watch.decide(out, Edge::Right, WORK, 1.0, (900.0, 516.0), then), Move::Stay);
        assert_eq!(watch.decide(out, Edge::Right, WORK, 1.0, (900.0, 516.0), then + HIDE_AFTER / 2), Move::Stay);
        assert_eq!(watch.decide(out, Edge::Right, WORK, 1.0, (900.0, 516.0), then + HIDE_AFTER), Move::GoIn);
        // Back on its window before the moment is over: the wait starts again.
        let mut watch = Watch::default();
        assert_eq!(watch.decide(out, Edge::Right, WORK, 1.0, (900.0, 516.0), then), Move::Stay);
        assert_eq!(watch.decide(out, Edge::Right, WORK, 1.0, (1800.0, 516.0), then + HIDE_AFTER / 2), Move::Stay);
        assert_eq!(watch.decide(out, Edge::Right, WORK, 1.0, (900.0, 516.0), then + HIDE_AFTER), Move::Stay);
    }

    #[test]
    fn a_changed_edge_or_monitor_puts_it_back_at_once() {
        let mut watch = Watch::default();
        let now = Instant::now();
        let out = Hexagram::Out(out_at(Edge::Right, WORK));
        assert_eq!(watch.decide(out, Edge::Left, WORK, 1.0, (1800.0, 516.0), now), Move::GoIn);
        assert_eq!(watch.decide(out, Edge::Right, (1920, 0, 1280, 760), 1.0, (1800.0, 516.0), now), Move::GoIn);
    }

    #[test]
    fn off_or_starting_the_pointer_asks_nothing() {
        let mut watch = Watch::default();
        let now = Instant::now();
        for hexagram in [Hexagram::Off, Hexagram::Starting] {
            assert_eq!(watch.decide(hexagram, Edge::Right, WORK, 1.0, (1919.0, 516.0), now + COME_OUT_AFTER), Move::Stay);
        }
    }
}
