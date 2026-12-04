//! Where the tray companion's hexagram is, changed in one place and numbered (#1352).
//!
//! The hexagram goes through five states: off (no window), starting (its window is being made),
//! in (hidden at its edge), out (half over the edge, its window shown) and leaving (sliding back
//! behind its edge, its window still shown, #1500). Every change takes the next generation. A window call is asked for at the generation of the change that needs it and
//! is carried out on the main thread only while that generation is still the latest: a show asked
//! for before the hexagram went in again, or before it was turned off, does nothing. Before
//! #1352, on Linux, the show of a hexagram coming out went to the main thread in two hops and
//! could come after the hide of it going in, which left the hexagram on the screen.
//!
//! [`Watch`] decides from the pointer when the hexagram comes out and when it goes in; it holds
//! only the times the pointer has stayed near the edge or away from the hexagram, and when the
//! hexagram began to leave.
//!
//! Leaving (#1500): the pointer away from the hexagram for a moment no longer hides its window at
//! once. The hexagram's page slides it back behind the edge as it came out, then says it has gone
//! ([`Machine::gone_in`]); the window hides then, or after [`LEAVE_WITHIN`] if the page says
//! nothing. The pointer coming back onto the window while it leaves brings it out again.

use super::{depth, held_near, inside, near_edge, Out, Place, HIDE_AFTER, STAY_MARGIN, STAY_STILL};
use std::time::{Duration, Instant};

/// How long a hexagram that leaves keeps its window before it hides without its page: the page's
/// slide is 140 ms (MOTION_FAST in src-ui/views/kit/motion.ts).
pub(super) const LEAVE_WITHIN: Duration = Duration::from_millis(200);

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
    /// On, sliding back behind its edge: its window still shows until the page has drawn it gone.
    Leaving(Out),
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

    /// On: its window is made, and it is in, out or leaving.
    pub(super) fn is_on(&self) -> bool {
        matches!(self.hexagram, Hexagram::In | Hexagram::Out(_) | Hexagram::Leaving(_))
    }

    /// Where it is on the screen while its window shows: out, or leaving.
    pub(super) fn out(&self) -> Option<Out> {
        match self.hexagram {
            Hexagram::Out(out) | Hexagram::Leaving(out) => Some(out),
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

    /// It goes in at once: its window is hidden, at the generation answered. From out or leaving.
    pub(super) fn go_in(&mut self) -> Option<Generation> {
        matches!(self.hexagram, Hexagram::Out(_) | Hexagram::Leaving(_)).then(|| self.change(Hexagram::In))
    }

    /// It begins to leave: its page slides it back behind the edge, at the generation answered.
    /// Only from out.
    pub(super) fn leave(&mut self) -> Option<Generation> {
        match self.hexagram {
            Hexagram::Out(out) => Some(self.change(Hexagram::Leaving(out))),
            _ => None,
        }
    }

    /// The pointer came back while it left: it is out again where it was. Only from leaving.
    pub(super) fn come_back(&mut self) -> Option<Generation> {
        match self.hexagram {
            Hexagram::Leaving(out) => Some(self.change(Hexagram::Out(out))),
            _ => None,
        }
    }

    /// Its page has drawn it gone, or it has taken too long: its window hides, at the generation
    /// answered. Only while it is leaving.
    pub(super) fn gone_in(&mut self) -> Option<Generation> {
        matches!(self.hexagram, Hexagram::Leaving(_)).then(|| self.change(Hexagram::In))
    }

    /// It comes out as `out` for a moment, without the pointer (#1502): from in, its window shows
    /// there; out or leaving at the same place, it stays out until `out` says; out somewhere else,
    /// its window moves there. Not while it is off or starting.
    pub(super) fn peek(&mut self, out: Out) -> Option<Peeked> {
        match self.hexagram {
            Hexagram::In => Some(Peeked::Shown(self.change(Hexagram::Out(out)))),
            Hexagram::Out(now) | Hexagram::Leaving(now) if now.same_place(&out) => {
                Some(Peeked::Held(self.change(Hexagram::Out(Out { held_until: out.held_until, ..now }))))
            }
            Hexagram::Out(_) | Hexagram::Leaving(_) => Some(Peeked::Shown(self.change(Hexagram::Out(out)))),
            Hexagram::Off | Hexagram::Starting => None,
        }
    }
}

/// What a moment out did ([`Machine::peek`]), at the generation it took.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Peeked {
    /// Its window is to show where it is now.
    Shown(Generation),
    /// It was out there already: its page reads that it stays.
    Held(Generation),
}

impl Out {
    /// Out at the same place as `other`: the same edge, place along it and work area.
    fn same_place(&self, other: &Out) -> bool {
        self.edge == other.edge && self.along == other.along && self.work == other.work
    }

    /// Out at `place`'s edge, place along it and work area.
    fn at(&self, place: &Place) -> bool {
        self.edge == place.edge && self.along == place.along && self.work == place.work
    }
}

/// What the pointer asks of the hexagram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Move {
    Stay,
    ComeOut,
    /// Away for a moment: it slides back behind the edge.
    Leave,
    /// Back on its window while it left: it is out again.
    ComeBack,
    /// It hides at once: its edge or its monitor changed, or its page took too long to slide it back.
    GoIn,
}

/// The pointer's watch: how long it has stayed near the hidden hexagram's edge, or away from the
/// hexagram that is out, and since when the hexagram has been leaving.
#[derive(Debug, Default)]
pub(super) struct Watch {
    near_since: Option<(Instant, f64)>,
    away_since: Option<Instant>,
    leaving_since: Option<Instant>,
    /// The pointer has been on the window since the hexagram last came out.
    touched: bool,
}

impl Watch {
    /// What the pointer at `cursor` asks, now, of the hexagram at `hexagram`, which hides at
    /// `place`. Near the edge for a moment it comes out; away from it for a moment it leaves, and
    /// back on its window while it leaves it comes back. Out for a moment on its own (#1502), it
    /// stays until that moment is over, and leaves then unless the pointer came onto it. It goes
    /// in at once when its edge, its place along it or its monitor changed, or when it has left for
    /// [`LEAVE_WITHIN`].
    pub(super) fn decide(&mut self, hexagram: Hexagram, place: Place, cursor: (f64, f64), now: Instant) -> Move {
        let Place { edge, along, work, scale } = place;
        match hexagram {
            Hexagram::In => {
                self.away_since = None;
                self.leaving_since = None;
                self.touched = false;
                let near = near_edge(edge, along, work, scale, cursor).then(|| depth(edge, work, cursor));
                if held_near(near, &mut self.near_since, now, STAY_STILL * scale) {
                    self.near_since = None;
                    Move::ComeOut
                } else {
                    Move::Stay
                }
            }
            Hexagram::Out(out) => {
                self.near_since = None;
                self.leaving_since = None;
                if !out.at(&place) {
                    self.away_since = None;
                    return Move::GoIn;
                }
                if inside(out.rect, cursor, STAY_MARGIN * scale) {
                    self.away_since = None;
                    self.touched = true;
                    return Move::Stay;
                }
                if let Some(until) = out.held_until {
                    // Out for a moment on its own: it stays meanwhile, and leaves when the moment
                    // is over, unless the pointer came onto it (then as usual).
                    if now < until {
                        self.away_since = None;
                        return Move::Stay;
                    }
                    if !self.touched {
                        self.leaving_since = Some(now);
                        return Move::Leave;
                    }
                }
                match self.away_since {
                    Some(since) if now.duration_since(since) >= HIDE_AFTER => {
                        self.away_since = None;
                        self.leaving_since = Some(now);
                        Move::Leave
                    }
                    Some(_) => Move::Stay,
                    None => {
                        self.away_since = Some(now);
                        Move::Stay
                    }
                }
            }
            Hexagram::Leaving(out) => {
                self.near_since = None;
                self.away_since = None;
                if !out.at(&place) {
                    self.leaving_since = None;
                    return Move::GoIn;
                }
                if inside(out.rect, cursor, STAY_MARGIN * scale) {
                    self.leaving_since = None;
                    return Move::ComeBack;
                }
                let since = *self.leaving_since.get_or_insert(now);
                if now.duration_since(since) >= LEAVE_WITHIN {
                    self.leaving_since = None;
                    Move::GoIn
                } else {
                    Move::Stay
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
mod conformance;

#[cfg(test)]
mod tests {
    use super::super::{Along, Edge, Rect, COME_OUT_AFTER, PEEK_FOR, WATCH_EVERY};
    use super::*;

    const WORK: Rect = (0, 0, 1920, 1032);

    fn out_at(edge: Edge, work: Rect) -> Out {
        super::super::out_at(edge, Along::Center, work, 1.0)
    }

    fn place(edge: Edge, work: Rect) -> Place {
        Place { edge, along: Along::Center, work, scale: 1.0 }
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
        assert_eq!(watch.decide(Hexagram::In, place(Edge::Right, WORK), edge, start), Move::Stay);
        assert_eq!(watch.decide(Hexagram::In, place(Edge::Right, WORK), edge, start + WATCH_EVERY), Move::Stay);
        assert_eq!(watch.decide(Hexagram::In, place(Edge::Right, WORK), edge, start + COME_OUT_AFTER), Move::ComeOut);
        let out = Hexagram::Out(out_at(Edge::Right, WORK));
        let then = start + COME_OUT_AFTER;
        // On its window it stays; away for a moment it goes in.
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (1800.0, 516.0), then), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (900.0, 516.0), then), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (900.0, 516.0), then + HIDE_AFTER / 2), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (900.0, 516.0), then + HIDE_AFTER), Move::Leave);
        // Back on its window before the moment is over: the wait starts again.
        let mut watch = Watch::default();
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (900.0, 516.0), then), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (1800.0, 516.0), then + HIDE_AFTER / 2), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (900.0, 516.0), then + HIDE_AFTER), Move::Stay);
    }

    #[test]
    fn a_changed_edge_or_monitor_puts_it_back_at_once() {
        let mut watch = Watch::default();
        let now = Instant::now();
        let out = Hexagram::Out(out_at(Edge::Right, WORK));
        assert_eq!(watch.decide(out, place(Edge::Left, WORK), (1800.0, 516.0), now), Move::GoIn);
        assert_eq!(watch.decide(out, place(Edge::Right, (1920, 0, 1280, 760)), (1800.0, 516.0), now), Move::GoIn);
    }

    // #1500: it slides back behind its edge before its window hides, as it came out.
    #[test]
    fn away_for_a_moment_it_leaves_and_its_window_hides_once_its_page_has_drawn_it_gone() {
        let mut machine = Machine::default();
        let start = machine.begin_start().unwrap();
        machine.started(start, true);
        let out = out_at(Edge::Right, WORK);
        machine.come_out(out).unwrap();
        let leaving = machine.leave().unwrap();
        assert_eq!(machine.hexagram(), Hexagram::Leaving(out));
        assert!(machine.is_on(), "its commands still work while it leaves");
        assert_eq!(machine.out(), Some(out), "the panel still opens beside it");
        assert_eq!(machine.leave(), None, "leaving already");
        assert_eq!(machine.come_out(out), None, "not from leaving: it comes back");
        let hidden = machine.gone_in().unwrap();
        assert!(!machine.is_current(leaving));
        assert!(machine.is_current(hidden));
        assert_eq!(machine.hexagram(), Hexagram::In);
        // Gone in already: a late word of its page changes nothing.
        assert_eq!(machine.gone_in(), None);
    }

    #[test]
    fn the_pointer_back_on_its_window_while_it_leaves_brings_it_out_again() {
        let mut machine = Machine::default();
        let start = machine.begin_start().unwrap();
        machine.started(start, true);
        let out = out_at(Edge::Top, WORK);
        machine.come_out(out).unwrap();
        machine.leave().unwrap();
        machine.come_back().unwrap();
        assert_eq!(machine.hexagram(), Hexagram::Out(out));
        assert_eq!(machine.come_back(), None, "out already");
        assert_eq!(machine.gone_in(), None, "its page's late word does not hide it once it is out again");
        // Put away at once (its page opened the main window): from leaving too.
        machine.leave().unwrap();
        machine.go_in().unwrap();
        assert_eq!(machine.hexagram(), Hexagram::In);
    }

    #[test]
    fn a_hexagram_that_leaves_comes_back_under_the_pointer_and_hides_on_its_own_after_a_while() {
        let mut watch = Watch::default();
        let now = Instant::now();
        let leaving = Hexagram::Leaving(out_at(Edge::Right, WORK));
        assert_eq!(watch.decide(leaving, place(Edge::Right, WORK), (900.0, 516.0), now), Move::Stay);
        assert_eq!(watch.decide(leaving, place(Edge::Right, WORK), (900.0, 516.0), now + LEAVE_WITHIN / 2), Move::Stay);
        assert_eq!(watch.decide(leaving, place(Edge::Right, WORK), (900.0, 516.0), now + LEAVE_WITHIN), Move::GoIn);
        // Back on its window before it has gone: it comes back.
        let mut watch = Watch::default();
        assert_eq!(watch.decide(leaving, place(Edge::Right, WORK), (900.0, 516.0), now), Move::Stay);
        assert_eq!(watch.decide(leaving, place(Edge::Right, WORK), (1800.0, 516.0), now + LEAVE_WITHIN / 2), Move::ComeBack);
        // Its edge changed while it left: it hides at once.
        let mut watch = Watch::default();
        assert_eq!(watch.decide(leaving, place(Edge::Left, WORK), (1800.0, 516.0), now), Move::GoIn);
    }

    // #1502, decision 6: turned on, or set to come out somewhere else, it comes out for a moment.
    #[test]
    fn out_for_a_moment_it_stays_then_leaves_unless_the_pointer_came_onto_it() {
        let mut machine = Machine::default();
        assert_eq!(machine.peek(out_at(Edge::Right, WORK)), None, "not while off");
        let start = machine.begin_start().unwrap();
        machine.started(start, true);
        let now = Instant::now();
        let held = Out { held_until: Some(now + PEEK_FOR), ..out_at(Edge::Right, WORK) };
        assert!(matches!(machine.peek(held), Some(Peeked::Shown(_))));
        assert_eq!(machine.hexagram(), Hexagram::Out(held));
        // Asked again at the same place: it stays out longer, where it is.
        let longer = Out { held_until: Some(now + PEEK_FOR * 2), ..out_at(Edge::Right, WORK) };
        assert!(matches!(machine.peek(longer), Some(Peeked::Held(_))));
        // Somewhere else: its window moves there.
        assert!(matches!(machine.peek(out_at(Edge::Top, WORK)), Some(Peeked::Shown(_))));

        let out = Hexagram::Out(held);
        let mut watch = Watch::default();
        let away = (900.0, 516.0);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), away, now), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), away, now + PEEK_FOR / 2), Move::Stay, "the pointer is away, and it stays");
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), away, now + PEEK_FOR), Move::Leave, "the moment is over");
        // The pointer came onto it meanwhile: it stays until the pointer has been away as usual.
        let mut watch = Watch::default();
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), (1800.0, 516.0), now), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), away, now + PEEK_FOR), Move::Stay);
        assert_eq!(watch.decide(out, place(Edge::Right, WORK), away, now + PEEK_FOR + HIDE_AFTER), Move::Leave);
        // Its place along the edge changed: it goes in at once.
        let mut watch = Watch::default();
        let elsewhere = Place { along: Along::End, ..place(Edge::Right, WORK) };
        assert_eq!(watch.decide(out, elsewhere, away, now), Move::GoIn);
    }

    #[test]
    fn off_or_starting_the_pointer_asks_nothing() {
        let mut watch = Watch::default();
        let now = Instant::now();
        for hexagram in [Hexagram::Off, Hexagram::Starting] {
            assert_eq!(watch.decide(hexagram, place(Edge::Right, WORK), (1919.0, 516.0), now + COME_OUT_AFTER), Move::Stay);
        }
    }
}
