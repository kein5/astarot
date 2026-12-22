//! The real bundled speech.cpp with a real model, for a PC that has both. Every test here is
//! ignored, so a run without them lists it as ignored. `--ignored` with a test's name runs it, and
//! it fails when a variable it needs is missing:
//!
//!     cargo test --manifest-path native/speech-server/Cargo.toml --test real -- --ignored --nocapture the_real_server_starts
//!
//! ASTAROT_SPEECHCPP_BUNDLE names a `build/speechcpp` folder and ASTAROT_SPEECH_MODEL a speech
//! (synthesis) model file. ASTAROT_SPEECH_DEVICE picks the device, "cpu" unless given. The check of
//! the files speech.cpp refuses (#2006) needs the bundle alone.
//!
//! The stop checks of #1342 need the bundle, ASTAROT_SPEECH_STANDBY_MODEL, an Irodori-TTS model, and
//! a GPU in ASTAROT_SPEECH_DEVICE ("gpu" or a name such as "Vulkan1"). ASTAROT_SPEECH_STOPS sets how
//! many times the standby check stops the server (20 unless given). Run them one at a time
//! (`--test-threads=1`) with `--nocapture` to see each stop's time.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use astarot_speech_server::server::{Hooks, Launch, SpeechServer, State, END_CHECK_LIMIT};
use astarot_speech_server::settings::{start_options, Profile};
use astarot_speech_server::Code;
use serde_json::json;

fn bundle() -> std::ffi::OsString {
    std::env::var_os("ASTAROT_SPEECHCPP_BUNDLE").expect("set ASTAROT_SPEECHCPP_BUNDLE")
}

#[test]
#[ignore = "requires ASTAROT_SPEECHCPP_BUNDLE and ASTAROT_SPEECH_MODEL"]
fn the_real_server_starts_answers_and_stops() {
    let bundle = bundle();
    let model = std::env::var("ASTAROT_SPEECH_MODEL").expect("set ASTAROT_SPEECH_MODEL");
    let device = std::env::var("ASTAROT_SPEECH_DEVICE").unwrap_or_else(|_| "cpu".into());
    let settings = json!({"profiles": {"multilingual": {"model": model, "device": device}}});
    let options = start_options(&settings, Profile::Multilingual).unwrap();
    let server = SpeechServer::new(Profile::Multilingual, options, Launch::bundled(bundle), Hooks::default());
    server.start().unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    while !matches!(server.health().state, State::Ready | State::Failed) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    }
    let health = server.health();
    eprintln!("state {} code {:?} device {}", health.state.name(), health.error_code, server.device());
    assert_eq!(health.state, State::Ready, "{:?}", health.error_code);
    let pid = server.pid().unwrap();
    assert!(server.close(Duration::from_secs(5)));
    assert!(gone(pid));
    assert_eq!(server.health().state, State::Stopped);
}

/// #2006 on the real bundled speech.cpp, with no model: a GGUF header made for each refusal. The
/// app reads which refusal it was from the words of speech.cpp's `model_file` line, so a release
/// that words them otherwise shows here as `speech_server_model_unreadable`. Needs only
/// ASTAROT_SPEECHCPP_BUNDLE.
#[test]
#[ignore = "requires ASTAROT_SPEECHCPP_BUNDLE"]
fn the_real_server_tells_a_file_for_another_speech_cpp_from_an_unreadable_one() {
    let bundle = bundle();
    let folder = std::env::temp_dir().join(format!("astarot-model-files-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let newer = [text("general.architecture", "irodori-tts"), number("speech.layout", 99), text("speech.requires", "9.9.9")];
    for (name, header, code) in [
        // A layout that a later release reads, and names.
        ("newer", gguf(&newer), Code::SpeechServerModelTooNew),
        // A model family that no build has.
        ("family", gguf(&[text("general.architecture", "future-family"), number("speech.layout", 1)]), Code::SpeechServerModelUnsupported),
        // Another program's file, with no speech.layout.
        ("foreign", gguf(&[text("general.architecture", "llama")]), Code::SpeechServerModelUnsupported),
        // A file that begins as GGUF and ends there.
        ("cut", b"GGUF\x03\0\0\0".to_vec(), Code::SpeechServerModelUnreadable),
    ] {
        let model = folder.join(format!("{name}.gguf"));
        std::fs::write(&model, header).unwrap();
        let settings = json!({"profiles": {"multilingual": {"model": model.to_str().unwrap(), "device": "cpu"}}});
        let options = start_options(&settings, Profile::Multilingual).unwrap();
        let server = SpeechServer::new(Profile::Multilingual, options, Launch::bundled(&bundle), Hooks::default());
        server.start().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !matches!(server.health().state, State::Ready | State::Failed) {
            assert!(Instant::now() < deadline, "{name}: {:?}", server.health());
            std::thread::sleep(Duration::from_millis(50));
        }
        let health = server.health();
        assert_eq!((health.state, health.error_code), (State::Failed, Some(code)), "{name}");
        assert!(server.close(Duration::from_secs(5)));
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// A GGUF file of version 3 with these keys and no tensors: all of it that speech.cpp reads before
/// it refuses the file.
fn gguf(keys: &[Vec<u8>]) -> Vec<u8> {
    let mut file = b"GGUF".to_vec();
    file.extend(3u32.to_le_bytes());
    file.extend(0u64.to_le_bytes());
    file.extend((keys.len() as u64).to_le_bytes());
    keys.iter().for_each(|key| file.extend(key));
    file.resize(file.len().next_multiple_of(32), 0);
    file
}

/// A key's name and its GGUF type.
fn key(name: &str, kind: u32) -> Vec<u8> {
    let mut key = (name.len() as u64).to_le_bytes().to_vec();
    key.extend(name.as_bytes());
    key.extend(kind.to_le_bytes());
    key
}

/// A string key (GGUF type 8).
fn text(name: &str, value: &str) -> Vec<u8> {
    let mut key = key(name, 8);
    key.extend((value.len() as u64).to_le_bytes());
    key.extend(value.as_bytes());
    key
}

/// A 32-bit unsigned key (GGUF type 4).
fn number(name: &str, value: u32) -> Vec<u8> {
    let mut key = key(name, 4);
    key.extend(value.to_le_bytes());
    key
}

/// The bundle, the Irodori-TTS model and the GPU device of the stop checks.
fn standby_setup() -> (std::ffi::OsString, String, String) {
    let bundle = bundle();
    let model = std::env::var("ASTAROT_SPEECH_STANDBY_MODEL").expect("set ASTAROT_SPEECH_STANDBY_MODEL");
    let device = std::env::var("ASTAROT_SPEECH_DEVICE").ok().filter(|device| device != "cpu" && device != "auto");
    (bundle, model, device.expect("set ASTAROT_SPEECH_DEVICE to a GPU"))
}

fn japanese(bundle: &std::ffi::OsString, model: &str, device: &str, low_latency: bool, hooks: Hooks) -> SpeechServer {
    let settings = json!({"profiles": {"japanese": {"model": model, "device": device, "low_latency": low_latency}}});
    let options = start_options(&settings, Profile::Japanese).unwrap();
    SpeechServer::new(Profile::Japanese, options, Launch::bundled(bundle), hooks)
}

/// #1342 on a real GPU: with low latency on, a stop while the standby keeps asking the server
/// for speech ends as Stopped, with no `speech_server_cleanup_unconfirmed`, and soon. Each stop
/// comes at another point of the standby's request cycle (100 ms apart plus the request).
/// A process still there after the stop's waits is looked for later (#1786): such a stop ends
/// as Stopped once it is found gone, and the test says how long that took.
#[test]
#[ignore = "requires ASTAROT_SPEECHCPP_BUNDLE, ASTAROT_SPEECH_STANDBY_MODEL and a GPU in ASTAROT_SPEECH_DEVICE"]
fn the_real_standby_server_stops_cleanly_each_time() {
    let (bundle, model, device) = standby_setup();
    let stops: u32 = std::env::var("ASTAROT_SPEECH_STOPS").ok().and_then(|n| n.parse().ok()).unwrap_or(20);
    let mut times = Vec::new();
    let mut cycles = Vec::new();
    let mut failures = Vec::new();
    let mut later = Vec::new();
    for round in 0..stops {
        let server = japanese(&bundle, &model, &device, true, Hooks::default());
        server.start().unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        while !(server.health().state == State::Ready
            && server.health().low_latency.is_some_and(|s| s.state == "ready"))
        {
            let health = server.health();
            assert!(health.state != State::Failed, "round {round}: {health:?}");
            assert!(Instant::now() < deadline, "round {round}: the standby did not get ready");
            std::thread::sleep(Duration::from_millis(20));
        }
        // How often a standby request completes: the request plus the 100 ms between requests.
        // Watching it also puts each stop at another point of the cycle.
        let watch = Instant::now() + Duration::from_millis(1000 + 37 * u64::from(round % 10));
        let mut seen = Vec::new();
        let mut last = None;
        while Instant::now() < watch {
            let completed = server.health().low_latency.map_or(0, |standby| standby.completed);
            if last.is_some_and(|last| last != completed) {
                seen.push(Instant::now());
            }
            last = Some(completed);
            std::thread::sleep(Duration::from_millis(2));
        }
        if let [first, .., end] = seen.as_slice() {
            cycles.push((*end - *first) / (seen.len() as u32 - 1));
        }
        let completed = last.unwrap_or(0);
        let pid = server.pid().unwrap();
        let began = Instant::now();
        server.stop();
        let closed = server.close(Duration::from_secs(5));
        let took = began.elapsed();
        // The end is checked later while the server still says Stopping.
        let mut found = None;
        if !closed && server.health().state == State::Stopping {
            let limit = END_CHECK_LIMIT + Duration::from_secs(1);
            while server.health().state == State::Stopping && began.elapsed() < limit {
                std::thread::sleep(Duration::from_millis(20));
            }
            let after = began.elapsed();
            found = Some(after);
            later.push(after);
        }
        let closed = server.close(Duration::ZERO);
        let health = server.health();
        eprintln!(
            "round {round}: stop took {took:?}, end confirmed {}, closed {closed}, state {}, code {:?}, standby {:?}, requests done before the stop {completed}",
            found.map_or_else(|| "at once".to_owned(), |after| format!("later, {after:?} after the stop")),
            health.state.name(),
            health.error_code,
            health.low_latency.as_ref().map(|standby| standby.state),
        );
        if (closed, health.state, health.error_code) != (true, State::Stopped, None) || !gone(pid) {
            let since = began.elapsed();
            let ended = gone_within(pid, Duration::from_secs(30)).map(|after| after + since);
            failures
                .push(format!("round {round}: closed {closed}, {health:?}, process gone {:?} after the stop", ended));
        }
        times.push(took);
    }
    times.sort();
    if let (Some(first), Some(last)) = (times.first(), times.last()) {
        eprintln!("{} stops: fastest {first:?}, median {:?}, slowest {last:?}", times.len(), times[times.len() / 2]);
    }
    cycles.sort();
    if let (Some(first), Some(last)) = (cycles.first(), cycles.last()) {
        eprintln!(
            "a standby request every {first:?} to {last:?} (median {:?}), 100 ms of it between requests",
            cycles[cycles.len() / 2]
        );
    }
    later.sort();
    if let (Some(first), Some(last)) = (later.first(), later.last()) {
        eprintln!("{} of {stops} ends confirmed later, {first:?} to {last:?} after the stop", later.len());
    }
    assert!(failures.is_empty(), "{} of {stops} stops did not end cleanly:\n{}", failures.len(), failures.join("\n"));
}

/// #1342 on a real GPU: a stop during the warm-up of a server that has just come up ends the
/// warm-up's request at once. An empty shader cache makes it a first start, with the longest
/// warm-up (`__GL_SHADER_DISK_CACHE_PATH` on NVIDIA); it is not needed.
#[test]
#[ignore = "requires ASTAROT_SPEECHCPP_BUNDLE, ASTAROT_SPEECH_STANDBY_MODEL and a GPU in ASTAROT_SPEECH_DEVICE"]
fn the_real_server_stops_during_its_warm_up() {
    let (bundle, model, device) = standby_setup();
    let (listening, heard) = mpsc::channel();
    let listening = std::sync::Mutex::new(listening);
    let hooks = Hooks {
        on_listener: Some(Box::new(move |port| {
            if port.is_some() {
                let _ = listening.lock().unwrap().send(Instant::now());
            }
        })),
        ..Hooks::default()
    };
    let server = japanese(&bundle, &model, &device, false, hooks);
    server.start().unwrap();
    // The server answered its checks; the warm-up starts right after this.
    let answered = heard.recv_timeout(Duration::from_secs(120)).expect("the server did not come up");
    // Short enough to come before the warm-up's request ends even with a warm driver cache
    // (about 130 ms on an RTX 3060 Ti).
    std::thread::sleep(Duration::from_millis(30));
    let preparing = server.health().state == State::Preparing;
    let pid = server.pid().unwrap();
    let began = Instant::now();
    server.stop();
    let closed = server.close(Duration::from_secs(5));
    let took = began.elapsed();
    let health = server.health();
    eprintln!(
        "stopped {:?} after it came up, still warming up: {preparing}; stop took {took:?}, closed {closed}, state {}, code {:?}",
        began - answered,
        health.state.name(),
        health.error_code,
    );
    assert!(preparing, "the warm-up ended before the stop; it cannot show what this checks");
    assert_eq!((closed, health.state, health.error_code), (true, State::Stopped, None));
    assert!(gone(pid), "process {pid} still runs");
}

/// How long the process took to go, from now; None when it still ran after `limit`.
fn gone_within(pid: u32, limit: Duration) -> Option<Duration> {
    let began = Instant::now();
    while began.elapsed() < limit {
        if gone(pid) {
            return Some(began.elapsed());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

#[cfg(target_os = "linux")]
fn gone(pid: u32) -> bool {
    !std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// Asked of `tasklist`. A `tasklist` that cannot run or fails fails the test: it says nothing
/// about the process.
#[cfg(windows)]
fn gone(pid: u32) -> bool {
    let output = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .expect("tasklist could not run");
    assert!(output.status.success(), "tasklist failed: {}", String::from_utf8_lossy(&output.stderr));
    !String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn gone(_pid: u32) -> bool {
    true
}
