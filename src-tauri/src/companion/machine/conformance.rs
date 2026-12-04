//! The hexagram's machine against its definition, `tools/state_machines/tray-hexagram.toml`, which
//! `docs/spec/reference/state-machines.md` is drawn from (CT-05).
//!
//! Each transition of the definition has a driver here that takes a real `Machine` from the
//! transition's `from` state through its event, and answers the states it saw before and after. The
//! test fails when the definition names a state the code does not have or misses one it has, when a
//! transition has no driver or a driver no transition, and when a driver does not go from `from` to
//! `to`.

use std::collections::BTreeSet;
use std::time::Instant;

use super::super::{out_at, Along, Edge, Rect, PEEK_FOR};
use super::*;

const DEFINITION: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/state_machines/tray-hexagram.toml");
const ENDPOINT: &str = "[*]";
const WORK: Rect = (0, 0, 1920, 1032);

/// The name the definition gives each state. The match makes a new state fail to build until it is
/// named here and listed in `hexagrams`.
fn name(hexagram: Hexagram) -> &'static str {
    match hexagram {
        Hexagram::Off => "Off",
        Hexagram::Starting => "Starting",
        Hexagram::In => "In",
        Hexagram::Out(_) => "Out",
        Hexagram::Leaving(_) => "Leaving",
    }
}

fn out(edge: Edge) -> Out {
    out_at(edge, Along::Center, WORK, 1.0)
}

fn hexagrams() -> [Hexagram; 5] {
    let out = out(Edge::Right);
    [Hexagram::Off, Hexagram::Starting, Hexagram::In, Hexagram::Out(out), Hexagram::Leaving(out)]
}

/// The states, and (id, from, to) of each transition for each `from` it names.
fn definition() -> (BTreeSet<String>, Vec<(String, String, String)>) {
    let text = std::fs::read_to_string(DEFINITION).expect("the definition can be read");
    let table: toml::Table = text.parse().expect("the definition is TOML");
    let text_of = |value: &toml::Value| value.as_str().expect("a text").to_owned();
    let states = table["state"].as_array().expect("[[state]]").iter().map(|state| text_of(&state["id"])).collect();
    let mut transitions = Vec::new();
    for transition in table["transition"].as_array().expect("[[transition]]") {
        let sources = match &transition["from"] {
            toml::Value::Array(sources) => sources.iter().map(text_of).collect(),
            source => vec![text_of(source)],
        };
        for source in sources {
            transitions.push((text_of(&transition["id"]), source, text_of(&transition["to"])));
        }
    }
    (states, transitions)
}

/// A machine in the state named: started, out at the right edge, then leaving.
fn machine_in(state: &str) -> Machine {
    let mut machine = Machine::default();
    if state != "Off" {
        let start = machine.begin_start().unwrap();
        if state != "Starting" {
            assert!(machine.started(start, true));
        }
        if matches!(state, "Out" | "Leaving") {
            machine.come_out(out(Edge::Right)).unwrap();
        }
        if state == "Leaving" {
            machine.leave().unwrap();
        }
    }
    assert_eq!(name(machine.hexagram()), state);
    machine
}

fn state(machine: &Machine) -> String {
    name(machine.hexagram()).to_owned()
}

type Driver = fn(&str) -> (String, String);

fn created(_: &str) -> (String, String) {
    (ENDPOINT.to_owned(), state(&Machine::default()))
}

fn begin_start(_: &str) -> (String, String) {
    let mut machine = machine_in("Off");
    let before = state(&machine);
    let start = machine.begin_start().unwrap();
    assert!(machine.is_current(start));
    assert_eq!(machine.begin_start(), None, "one start at a time");
    (before, state(&machine))
}

fn started(_: &str) -> (String, String) {
    // A window made for a start that is no longer the latest is not taken.
    let mut stale = machine_in("Off");
    let old = stale.begin_start().unwrap();
    stale.stop();
    stale.begin_start().unwrap();
    assert!(!stale.started(old, true));
    assert_eq!(state(&stale), "Starting");

    let mut machine = Machine::default();
    let start = machine.begin_start().unwrap();
    let before = state(&machine);
    assert!(machine.started(start, true));
    assert!(machine.is_on());
    (before, state(&machine))
}

fn start_failed(_: &str) -> (String, String) {
    let mut machine = Machine::default();
    let start = machine.begin_start().unwrap();
    let before = state(&machine);
    assert!(!machine.started(start, false));
    (before, state(&machine))
}

fn come_out(_: &str) -> (String, String) {
    // Out for a moment on its own: its window shows.
    let mut peeked = machine_in("In");
    assert!(matches!(peeked.peek(out(Edge::Top)), Some(Peeked::Shown(_))));
    assert_eq!(state(&peeked), "Out");

    let mut machine = machine_in("In");
    let before = state(&machine);
    let shown = machine.come_out(out(Edge::Right)).unwrap();
    assert!(machine.is_current(shown));
    assert_eq!(machine.come_out(out(Edge::Right)), None, "out already");
    (before, state(&machine))
}

fn peek_again(_: &str) -> (String, String) {
    let mut machine = machine_in("Out");
    let before = state(&machine);
    let longer = Out { held_until: Some(Instant::now() + PEEK_FOR), ..out(Edge::Right) };
    assert!(matches!(machine.peek(longer), Some(Peeked::Held(_))), "at the same place it stays out");
    assert!(matches!(machine.peek(out(Edge::Top)), Some(Peeked::Shown(_))), "elsewhere its window moves");
    assert_eq!(machine.out(), Some(out(Edge::Top)));
    (before, state(&machine))
}

fn leave(_: &str) -> (String, String) {
    let mut machine = machine_in("Out");
    let before = state(&machine);
    machine.leave().unwrap();
    assert!(machine.is_on() && machine.out().is_some(), "its window still shows while it leaves");
    (before, state(&machine))
}

fn come_back(_: &str) -> (String, String) {
    // Out for a moment on its own while it leaves: it is out again.
    let mut peeked = machine_in("Leaving");
    assert!(peeked.peek(out(Edge::Right)).is_some());
    assert_eq!(state(&peeked), "Out");

    let mut machine = machine_in("Leaving");
    let before = state(&machine);
    machine.come_back().unwrap();
    assert_eq!(machine.gone_in(), None, "a late word of its page does not hide it once it is out again");
    (before, state(&machine))
}

fn gone_in(_: &str) -> (String, String) {
    let mut machine = machine_in("Leaving");
    let before = state(&machine);
    let leaving = machine.hexagram();
    let hidden = machine.gone_in().unwrap();
    assert!(machine.is_current(hidden));
    assert_ne!(machine.hexagram(), leaving);
    (before, state(&machine))
}

fn go_in(from: &str) -> (String, String) {
    let mut machine = machine_in("In");
    let shown = machine.come_out(out(Edge::Right)).unwrap();
    let asked = if from == "Leaving" { machine.leave().unwrap() } else { shown };
    let before = state(&machine);
    machine.go_in().unwrap();
    // A window call asked for before it went in again does nothing.
    assert!(!machine.is_current(asked));
    (before, state(&machine))
}

fn stop(from: &str) -> (String, String) {
    let mut machine = machine_in(from);
    let before = state(&machine);
    machine.stop().unwrap();
    assert!(!machine.is_on() && machine.out().is_none());
    assert_eq!(machine.stop(), None, "off already");
    (before, state(&machine))
}

const DRIVERS: [(&str, Driver); 11] = [
    ("created", created),
    ("begin_start", begin_start),
    ("started", started),
    ("start_failed", start_failed),
    ("come_out", come_out),
    ("peek_again", peek_again),
    ("leave", leave),
    ("come_back", come_back),
    ("gone_in", gone_in),
    ("go_in", go_in),
    ("stop", stop),
];

#[test]
fn the_definition_names_every_state_of_the_code_and_no_other() {
    let (states, _) = definition();
    let code: BTreeSet<String> = hexagrams().into_iter().map(|hexagram| name(hexagram).to_owned()).collect();
    assert_eq!(states, code);
}

#[test]
fn each_transition_of_the_definition_is_what_the_code_does() {
    let (_, transitions) = definition();
    let defined: BTreeSet<&str> = transitions.iter().map(|(id, _, _)| id.as_str()).collect();
    let driven: BTreeSet<&str> = DRIVERS.iter().map(|(id, _)| *id).collect();
    assert_eq!(defined, driven, "each transition has a driver and each driver a transition");
    for (id, from, to) in &transitions {
        let driver = DRIVERS.iter().find(|(name, _)| name == id).unwrap().1;
        assert_eq!(driver(from), (from.clone(), to.clone()), "the transition {id} from {from}");
    }
}
