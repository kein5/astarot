//! The mute control against its definition, `tools/state_machines/voice-route.toml`, which
//! `docs/spec/reference/state-machines.md` is drawn from (CT-05).
//!
//! The states of the definition are the phases of `RouteStatus::phase` ([`RoutePhase`]). Each
//! transition of the definition has a driver here that takes a real route, on the fake OS gate of
//! the tests, from the transition's `from` state through its event, and answers the states it saw
//! before and after. The test fails when the definition names a phase the code does not have or
//! misses one it has, when a transition has no driver or a driver no transition, and when a driver
//! does not go from `from` to `to`.
//!
//! A state that only lasts while the worker works (Confirming) is held: the saved state's write
//! waits until it is released.

use std::collections::BTreeSet;

use super::*;

const DEFINITION: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/state_machines/voice-route.toml");
const ENDPOINT: &str = "[*]";

/// The name the definition gives each phase. The match makes a new phase fail to build until it is
/// named here.
fn name(phase: RoutePhase) -> &'static str {
    match phase {
        RoutePhase::Muted => "Muted",
        RoutePhase::Open => "Open",
        RoutePhase::Confirming => "Confirming",
        RoutePhase::Faulted => "Faulted",
        RoutePhase::Unavailable => "Unavailable",
        RoutePhase::Closed => "Closed",
    }
}

/// Every phase `RouteStatus::phase` gives, over each combination of the fields it reads.
fn phases() -> Vec<RoutePhase> {
    let mut found = Vec::new();
    for bits in 0..32u8 {
        let flag = |bit: u8| bits & (1 << bit) != 0;
        let status = RouteStatus {
            managed: false,
            requested_muted: flag(0),
            observed_muted: None,
            ready: flag(1),
            pending: flag(2),
            error: flag(3).then(|| "gate_control_failed".to_owned()),
            preparing: false,
            generation: 0,
            closed: flag(4),
            requested_direct_suppressed: false,
            observed_direct_suppressed: None,
            observation_id: String::new(),
        };
        if !found.contains(&status.phase()) {
            found.push(status.phase());
        }
    }
    found
}

/// The name of every phase `RouteStatus::phase` gives.
fn names() -> BTreeSet<String> {
    phases().into_iter().map(|phase| name(phase).to_owned()).collect()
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

/// A saved mute state that can be unreadable, whose write can fail, and whose write can wait until
/// it is released.
struct HeldStore {
    value: Mutex<bool>,
    readable: bool,
    fail: Mutex<bool>,
    hold: Mutex<bool>,
    entered: Event,
    release: Event,
}

impl MuteStore for HeldStore {
    fn read(&self) -> Result<bool> {
        if !self.readable {
            return Err(Error::new(Code::InvalidMuteState));
        }
        Ok(*lock(&self.value))
    }

    fn write(&self, muted: bool) -> Result<()> {
        if *lock(&self.hold) {
            self.entered.set();
            assert!(self.release.wait(LONG), "the write was never released");
        }
        if *lock(&self.fail) {
            return Err(Error::new(Code::MuteStateUnavailable));
        }
        *lock(&self.value) = muted;
        Ok(())
    }
}

struct Route {
    control: VoiceRoute,
    gate: Arc<FakeGate>,
    store: Arc<HeldStore>,
}

impl Drop for Route {
    fn drop(&mut self) {
        *lock(&self.store.hold) = false;
        *lock(&self.store.fail) = false;
        self.store.release.set();
        self.gate.release.set();
        self.gate.with(|d| {
            d.missing = false;
            d.fail = false;
        });
        self.control.close(LONG);
    }
}

impl Route {
    /// A route whose saved state is `saved`, or unreadable for None.
    fn new(saved: Option<bool>) -> Route {
        let store = Arc::new(HeldStore {
            value: Mutex::new(saved.unwrap_or(true)),
            readable: saved.is_some(),
            fail: Mutex::new(false),
            hold: Mutex::new(false),
            entered: Event::new(),
            release: Event::new(),
        });
        let gate = FakeGate::new();
        let options = RouteOptions { poll_interval: Duration::from_millis(10), ..RouteOptions::default() };
        let control = VoiceRoute::new(Arc::new(Bus::default()), gate.clone(), store.clone(), options);
        Route { control, gate, store }
    }

    /// A route in the state named, the managed route for Open and Muted when `managed`.
    fn in_state(state: &str, managed: bool) -> Route {
        let route = match state {
            "Muted" | "Open" if managed => {
                let route = Route::new(Some(false));
                route.control.configure(true, LONG, false).unwrap();
                ready(&route.control);
                if state == "Open" {
                    route.control.resume().unwrap();
                    ready(&route.control);
                }
                route
            }
            "Muted" => Route::new(Some(true)),
            "Open" => Route::new(Some(false)),
            "Unavailable" => Route::new(None),
            "Confirming" => {
                let route = Route::new(Some(false));
                route.held(|| route.control.mute().unwrap());
                route
            }
            "Faulted" => {
                let route = Route::new(Some(false));
                *lock(&route.store.fail) = true;
                route.control.mute().unwrap();
                until(|| route.control.status().error.is_some());
                route
            }
            other => panic!("no route is set up in {other}"),
        };
        assert_eq!(route.state(), state);
        route
    }

    fn state(&self) -> String {
        name(self.control.status().phase()).to_owned()
    }

    /// Does `request` with the next write of the saved state held, and waits until the worker is
    /// at it.
    fn held(&self, request: impl FnOnce()) {
        self.store.entered.clear();
        self.store.release.clear();
        *lock(&self.store.hold) = true;
        request();
        assert!(self.store.entered.wait(LONG), "the worker did not reach the write");
    }

    /// Lets the held write go on.
    fn release(&self) {
        *lock(&self.store.hold) = false;
        self.store.release.set();
    }
}

type Driver = fn(&str) -> (String, String);

fn created(saved: Option<bool>) -> (String, String) {
    (ENDPOINT.to_owned(), Route::new(saved).state())
}

fn created_muted(_: &str) -> (String, String) {
    created(Some(true))
}

fn created_open(_: &str) -> (String, String) {
    created(Some(false))
}

fn created_unavailable(_: &str) -> (String, String) {
    let route = Route::new(None);
    assert!(route.control.resume().is_err(), "nothing resumes a route whose saved state is unknown");
    (ENDPOINT.to_owned(), route.state())
}

fn resume(_: &str) -> (String, String) {
    let route = Route::in_state("Muted", false);
    let before = route.state();
    route.held(|| route.control.resume().unwrap());
    let after = route.state();
    // Pending: a second resume is refused.
    assert!(route.control.resume().is_err());
    route.release();
    (before, after)
}

fn confirm_open(_: &str) -> (String, String) {
    let route = Route::in_state("Muted", true);
    route.held(|| route.control.resume().unwrap());
    let before = route.state();
    route.release();
    ready(&route.control);
    assert!(!route.gate.with(|d| d.muted) && !*lock(&route.store.value));
    (before, route.state())
}

fn mute(from: &str) -> (String, String) {
    let route = Route::in_state(from, false);
    let before = route.state();
    route.held(|| route.control.mute().unwrap());
    let after = route.state();
    route.release();
    (before, after)
}

fn revoke(_: &str) -> (String, String) {
    // Entering the managed route mutes.
    let entering = Route::in_state("Open", false);
    entering.held(|| entering.control.configure(true, LONG, false).unwrap());
    assert_eq!(entering.state(), "Confirming");
    entering.release();
    // The source replaced outside the app revokes the resume.
    let route = Route::in_state("Open", true);
    let before = route.state();
    route.held(|| {
        route.gate.with(|d| {
            d.identity = (456, 10);
            d.muted = true;
        })
    });
    let after = route.state();
    route.release();
    ready(&route.control);
    assert!(route.control.status().requested_muted, "the resume was revoked");
    (before, after)
}

fn confirm_muted(_: &str) -> (String, String) {
    let route = Route::in_state("Open", true);
    route.held(|| route.control.mute().unwrap());
    let before = route.state();
    route.release();
    ready(&route.control);
    assert!(route.gate.with(|d| d.muted) && *lock(&route.store.value));
    (before, route.state())
}

fn fail(from: &str) -> (String, String) {
    let route = Route::in_state(from, from != "Confirming");
    let before = route.state();
    if from == "Confirming" {
        // The held write of the mute fails.
        *lock(&route.store.fail) = true;
        route.release();
    } else {
        route.gate.with(|d| d.missing = true);
    }
    until(|| route.control.status().error.is_some());
    assert!(route.control.resume().is_err());
    (before, route.state())
}

fn recover(_: &str) -> (String, String) {
    let route = Route::in_state("Faulted", false);
    let before = route.state();
    *lock(&route.store.fail) = false;
    ready(&route.control);
    assert!(route.control.status().requested_muted, "a failed request leaves it muted");
    (before, route.state())
}

fn close(from: &str) -> (String, String) {
    let route = Route::in_state(from, false);
    let before = route.state();
    route.control.close(Duration::from_millis(50));
    assert!(route.control.mute().is_err(), "a closed route refuses every request");
    (before, route.state())
}

const DRIVERS: [(&str, Driver); 11] = [
    ("created_muted", created_muted),
    ("created_open", created_open),
    ("created_unavailable", created_unavailable),
    ("resume", resume),
    ("confirm_open", confirm_open),
    ("mute", mute),
    ("revoke", revoke),
    ("confirm_muted", confirm_muted),
    ("fail", fail),
    ("recover", recover),
    ("close", close),
];

/// The core sends each phase to the UI (`phase` of `/get/data/voice_route`) by the definition's
/// name in lower case.
#[test]
fn the_core_names_each_phase_as_the_definition_does_in_lower_case() {
    for phase in phases() {
        assert_eq!(phase.name(), name(phase).to_lowercase(), "{phase:?}");
    }
}

#[test]
fn the_definition_names_every_state_of_the_code_and_no_other() {
    let (states, _) = definition();
    assert_eq!(states, names());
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
