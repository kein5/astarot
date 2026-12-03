//! The life of a bundled server against its definition, `tools/state_machines/bundled-server.toml`,
//! which `docs/spec/reference/state-machines.md` is drawn from (CT-05).
//!
//! Each transition of the definition has a driver here that takes a real server, on the stand-in
//! for speech.cpp (`fake-speech`), from the transition's `from` state through its event, and
//! answers the states it saw before and after. The test fails when the definition names a state
//! the code does not have or misses one it has, when a transition has no driver or a driver no
//! transition, and when a driver does not go from `from` to `to`.
//!
//! A state that only lasts while the server's own thread works (Stopping) is held: the thread tells
//! the end of its listener before it sets the end state, and the hook it tells waits there.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use astarot_speech_server::server::{Hooks, Launch, SpeechServer, State};
use astarot_speech_server::settings::{start_options, Profile, StartOptions};
use astarot_speech_server::{Code, SpeechServers};
use serde_json::json;

const DEFINITION: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/state_machines/bundled-server.toml");
const FAKE: &str = env!("CARGO_BIN_EXE_fake-speech");
const ENDPOINT: &str = "[*]";
const LONG: Duration = Duration::from_secs(5);
/// A speech profile: its server tells the end of its listener, where a hold can wait.
const PROFILE: Profile = Profile::Japanese;

/// The name the definition gives each state. The match makes a new state fail to build until it is
/// named here and listed in `STATES`.
fn name(state: State) -> &'static str {
    match state {
        State::Stopped => "Stopped",
        State::Preparing => "Preparing",
        State::Ready => "Ready",
        State::Stopping => "Stopping",
        State::Failed => "Failed",
    }
}

const STATES: [State; 5] = [State::Stopped, State::Preparing, State::Ready, State::Stopping, State::Failed];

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

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("astarot-speech-machine-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path.canonicalize().unwrap())
    }

    /// The options of a start whose model's name picks what the stand-in does: "tts" answers,
    /// "wait" never does, "crash" exits at once.
    fn options(&self, model: &str) -> StartOptions {
        let path = self.0.join(format!("{model}.gguf"));
        std::fs::write(&path, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
        let row = json!({ "model": path.to_str().unwrap() });
        start_options(&json!({ "profiles": { PROFILE.settings_row().name(): row } }), PROFILE).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn launch() -> Launch {
    let mut launch = Launch::fixed(FAKE);
    launch.start_timeout = LONG;
    launch
}

fn wait_for(what: impl Fn() -> bool) {
    let deadline = Instant::now() + LONG;
    while !what() {
        assert!(Instant::now() < deadline, "the condition did not come true");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn state(server: &SpeechServer) -> &'static str {
    name(server.health().state)
}

fn settled(server: &SpeechServer) -> &'static str {
    wait_for(|| !matches!(server.health().state, State::Preparing));
    state(server)
}

/// Where the server's thread waits in its cleanup, before it sets the end state, until released.
#[derive(Default)]
struct Hold {
    // (reached, released)
    at: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Hold {
    fn wait_here(&self) {
        let mut at = self.at.lock().unwrap();
        at.0 = true;
        self.changed.notify_all();
        let _released = self.changed.wait_timeout_while(at, LONG, |at| !at.1).unwrap();
    }

    fn reached(&self) {
        let at = self.at.lock().unwrap();
        let (at, _) = self.changed.wait_timeout_while(at, LONG, |at| !at.0).unwrap();
        assert!(at.0, "the server's thread did not reach its cleanup");
    }

    fn release(&self) {
        self.at.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

fn notice_fails(_: Profile) {
    panic!("the owner's notice of the end fails");
}

/// A server whose cleanup waits on `hold`; with `fail_notice`, its owner's notice of the end fails.
fn held_server(options: StartOptions, launch: Launch, hold: &Arc<Hold>, fail_notice: bool) -> SpeechServer {
    let held = hold.clone();
    let hooks = Hooks {
        on_listener: Some(Box::new(move |listener| {
            if listener.is_none() {
                held.wait_here();
            }
        })),
        on_end: fail_notice.then(|| Box::new(notice_fails) as Box<dyn Fn(Profile) + Send + Sync>),
        ..Hooks::default()
    };
    SpeechServer::new(PROFILE, options, launch, hooks)
}

/// A server held in Stopping after a stop from `from` (Preparing or Ready).
fn stopping(folder: &Folder, from: &str, launch: Launch, hold: &Arc<Hold>, fail_notice: bool) -> SpeechServer {
    let model = if from == "Ready" { "tts" } else { "wait" };
    let server = held_server(folder.options(model), launch, hold, fail_notice);
    server.start().unwrap();
    if from == "Ready" {
        assert_eq!(settled(&server), "Ready");
    } else {
        // The process was launched, so its cleanup tells the end of its listener.
        wait_for(|| server.pid().is_some());
        assert_eq!(state(&server), "Preparing");
    }
    server.stop();
    hold.reached();
    server
}

fn kill(pid: u32) {
    #[cfg(unix)]
    let status = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    #[cfg(windows)]
    let status = std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).status();
    assert!(status.unwrap().success(), "the process could not be ended from outside");
}

type Driver = fn(&str) -> (String, String);

fn seen(from: &str, to: &str) -> (String, String) {
    (from.to_owned(), to.to_owned())
}

fn created(_: &str) -> (String, String) {
    let server = SpeechServer::new(PROFILE, StartOptions::default(), launch(), Hooks::default());
    seen(ENDPOINT, state(&server))
}

fn start(_: &str) -> (String, String) {
    let folder = Folder::new();
    let hub = SpeechServers::new(launch(), None);
    let generation = hub.profile_state(PROFILE).generation;
    // A start decided on another generation is refused and changes nothing.
    assert_eq!(hub.start(PROFILE, folder.options("wait"), generation + 1).err(), Some(Code::SpeechServerStaleStart));
    let before = name(hub.profile_state(PROFILE).health.state);
    hub.start(PROFILE, folder.options("wait"), generation).unwrap();
    let after = name(hub.profile_state(PROFILE).health.state);
    // One start at a time: a second one is refused while the first prepares.
    let current = hub.profile_state(PROFILE).generation;
    assert_eq!(hub.start(PROFILE, folder.options("wait"), current).err(), Some(Code::SpeechServerBusy));
    assert!(hub.close(LONG));
    seen(before, after)
}

fn ready(_: &str) -> (String, String) {
    let folder = Folder::new();
    let server = SpeechServer::new(PROFILE, folder.options("tts"), launch(), Hooks::default());
    server.start().unwrap();
    let before = state(&server);
    let after = settled(&server);
    assert!(server.health().base_url.is_some_and(|url| url.starts_with("http://127.0.0.1:")));
    assert!(server.close(LONG));
    seen(before, after)
}

fn start_failed(_: &str) -> (String, String) {
    let folder = Folder::new();
    let server = SpeechServer::new(PROFILE, folder.options("crash"), launch(), Hooks::default());
    server.start().unwrap();
    let before = state(&server);
    let after = settled(&server);
    assert_eq!(server.health().error_code, Some(Code::SpeechServerExited));
    assert!(server.close(LONG));
    seen(before, after)
}

fn stop(from: &str) -> (String, String) {
    let folder = Folder::new();
    let hold = Arc::new(Hold::default());
    let server = stopping(&folder, from, launch(), &hold, false);
    let after = state(&server);
    assert_eq!(server.health().base_url, None);
    hold.release();
    assert!(server.close(LONG));
    seen(from, after)
}

fn exited(_: &str) -> (String, String) {
    let folder = Folder::new();
    let server = SpeechServer::new(PROFILE, folder.options("tts"), launch(), Hooks::default());
    server.start().unwrap();
    let before = settled(&server);
    kill(server.pid().unwrap());
    wait_for(|| server.health().state != State::Ready);
    let after = state(&server);
    assert_eq!((server.health().error_code, server.health().base_url), (Some(Code::SpeechServerExited), None));
    assert!(server.close(LONG));
    seen(before, after)
}

/// A launch whose process is still reported there after the cleanup ended it while `held` is true
/// (#1786), looked for until `limit`.
fn slow_launch(held: &Arc<AtomicBool>, limit: Duration) -> Launch {
    let mut launch = launch();
    launch.slow_end = Some(held.clone());
    launch.end_check_limit = limit;
    launch
}

/// Both ways: the stop's waits find the process gone, or it is found gone later (#1786).
fn stopped(_: &str) -> (String, String) {
    let folder = Folder::new();
    let hold = Arc::new(Hold::default());
    let server = stopping(&folder, "Ready", launch(), &hold, false);
    let before = state(&server);
    hold.release();
    assert!(server.close(LONG));
    let at_once = seen(before, state(&server));
    // A process held until it is let go, looked for with no limit a test reaches.
    let process = Arc::new(AtomicBool::new(true));
    let slow = SpeechServer::new(PROFILE, folder.options("tts"), slow_launch(&process, LONG * 100), Hooks::default());
    slow.start().unwrap();
    assert_eq!(settled(&slow), "Ready");
    slow.stop();
    assert!(!slow.close(LONG), "the end was confirmed while the process was there");
    let before = state(&slow);
    process.store(false, Ordering::SeqCst);
    wait_for(|| slow.health().state != State::Stopping);
    assert!(slow.close(Duration::ZERO));
    assert_eq!(seen(before, state(&slow)), at_once, "the end found later");
    at_once
}

/// Both paths: the process is not found gone within the check's limit (#1786), and the owner's
/// notice of the end fails.
fn stop_unconfirmed(_: &str) -> (String, String) {
    let folder = Folder::new();
    // Held in Stopping before its process is ended, and never let go, with a limit that has passed
    // by the time the hold is released.
    let hold = Arc::new(Hold::default());
    let never = Arc::new(AtomicBool::new(true));
    let slow = stopping(&folder, "Ready", slow_launch(&never, Duration::ZERO), &hold, false);
    let before = state(&slow);
    hold.release();
    wait_for(|| slow.health().state != State::Stopping);
    assert_eq!(slow.health().error_code, Some(Code::SpeechServerCleanupUnconfirmed));
    assert!(!slow.close(LONG));
    let not_found = seen(before, state(&slow));
    let hold = Arc::new(Hold::default());
    let server = stopping(&folder, "Ready", launch(), &hold, true);
    let before = state(&server);
    hold.release();
    server.close(LONG);
    assert_eq!(server.health().error_code, Some(Code::SpeechServerNotificationFailed));
    assert_eq!(seen(before, state(&server)), not_found, "the notice of the end failed");
    not_found
}

fn done(from: &str) -> (String, String) {
    let folder = Folder::new();
    let model = if from == "Stopped" { "tts" } else { "crash" };
    let server = SpeechServer::new(PROFILE, folder.options(model), launch(), Hooks::default());
    server.start().unwrap();
    // Settled first: a stop that comes before the end of a failed start makes it a clean stop.
    assert_eq!(settled(&server), if from == "Stopped" { "Ready" } else { "Failed" });
    server.close(LONG);
    let before = state(&server);
    // Once it has run, nothing starts it again.
    assert_eq!(server.start().err(), Some(Code::SpeechServerSingleUse));
    assert_eq!(state(&server), before);
    seen(before, ENDPOINT)
}

const DRIVERS: [(&str, Driver); 9] = [
    ("created", created),
    ("start", start),
    ("ready", ready),
    ("start_failed", start_failed),
    ("stop", stop),
    ("exited", exited),
    ("stopped", stopped),
    ("stop_unconfirmed", stop_unconfirmed),
    ("done", done),
];

#[test]
fn the_definition_names_every_state_of_the_code_and_no_other() {
    let (states, _) = definition();
    let code: BTreeSet<String> = STATES.iter().map(|state| name(*state).to_owned()).collect();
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
