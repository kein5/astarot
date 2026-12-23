//! Owned fake HTTP children exercise real process lifetime; no models or GPU.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use astarot_speech_server::server::{Hooks, Launch, SpeechServer, Stage, State};
use astarot_speech_server::settings::{normalize_settings, start_options, Profile, StartOptions};
use astarot_speech_server::{Code, SpeechServers};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-speech");

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("astarot-speech-server-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        // Beside the stand-in, on its file system, so that `place` can link it there.
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path.canonicalize().unwrap())
    }

    fn gguf(&self, name: &str) -> String {
        let path = self.0.join(format!("{name}.gguf"));
        std::fs::write(&path, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn options(folder: &Folder, name: &str, profile: Profile, diarization: Option<&str>) -> StartOptions {
    let mut row = json!({"model": folder.gguf(name)});
    if profile.recognizes() {
        row["vad_model"] = folder.gguf("vad").into();
    }
    if profile == Profile::AsrListening {
        // Listening's server runs Listening's own model, beside Mic input's (#1242).
        row["listening_model"] = row["model"].clone();
        row["model"] = folder.gguf("mic").into();
    }
    if let Some(diarization) = diarization {
        row["diarization_model"] = folder.gguf(diarization).into();
    }
    start_options(&json!({"profiles": {profile.settings_row().name(): row}}), profile).unwrap()
}

fn launch(timeout: Duration) -> Launch {
    let mut launch = Launch::fixed(FAKE);
    launch.start_timeout = timeout;
    launch
}

fn server(profile: Profile, options: StartOptions) -> SpeechServer {
    SpeechServer::new(profile, options, launch(Duration::from_secs(3)), Hooks::default())
}

/// A wait that runs out says how it went: how often it looked, and how long its longest look and
/// its longest sleep took. One sleep of seconds means this thread was held up during the wait.
/// Hundreds of looks with no long look or sleep mean it ran and what it waits for did not come
/// (#1073). A look is timed from the end of the sleep before it and a sleep from the end of its
/// look, so no moment of the wait is left out. The values say nothing about the server's threads.
fn wait_for(what: impl Fn() -> bool) {
    let mut at = Instant::now();
    let deadline = at + Duration::from_secs(4);
    let (mut looks, mut look, mut sleep) = (0, Duration::ZERO, Duration::ZERO);
    loop {
        if what() {
            return;
        }
        let looked = Instant::now();
        looks += 1;
        look = look.max(looked - at);
        assert!(
            looked < deadline,
            "the condition did not come true ({looks} looks, the longest took {look:?}, the longest 10 ms sleep took {sleep:?})"
        );
        std::thread::sleep(Duration::from_millis(10));
        at = Instant::now();
        sleep = sleep.max(at - looked);
    }
}

fn settled(server: &SpeechServer) -> State {
    wait_for(|| matches!(server.health().state, State::Ready | State::Failed));
    server.health().state
}

#[cfg(target_os = "linux")]
fn gone(pid: u32) -> bool {
    // A reaped child has no entry; a zombie would still have one.
    !Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(not(target_os = "linux"))]
fn gone(_pid: u32) -> bool {
    true
}

const SECOND: Duration = Duration::from_secs(3);

#[test]
fn choices_persist_without_recording_process_intent() {
    let default = normalize_settings(&json!({})).unwrap();
    let row = json!({"model": "", "vad_model": "", "diarization_model": "", "listening_model": "", "voice_file": "", "device": "auto", "low_latency": false});
    assert_eq!(
        default.to_json(),
        json!({"version": 1, "profiles": {"japanese": row, "multilingual": row, "asr": row}})
    );
    let mut chosen = default.to_json();
    chosen["profiles"]["asr"]["model"] = "/absent/user-choice.gguf".into();
    chosen["profiles"]["asr"]["diarization_model"] = "/absent/who-speaks.gguf".into();
    assert_eq!(normalize_settings(&chosen).unwrap().to_json(), chosen);
    // Settings saved before the diarization model existed load with none.
    let older = json!({"profiles": {"asr": {"model": "/m.gguf", "vad_model": "/v.gguf", "voice_file": "", "device": "gpu", "low_latency": false}}});
    assert_eq!(normalize_settings(&older).unwrap().profile(Profile::Asr).diarization_model, "");
    assert_eq!(
        normalize_settings(&json!({"profiles": {"asr": {"device": "Vulkan12"}}})).unwrap().profile(Profile::Asr).device,
        "Vulkan12"
    );
}

// #1242: Listening's recognition model is the `asr` profile's `listening_model`. Settings saved before
// it existed load with none, and Listening takes Mic input's model from the same server, as it did;
// the same file as Mic input's is one server too.
#[test]
fn listening_takes_mic_inputs_model_until_it_has_its_own() {
    let older = json!({"profiles": {"asr": {"model": "/m/ja.gguf", "vad_model": "/m/vad.gguf", "diarization_model": "", "voice_file": "", "device": "gpu", "low_latency": false}}});
    let asr = normalize_settings(&older).unwrap().profile(Profile::Asr).clone();
    assert_eq!((asr.listening_model.as_str(), asr.listening_model(), asr.listening_apart()), ("", "/m/ja.gguf", false));
    let row = |listening: &str| {
        let mut chosen = older.clone();
        chosen["profiles"]["asr"]["listening_model"] = listening.into();
        let settings = normalize_settings(&chosen).unwrap();
        assert_eq!(settings.to_json()["profiles"]["asr"]["listening_model"], listening, "kept as chosen");
        settings.profile(Profile::Asr).clone()
    };
    let same = row("/m/ja.gguf");
    assert_eq!((same.listening_model(), same.listening_apart()), ("/m/ja.gguf", false));
    let own = row("/m/qwen3-asr.gguf");
    assert_eq!((own.model.as_str(), own.listening_model(), own.listening_apart()), ("/m/ja.gguf", "/m/qwen3-asr.gguf", true));
}

// A downloaded model replaces one file of a profile's own row (#1477); Listening's model is the asr
// row's `listening_model`, and a field that holds no file is not one to replace.
#[test]
fn a_file_of_a_profiles_own_row_can_be_replaced() {
    let mut settings = normalize_settings(&json!({"profiles": {"asr": {"model": "/m/ja.gguf", "vad_model": "/m/vad.gguf"}}})).unwrap();
    let vad = settings.file_mut(Profile::Asr, "vad_model").unwrap();
    assert_eq!(vad, "/m/vad.gguf");
    *vad = "/d/vad.gguf".into();
    for (field, path) in [("model", "/d/asr.gguf"), ("diarization_model", "/d/who.gguf"), ("listening_model", "/d/qwen3.gguf")] {
        *settings.file_mut(Profile::Asr, field).unwrap() = path.into();
    }
    *settings.file_mut(Profile::Multilingual, "voice_file").unwrap() = "/d/voice.gguf".into();
    let asr = settings.profile(Profile::Asr);
    assert_eq!(
        [&asr.model, &asr.vad_model, &asr.diarization_model, &asr.listening_model, &asr.voice_file],
        ["/d/asr.gguf", "/d/vad.gguf", "/d/who.gguf", "/d/qwen3.gguf", ""]
    );
    assert_eq!(settings.profile(Profile::Multilingual).voice_file, "/d/voice.gguf");
    assert_eq!(normalize_settings(&settings.to_json()).unwrap(), settings, "the change is what the file holds");
    for (profile, field) in [(Profile::AsrListening, "model"), (Profile::Asr, "device"), (Profile::Japanese, "low_latency"), (Profile::Japanese, "engine")] {
        assert!(settings.file_mut(profile, field).is_none(), "{profile:?} {field}");
    }
}

#[test]
fn invalid_settings_are_rejected() {
    let cases = [
        Value::Null,
        json!({"version": true}),
        json!({"version": 1.0}),
        json!({"version": 2}),
        json!({"active": true}),
        json!({"profiles": {"unknown": {}}}),
        json!({"profiles": {"japanese": {"device": "cuda:0"}}}),
        json!({"profiles": {"japanese": {"device": "Vulkan123"}}}),
        json!({"profiles": {"japanese": {"model": "bad\npath"}}}),
        json!({"profiles": {"japanese": {"model": "x".repeat(4097)}}}),
        json!({"profiles": {"japanese": {"vad_model": "wrong.gguf"}}}),
        json!({"profiles": {"japanese": {"diarization_model": "wrong.gguf"}}}),
        json!({"profiles": {"multilingual": {"diarization_model": "wrong.gguf"}}}),
        json!({"profiles": {"multilingual": {"low_latency": true}}}),
        json!({"profiles": {"japanese": {"low_latency": 1}}}),
        json!({"profiles": {"asr": {"diarization_model": 1}}}),
        json!({"profiles": {"asr": {"voice_file": "wrong.gguf"}}}),
        json!({"profiles": {"asr": {"listening_model": 1}}}),
        json!({"profiles": {"japanese": {"listening_model": "wrong.gguf"}}}),
        json!({"profiles": {"multilingual": {"listening_model": "wrong.gguf"}}}),
        json!({"profiles": {"asr": {"started": true}}}),
        // Listening's server has no settings of its own.
        json!({"profiles": {"asr_listening": {}}}),
    ];
    for case in cases {
        assert_eq!(normalize_settings(&case).err(), Some(Code::SpeechServerSettingsInvalid), "{case}");
    }
}

// #1242: Listening's server runs the asr profile's settings (its VAD and device) with Listening's
// own model, and takes the diarization model, which only Listening asks for; Mic input's server
// then loads its model alone. Without a model of Listening's own, or with Mic input's file, there
// is one server for both, and Listening's has nothing to start.
#[test]
fn listenings_server_runs_the_asr_settings_with_its_own_model() {
    let folder = Folder::new();
    let row = |listening: &str| {
        json!({"profiles": {"asr": {"model": folder.gguf("ja"), "vad_model": folder.gguf("vad"), "diarization_model": folder.gguf("who"),
            "listening_model": listening, "device": "Vulkan1"}}})
    };
    let apart = row(&folder.gguf("qwen3"));
    let mic = start_options(&apart, Profile::Asr).unwrap();
    let listening = start_options(&apart, Profile::AsrListening).unwrap();
    assert_eq!((Path::new(&mic.model), mic.diarization_model.as_str(), mic.listening_model.as_str()), (folder.0.join("ja.gguf").as_path(), "", ""));
    assert_eq!(Path::new(&listening.model), folder.0.join("qwen3.gguf"));
    assert_eq!(Path::new(&listening.diarization_model), folder.0.join("who.gguf"));
    assert_eq!((listening.vad_model.as_str(), listening.device.as_str(), listening.listening_model.as_str()), (mic.vad_model.as_str(), "Vulkan1", ""));
    for shared in [row(""), row(&folder.gguf("ja"))] {
        assert_eq!(start_options(&shared, Profile::AsrListening).err(), Some(Code::SpeechServerModelInvalid), "{shared}");
        let one = start_options(&shared, Profile::Asr).unwrap();
        assert_eq!(Path::new(&one.diarization_model), folder.0.join("who.gguf"), "one server for both keeps the diarization model");
    }
    // Listening's own file is checked as Mic input's is.
    let absent = row(folder.0.join("absent.gguf").to_str().unwrap());
    assert_eq!(start_options(&absent, Profile::AsrListening).err(), Some(Code::SpeechServerModelInvalid));
}

#[test]
fn a_start_requires_local_gguf_files() {
    let folder = Folder::new();
    let bad = folder.0.join("bad.gguf");
    std::fs::write(&bad, b"BAD!").unwrap();
    let asr = folder.gguf("asr");
    let cases = [
        (Profile::Japanese, json!({})),
        (Profile::Japanese, json!({"model": "qwen3-tts-0.6b"})),
        (Profile::Japanese, json!({"model": bad.to_str().unwrap()})),
        (Profile::Asr, json!({"model": asr})),
        (
            Profile::Asr,
            json!({"model": asr, "vad_model": asr, "diarization_model": folder.0.join("absent.gguf").to_str().unwrap()}),
        ),
    ];
    for (profile, row) in cases {
        let settings = json!({"profiles": {profile.name(): row}});
        assert_eq!(start_options(&settings, profile).err(), Some(Code::SpeechServerModelInvalid), "{settings}");
    }
    assert_eq!(options(&folder, "asr", Profile::Asr, None).diarization_model, "");
    let named = options(&folder, "asr", Profile::Asr, Some("diarization"));
    assert_eq!(Path::new(&named.diarization_model), folder.0.join("diarization.gguf"));
}

#[test]
fn an_asr_server_loads_the_diarization_model_it_is_given() {
    let folder = Folder::new();
    for (profile, name, state, code) in [
        (Profile::Asr, "diarization", State::Ready, None),
        (Profile::Asr, "another", State::Failed, Some(Code::SpeechServerModelTasks)),
        (Profile::AsrListening, "diarization", State::Ready, None),
    ] {
        let server = server(profile, options(&folder, "asr", profile, Some(name)));
        server.start().unwrap();
        assert_eq!(settled(&server), state, "{profile:?}");
        assert_eq!(server.health().error_code, code);
        assert!(server.close(SECOND));
    }
}

#[test]
fn a_server_becomes_ready_then_stops_and_reaps_its_child() {
    let folder = Folder::new();
    for (profile, model) in [(Profile::Japanese, "tts"), (Profile::Multilingual, "tts"), (Profile::Asr, "asr"), (Profile::AsrListening, "asr")] {
        let ended = Arc::new(Mutex::new(Vec::new()));
        let listeners = Arc::new(Mutex::new(Vec::new()));
        let (told, heard) = (ended.clone(), listeners.clone());
        let hooks = Hooks {
            on_end: Some(Box::new(move |profile| told.lock().unwrap().push(profile))),
            on_listener: Some(Box::new(move |listener| heard.lock().unwrap().push(listener))),
            ..Hooks::default()
        };
        let server = SpeechServer::new(profile, options(&folder, model, profile, None), launch(SECOND), hooks);
        assert_eq!(server.health().state, State::Stopped);
        server.start().unwrap();
        assert_eq!(settled(&server), State::Ready, "{:?}", server.health());
        let url = server.health().base_url.unwrap();
        assert!(url.starts_with("http://127.0.0.1:"));
        let pid = server.pid().unwrap();
        // Only Linux can tell a running child from a reaped one here.
        assert!(cfg!(not(target_os = "linux")) || !gone(pid));
        server.stop();
        assert_eq!(server.health().base_url, None);
        assert!(server.close(SECOND));
        assert!(gone(pid));
        assert_eq!(server.health().state, State::Stopped);
        assert_eq!(*ended.lock().unwrap(), [profile]);
        // Only a speech server has a listener to watch, and its end is told too.
        let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
        let expected = if profile.recognizes() { vec![] } else { vec![Some((port, pid)), None] };
        assert_eq!(*listeners.lock().unwrap(), expected);
        assert_eq!(server.start().err(), Some(Code::SpeechServerSingleUse));
    }
}

// #1393: a switch that waits for a server says how far its start has come. The stage is there
// only while the server prepares: launching until its process runs, then loading.
#[test]
fn a_preparing_server_says_how_far_its_start_has_come() {
    let folder = Folder::new();
    let loading = server(Profile::Japanese, options(&folder, "wait", Profile::Japanese, None));
    assert_eq!(loading.health().stage, None);
    loading.start().unwrap();
    assert!(loading.health().stage.is_some(), "{:?}", loading.health());
    wait_for(|| loading.pid().is_some());
    assert_eq!((loading.health().state, loading.health().stage), (State::Preparing, Some(Stage::Loading)));
    loading.stop();
    assert_eq!(loading.health().stage, None);
    assert!(loading.close(SECOND));
    let ready = server(Profile::Japanese, options(&folder, "tts", Profile::Japanese, None));
    ready.start().unwrap();
    assert_eq!(settled(&ready), State::Ready);
    assert_eq!(ready.health().stage, None);
    assert!(ready.close(SECOND));
}

#[test]
fn a_stop_during_load_cannot_later_become_ready() {
    let folder = Folder::new();
    let server = server(Profile::Japanese, options(&folder, "wait", Profile::Japanese, None));
    server.start().unwrap();
    wait_for(|| server.pid().is_some());
    let pid = server.pid().unwrap();
    let began = Instant::now();
    server.stop();
    assert!(server.close(SECOND));
    assert!(began.elapsed() < SECOND);
    assert!(gone(pid));
    assert_eq!(server.health().state, State::Stopped);
    assert_eq!(server.start().err(), Some(Code::SpeechServerSingleUse));
}

#[test]
fn the_opt_in_standby_is_owned_and_ends_with_the_server() {
    let folder = Folder::new();
    let mut opts = options(&folder, "irodori", Profile::Japanese, None);
    opts.low_latency = true;
    let server = server(Profile::Japanese, opts);
    server.start().unwrap();
    wait_for(|| server.health().low_latency.is_some_and(|standby| standby.completed >= 2));
    assert_eq!(server.health().state, State::Ready);
    assert!(server.close(SECOND));
    assert_eq!(server.health().low_latency.unwrap().state, "stopped");
}

/// The file the stand-in writes when it holds a request to the model `name` without answering.
fn held(folder: &Folder, name: &str) -> PathBuf {
    folder.0.join(format!("{name}.gguf.held"))
}

/// #1342: a stop while a standby request waits for its answer ends that request at once. Its read
/// waits in slices and looks at the cancel between them, so it wakes on Windows too, where shutting
/// the socket down does not end a blocked read (#884). The standby then closes within the stop's
/// 1 s, and the stop is confirmed: not `speech_server_cleanup_unconfirmed`, which would keep the
/// server's Start button disabled until the app restarts.
#[test]
fn a_stop_while_a_standby_request_waits_is_confirmed_at_once() {
    let folder = Folder::new();
    let mut opts = options(&folder, "irodori_standby_hold", Profile::Japanese, None);
    opts.low_latency = true;
    let server = server(Profile::Japanese, opts);
    server.start().unwrap();
    wait_for(|| held(&folder, "irodori_standby_hold").exists());
    let health = server.health();
    let standby = health.low_latency.map(|standby| (standby.state, standby.completed));
    assert_eq!((health.state, standby), (State::Ready, Some(("ready", 2))));
    let pid = server.pid().unwrap();
    let began = Instant::now();
    server.stop();
    assert!(server.close(SECOND));
    let took = began.elapsed();
    let health = server.health();
    assert_eq!((health.state, health.error_code), (State::Stopped, None), "{health:?}");
    assert_eq!(health.low_latency.unwrap().state, "stopped");
    assert!(took < Duration::from_millis(900), "the stop took {took:?}");
    assert!(gone(pid));
}

/// #1342: a stop during the warm-up ends the warm-up's request at once. The stop waits for the
/// warm-up up to 1 s before it ends the server, so a read that did not wake made every such stop,
/// and the app's exit with it, a second longer.
#[test]
fn a_stop_during_the_warm_up_ends_its_request_at_once() {
    let folder = Folder::new();
    // A start long enough that the warm-up's own deadline (2 s before it) is far away.
    let opts = options(&folder, "warm_hold", Profile::Japanese, None);
    let server = SpeechServer::new(Profile::Japanese, opts, launch(Duration::from_secs(20)), Hooks::default());
    server.start().unwrap();
    wait_for(|| held(&folder, "warm_hold").exists());
    assert_eq!(server.health().state, State::Preparing);
    let pid = server.pid().unwrap();
    let began = Instant::now();
    server.stop();
    assert!(server.close(SECOND));
    let took = began.elapsed();
    let health = server.health();
    assert_eq!((health.state, health.error_code), (State::Stopped, None), "{health:?}");
    assert!(took < Duration::from_millis(900), "the stop took {took:?}");
    assert!(gone(pid));
}

/// A stand-in whose process is still reported there after its cleanup ended it while `held` is
/// true, as a process that is slow to end on a loaded Windows PC (#1786), looked for until `limit`
/// has passed. The stand-in itself ends at once.
fn slow_launch(held: &Arc<AtomicBool>, limit: Duration) -> Launch {
    let mut launch = launch(SECOND);
    launch.slow_end = Some(held.clone());
    launch.end_check_limit = limit;
    launch
}

/// A process held until the test lets it go.
fn held_process() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(true))
}

/// Far beyond any test: the check never gives up while a test looks at a held process.
const NEVER: Duration = Duration::from_secs(600);

/// The codes `hooks` tells the server failed with, in order.
fn failures() -> (Hooks, Arc<Mutex<Vec<Code>>>) {
    let failures = Arc::new(Mutex::new(Vec::new()));
    let told = failures.clone();
    (Hooks { on_failure: Some(Box::new(move |code| told.lock().unwrap().push(code))), ..Hooks::default() }, failures)
}

/// #1786: a stop whose process is still there after the stop's waits does not wait longer. The
/// server says Stopping while it looks for the process, and ends as Stopped once the process is
/// gone, within the check's limit: not `speech_server_cleanup_unconfirmed`, which would keep the
/// server's Start button disabled until the app restarts.
#[test]
fn a_stop_whose_process_is_slow_to_go_is_confirmed_later() {
    let folder = Folder::new();
    let process = held_process();
    let (hooks, failed) = failures();
    let opts = options(&folder, "tts", Profile::Japanese, None);
    let server = SpeechServer::new(Profile::Japanese, opts, slow_launch(&process, NEVER), hooks);
    server.start().unwrap();
    assert_eq!(settled(&server), State::Ready);
    let began = Instant::now();
    server.stop();
    // The stop's own waits end while the process is still there, and the stop does not wait for it.
    assert!(!server.close(SECOND), "the end was confirmed while the process was there");
    let took = began.elapsed();
    assert!(took < SECOND, "the stop waited {took:?}, its whole time limit, for the process");
    let health = server.health();
    assert_eq!((health.state, health.error_code, health.base_url.clone()), (State::Stopping, None, None), "{health:?}");
    process.store(false, Ordering::SeqCst);
    wait_for(|| server.health().state != State::Stopping);
    let health = server.health();
    assert_eq!((health.state, health.error_code), (State::Stopped, None), "{health:?}");
    assert!(server.close(Duration::ZERO));
    assert_eq!(*failed.lock().unwrap(), []);
}

/// #1786: a process still there when the check's limit has passed leaves the end unconfirmed, as
/// before: the server fails with `speech_server_cleanup_unconfirmed`, told once. It does not fail
/// before the limit has passed.
#[test]
fn a_process_still_there_at_the_checks_limit_leaves_the_end_unconfirmed() {
    let folder = Folder::new();
    let limit = Duration::from_millis(800);
    let (hooks, failed) = failures();
    let opts = options(&folder, "tts", Profile::Japanese, None);
    let server = SpeechServer::new(Profile::Japanese, opts, slow_launch(&held_process(), limit), hooks);
    server.start().unwrap();
    assert_eq!(settled(&server), State::Ready);
    let began = Instant::now();
    server.stop();
    assert!(!server.close(SECOND));
    wait_for(|| server.health().state != State::Stopping);
    let given_up = began.elapsed();
    let health = server.health();
    let unconfirmed = Some(Code::SpeechServerCleanupUnconfirmed);
    assert_eq!((health.state, health.error_code), (State::Failed, unconfirmed), "{health:?}");
    assert!(given_up >= limit, "the check gave up after {given_up:?}, before its limit");
    assert!(!server.close(Duration::ZERO));
    // The failure is told after the state shows it.
    wait_for(|| !failed.lock().unwrap().is_empty());
    assert_eq!(*failed.lock().unwrap(), [Code::SpeechServerCleanupUnconfirmed]);
}

/// #1786: while the end of a profile's last server is checked, a new start of the profile is
/// refused as busy, and it is taken once the process is gone.
#[test]
fn a_new_start_waits_until_the_last_process_is_found_gone() {
    let folder = Folder::new();
    let profile = Profile::Japanese;
    let process = held_process();
    let hub = SpeechServers::new(slow_launch(&process, NEVER), None);
    let opts = options(&folder, "tts", profile, None);
    let generation = |hub: &SpeechServers| hub.profile_state(profile).generation;
    hub.start(profile, opts.clone(), generation(&hub)).unwrap();
    wait_for(|| hub.profile_state(profile).health.state == State::Ready);
    let running = generation(&hub);
    assert!(hub.stop(profile, None, None));
    // The stop takes a generation, and the end of the run, after the stop's waits, another.
    wait_for(|| generation(&hub) == running + 2);
    assert_eq!(hub.profile_state(profile).health.state, State::Stopping);
    assert_eq!(hub.start(profile, opts.clone(), generation(&hub)).err(), Some(Code::SpeechServerBusy));
    process.store(false, Ordering::SeqCst);
    wait_for(|| hub.profile_state(profile).health.state == State::Stopped);
    hub.start(profile, opts, generation(&hub)).unwrap();
    wait_for(|| hub.profile_state(profile).health.state == State::Ready);
    assert!(hub.close(SECOND));
}

/// Decided on 2026-12-23: a profile says Stopped only once its last server has fully ended, its
/// owner's notice of the end included. A start before that is refused, so a user who saw Stopped
/// and pressed Start was told to wait.
#[test]
fn a_profile_says_stopped_only_once_a_new_start_is_taken() {
    let folder = Folder::new();
    let profile = Profile::Japanese;
    let (telling, held) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));
    let (told, hold) = (telling.clone(), held.clone());
    let on_end = move |_: Profile, _: u64| {
        told.store(true, Ordering::SeqCst);
        wait_for(|| !hold.load(Ordering::SeqCst));
    };
    let hub = SpeechServers::new(launch(SECOND), Some(Box::new(on_end)));
    let state = || hub.profile_state(profile);
    let opts = options(&folder, "tts", profile, None);
    hub.start(profile, opts.clone(), state().generation).unwrap();
    wait_for(|| state().health.state == State::Ready);
    assert!(hub.stop(profile, None, None));
    // The process is gone, and its owner is being told.
    wait_for(|| telling.load(Ordering::SeqCst));
    assert_eq!(state().health.state, State::Stopping);
    assert_eq!(hub.start(profile, opts.clone(), state().generation).err(), Some(Code::SpeechServerBusy));
    held.store(false, Ordering::SeqCst);
    wait_for(|| state().health.state == State::Stopped);
    hub.start(profile, opts, state().generation).unwrap();
    wait_for(|| state().health.state == State::Ready);
    assert!(hub.close(SECOND));
}

/// #1786: a start that fails while its process runs says its failure at once, as when the end is
/// confirmed; only the check of the end comes later, and a new start waits for it.
#[test]
fn a_failed_start_says_its_failure_while_the_end_of_its_process_is_checked() {
    let folder = Folder::new();
    let process = held_process();
    let (hooks, failed) = failures();
    let opts = options(&folder, "wrong", Profile::Japanese, None);
    let server = SpeechServer::new(Profile::Japanese, opts, slow_launch(&process, NEVER), hooks);
    server.start().unwrap();
    assert_eq!(settled(&server), State::Failed);
    assert_eq!(server.health().error_code, Some(Code::SpeechServerModelTasks));
    // The run has ended and told its failure; only its process is still looked for.
    wait_for(|| !failed.lock().unwrap().is_empty());
    assert!(!server.close(SECOND), "the end was confirmed while the process was there");
    process.store(false, Ordering::SeqCst);
    wait_for(|| server.close(Duration::ZERO));
    let health = server.health();
    assert_eq!((health.state, health.error_code), (State::Failed, Some(Code::SpeechServerModelTasks)), "{health:?}");
    assert_eq!(*failed.lock().unwrap(), [Code::SpeechServerModelTasks]);
}

/// Decided on 2026-12-23: a model that has no standby, or runs on the CPU, starts without one.
#[test]
fn the_opt_in_standby_stays_off_with_an_unsupported_or_cpu_model() {
    let folder = Folder::new();
    for name in ["tts", "irodori_cpu"] {
        let mut opts = options(&folder, name, Profile::Japanese, None);
        opts.low_latency = true;
        let server = server(Profile::Japanese, opts);
        server.start().unwrap();
        assert_eq!(settled(&server), State::Ready, "{name}: {:?}", server.health());
        assert_eq!(server.health().low_latency, None, "{name}");
        assert!(server.close(SECOND));
    }
}

#[test]
fn a_failed_start_is_bounded_and_does_not_publish_an_endpoint() {
    let folder = Folder::new();
    let cases = [
        ("wrong", Code::SpeechServerModelTasks),
        ("overflow", Code::SpeechServerProtocol),
        ("crash", Code::SpeechServerExited),
        ("badhealth", Code::SpeechServerReadiness),
        ("wait", Code::SpeechServerStartTimeout),
    ];
    for (mode, code) in cases {
        let failures = Arc::new(Mutex::new(Vec::new()));
        let told = failures.clone();
        let hooks =
            Hooks { on_failure: Some(Box::new(move |code| told.lock().unwrap().push(code))), ..Hooks::default() };
        let timeout = if mode == "wait" { Duration::from_millis(400) } else { SECOND };
        let server = SpeechServer::new(
            Profile::Japanese,
            options(&folder, mode, Profile::Japanese, None),
            launch(timeout),
            hooks,
        );
        server.start().unwrap();
        assert_eq!(settled(&server), State::Failed);
        assert_eq!(server.health().error_code, Some(code), "{mode}");
        assert_eq!(server.health().base_url, None);
        assert!(server.close(SECOND));
        assert!(server.pid().is_none_or(gone));
        assert_eq!(*failures.lock().unwrap(), [code]);
    }
}

#[test]
fn a_missing_executable_is_a_launch_failure_and_a_missing_bundle_is_named() {
    let folder = Folder::new();
    let opts = options(&folder, "tts", Profile::Japanese, None);
    let absent =
        SpeechServer::new(Profile::Japanese, opts.clone(), Launch::fixed(folder.0.join("absent")), Hooks::default());
    absent.start().unwrap();
    assert_eq!(settled(&absent), State::Failed);
    assert_eq!(absent.health().error_code, Some(Code::SpeechServerLaunchFailed));
    let unbundled =
        SpeechServer::new(Profile::Japanese, opts, Launch::bundled(folder.0.join("speechcpp")), Hooks::default());
    unbundled.start().unwrap();
    assert_eq!(settled(&unbundled), State::Failed);
    assert_eq!(unbundled.health().error_code, Some(Code::SpeechBundleMissingOrInvalid));
}

#[cfg(unix)]
#[test]
fn the_death_of_a_ready_server_invalidates_its_endpoint() {
    let folder = Folder::new();
    let ended = Arc::new(Mutex::new(Vec::new()));
    let told = ended.clone();
    let hooks = Hooks { on_end: Some(Box::new(move |profile| told.lock().unwrap().push(profile))), ..Hooks::default() };
    let server =
        SpeechServer::new(Profile::Japanese, options(&folder, "tts", Profile::Japanese, None), launch(SECOND), hooks);
    server.start().unwrap();
    assert_eq!(settled(&server), State::Ready);
    let killed = std::process::Command::new("kill").args(["-9", &server.pid().unwrap().to_string()]).status().unwrap();
    assert!(killed.success());
    wait_for(|| server.health().state == State::Failed);
    assert_eq!(server.health().error_code, Some(Code::SpeechServerExited));
    assert_eq!(server.health().base_url, None);
    wait_for(|| *ended.lock().unwrap() == [Profile::Japanese]);
    assert!(server.close(SECOND));
}

#[test]
fn an_engine_failure_is_named_without_what_the_engine_printed() {
    let folder = Folder::new();
    let cases = [
        ("device", Code::SpeechServerDeviceFailed),
        ("device_option", Code::SpeechServerDeviceFailed),
        ("oom", Code::SpeechServerOutOfMemory),
        ("oom_ansi", Code::SpeechServerOutOfMemory),
        ("oom_unterminated", Code::SpeechServerOutOfMemory),
    ];
    for (mode, code) in cases {
        let server = server(Profile::Asr, options(&folder, mode, Profile::Asr, None));
        server.start().unwrap();
        assert_eq!(settled(&server), State::Failed);
        let health = server.health();
        assert_eq!((health.base_url.clone(), health.error_code), (None, Some(code)), "{mode}");
        // The public state contains no model path or unfiltered output.
        assert!(!format!("{health:?}").contains("/private/"));
        assert!(server.close(SECOND));
    }
}

// #517: a model file speech.cpp cannot read is told apart from other exits, and the field that
// holds it is named, never its path.
#[test]
fn a_model_file_the_engine_cannot_read_is_named_by_its_field() {
    let folder = Folder::new();
    let place = folder.0.to_string_lossy().into_owned();
    let failed = |profile: Profile, options: StartOptions| {
        let server = server(profile, options);
        server.start().unwrap();
        assert_eq!(settled(&server), State::Failed);
        let health = server.health();
        assert!(!format!("{health:?}").contains(&place), "{health:?}");
        assert!(server.close(SECOND));
        (health.error_code, health.unreadable)
    };
    assert_eq!(failed(Profile::Asr, options(&folder, "unreadable", Profile::Asr, None)), (Some(Code::SpeechServerModelUnreadable), Some("model")));
    let mut cut = options(&folder, "asr", Profile::Asr, None);
    cut.vad_model = folder.gguf("vad_cut");
    assert_eq!(failed(Profile::Asr, cut), (Some(Code::SpeechServerModelUnreadable), Some("vad_model")));
    // Listening's own model is the `model` of its server's options.
    let listening = options(&folder, "unreadable", Profile::AsrListening, None);
    assert_eq!(failed(Profile::AsrListening, listening), (Some(Code::SpeechServerModelUnreadable), Some("model")));
    // Another exit names no file.
    assert_eq!(failed(Profile::Asr, options(&folder, "crash", Profile::Asr, None)), (Some(Code::SpeechServerExited), None));
    // #2006: a file a later speech.cpp reads, or of a kind this one does not run, is not damaged.
    // It has a code of its own, and names no file, so that no download is marked for it.
    assert_eq!(failed(Profile::Asr, options(&folder, "too_new", Profile::Asr, None)), (Some(Code::SpeechServerModelTooNew), None));
    assert_eq!(failed(Profile::Japanese, options(&folder, "unsupported", Profile::Japanese, None)), (Some(Code::SpeechServerModelUnsupported), None));
}

// #517: the hub hands the owner the file of the failed run's own options, and of that run only.
#[test]
fn the_hub_gives_the_failed_runs_file_and_no_other_runs() {
    let folder = Folder::new();
    let hub = SpeechServers::new(launch(SECOND), None);
    let damaged = options(&folder, "unreadable", Profile::Asr, None);
    let path = damaged.model.clone();
    hub.start(Profile::Asr, damaged, hub.profile_state(Profile::Asr).generation).unwrap();
    let run = hub.current_run(Profile::Asr).unwrap();
    wait_for(|| hub.profile_state(Profile::Asr).health.state == State::Failed);
    assert_eq!(hub.unreadable_file(Profile::Asr, run), Some(path));
    assert_eq!(hub.unreadable_file(Profile::Asr, run + 1), None, "another run");
    assert_eq!(hub.unreadable_file(Profile::Japanese, run), None, "another profile");
    // A newer run with other files: the failed run's file is no longer the profile's.
    // The failed run's end is told after its state shows it: start again once the hub takes it.
    let crash = options(&folder, "crash", Profile::Asr, None);
    wait_for(|| hub.start(Profile::Asr, crash.clone(), hub.profile_state(Profile::Asr).generation).is_ok());
    wait_for(|| hub.current_run(Profile::Asr) != Some(run) && hub.profile_state(Profile::Asr).health.state == State::Failed);
    assert_eq!(hub.unreadable_file(Profile::Asr, run), None);
    assert_eq!(hub.unreadable_file(Profile::Asr, hub.current_run(Profile::Asr).unwrap()), None, "it did not fail so");
    assert!(hub.close(SECOND));
}

#[test]
fn stop_all_waits_for_the_owned_child_and_allows_a_new_start() {
    let folder = Folder::new();
    let hub = SpeechServers::new(launch(SECOND), None);
    let profile = Profile::Japanese;
    for _ in 0..2 {
        hub.start(profile, options(&folder, "tts", profile, None), hub.profile_state(profile).generation).unwrap();
        wait_for(|| hub.profile_state(profile).health.state == State::Ready);
        let limit = hub.next_owner();
        assert!(hub.stop_before(limit - 1, SECOND, || true, |_, _| panic!()));
        assert!(hub.binding(profile).is_ok());
        assert!(!hub.stop_before(limit, SECOND, || false, |_, _| panic!()));
        assert!(hub.binding(profile).is_ok());
        assert!(hub.stop_before(limit, SECOND, || true, |_, _| {}));
        assert_eq!(hub.profile_state(profile).health.state, State::Stopped);
        assert_eq!(hub.binding(profile).err(), Some(Code::SpeechServerNotReady));
    }
}

#[test]
fn the_hub_rejects_a_stale_start_and_never_reuses_a_stopped_endpoint() {
    let folder = Folder::new();
    let ends = Arc::new(Mutex::new(Vec::new()));
    let told = ends.clone();
    let hub = SpeechServers::new(
        launch(SECOND),
        Some(Box::new(move |profile, run| told.lock().unwrap().push((profile, run)))),
    );
    let opts = options(&folder, "tts", Profile::Japanese, None);
    let generation = |hub: &SpeechServers| hub.state()[0].1.generation;
    let state = |hub: &SpeechServers| hub.state()[0].1.health.state;

    let before = generation(&hub);
    assert!(hub.stop(Profile::Japanese, None, None));
    assert_eq!(hub.start(Profile::Japanese, opts.clone(), before).err(), Some(Code::SpeechServerStaleStart));
    assert_eq!(hub.binding(Profile::Japanese).err(), Some(Code::SpeechServerNotReady));
    hub.start(Profile::Japanese, opts.clone(), generation(&hub)).unwrap();
    wait_for(|| state(&hub) == State::Ready);
    let first = hub.binding(Profile::Japanese).unwrap();
    assert!(first.starts_with("http://127.0.0.1:"));
    assert_eq!(hub.start(Profile::Japanese, opts.clone(), generation(&hub)).err(), Some(Code::SpeechServerBusy));

    // A Stop that names an older generation is refused; the current one stops the run it names.
    let running = generation(&hub);
    let run = hub.current_run(Profile::Japanese);
    assert!(!hub.stop(Profile::Japanese, Some(running - 1), None));
    let stopped = Mutex::new(None);
    assert!(hub.stop(
        Profile::Japanese,
        Some(running),
        Some(&|profile, run| *stopped.lock().unwrap() = Some((profile, run)))
    ));
    assert_eq!(*stopped.lock().unwrap(), Some((Profile::Japanese, run)));
    assert_eq!(hub.binding(Profile::Japanese).err(), Some(Code::SpeechServerNotReady));
    wait_for(|| state(&hub) == State::Stopped);

    // A restart is a new server on a new run.
    wait_for(|| hub.start(Profile::Japanese, opts.clone(), generation(&hub)).is_ok());
    wait_for(|| state(&hub) == State::Ready);
    assert_ne!(hub.current_run(Profile::Japanese), run);
    assert!(hub.close(SECOND));
    assert_eq!(hub.start(Profile::Japanese, opts, generation(&hub)).err(), Some(Code::SpeechServerClosed));
    assert_eq!(hub.binding(Profile::Japanese).err(), Some(Code::SpeechServerNotReady));
    // A server the user stopped tells its end once; a closed hub's server ends without a second notice.
    assert_eq!(ends.lock().unwrap().iter().filter(|(_, ended)| Some(*ended) == run).count(), 1);
}

fn haas_pair(folder: &Folder, free: u64, mode: &str) -> SpeechServers {
    haas_with_launch(folder, free, mode, |_| {})
}

/// Puts the stand-in at `to`: a hard link on Unix, never a copy, as `tests/builds.rs` explains.
/// A file a run that was killed left at `to` is replaced, as a copy replaces it.
fn place(to: &Path) {
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(to);
        std::fs::hard_link(FAKE, to).unwrap();
    }
    #[cfg(not(unix))]
    std::fs::copy(FAKE, to).unwrap();
}

fn haas_with_launch(folder: &Folder, free: u64, mode: &str, configure: impl FnOnce(&mut Launch)) -> SpeechServers {
    haas_with_end(folder, free, mode, configure, |_, _| {})
}

fn haas_with_end(
    folder: &Folder,
    free: u64,
    mode: &str,
    configure: impl FnOnce(&mut Launch),
    on_end: impl Fn(Profile, u64) + Send + Sync + 'static,
) -> SpeechServers {
    let binary = folder.0.join(format!("speech{}", std::env::consts::EXE_SUFFIX));
    place(&binary);
    let gpu = json!({"name":"Vulkan0","kind":"gpu","description":"test","memory_total":8_u64<<30,"memory_free":free});
    std::fs::write(folder.0.join("devices.json"), json!({"devices":[gpu]}).to_string()).unwrap();
    let mut launch = Launch::fixed(binary);
    configure(&mut launch);
    let servers = SpeechServers::new(launch, Some(Box::new(on_end)));
    servers.start(Profile::Asr, options(folder, mode, Profile::Asr, Some("diarization")), 0).unwrap();
    wait_for(|| servers.binding(Profile::Asr).is_ok());
    servers
}

#[test]
fn preview_owns_only_its_child_and_releases_it_without_stopping_listening() {
    let folder = Folder::new();
    let servers = haas_pair(&folder, 7_u64 << 30, "haas");
    let shared = servers.binding(Profile::Asr).unwrap();
    assert!(servers.start_preview(0).is_err(), "stale run");
    let preview = servers.start_preview(1).unwrap();
    wait_for(|| preview.health().state == State::Ready);
    assert_ne!(preview.health().base_url.as_deref(), Some(shared.as_str()));
    assert!(servers.start_preview(1).is_err());
    let args = |name| std::fs::read_to_string(folder.0.join(name)).unwrap();
    assert!(!args("regular.args").contains("--asr."));
    assert!(args("regular.args").contains("diarization.gguf"));
    let stream = args("preview.args");
    assert!(!stream.contains("diarization.gguf"));
    assert!(stream.contains("--asr.chunk-size-ms 160"));
    assert!(!stream.contains("--asr.right-context-ms"));
    assert!(stream.contains("--device Vulkan0"));
    let pid = preview.pid().unwrap();
    assert!(preview.close(SECOND));
    assert!(gone(pid));
    assert_eq!(servers.binding(Profile::Asr).unwrap(), shared);
    let next = servers.start_preview(1).unwrap();
    wait_for(|| next.health().state == State::Ready);
    let pid = next.pid().unwrap();
    drop(preview);
    assert_eq!(next.health().state, State::Ready);
    assert!(servers.close(SECOND));
    assert!(gone(pid));
    assert!(next.health().base_url.is_none());
}

#[test]
fn preview_reports_only_the_memory_check_that_prevented_start() {
    use astarot_speech_server::server::PreviewMemoryRefusal::{Insufficient, Unavailable};
    let minimum = 13_u64 << 29;
    for (free, reason) in [(json!(null), Some(Unavailable)), (json!(minimum - 1), Some(Insufficient)), (json!(minimum), None)] {
        let folder = Folder::new();
        let servers = haas_pair(&folder, 7_u64 << 30, "haas");
        let gpu = json!({"name":"Vulkan0","kind":"gpu","description":"test","memory_total":8_u64<<30,"memory_free":free});
        std::fs::write(folder.0.join("devices.json"), json!({"devices":[gpu]}).to_string()).unwrap();
        let preview = servers.start_preview(1).unwrap();
        wait_for(|| preview.health().state != State::Preparing);
        assert_eq!(preview.health().state, if reason.is_some() { State::Failed } else { State::Ready });
        assert_eq!(preview.memory_refusal(), reason);
        assert!(servers.binding(Profile::Asr).is_ok());
        assert!(servers.close(SECOND));
    }
}

#[test]
fn preview_refusals_leave_the_ordinary_server_ready() {
    // 6 GiB sits between the old 5 GiB line and the measured 6.5 GiB one, so it covers
    // the machines that used to start a preview and now keep the ordinary partials.
    for (mode, gib, launched) in
        [("haas", 2, false), ("haas", 6, false), ("haas_mismatch", 7, true), ("haas_fail", 7, true)]
    {
        let folder = Folder::new();
        let servers = haas_pair(&folder, gib << 30, mode);
        let preview = servers.start_preview(1).unwrap();
        wait_for(|| preview.health().state == State::Failed);
        assert!(preview.health().base_url.is_none());
        assert_eq!(folder.0.join("preview.args").exists(), launched);
        assert_eq!(preview.memory_refusal().is_none(), launched);
        assert!(preview.close(SECOND));
        assert!(servers.binding(Profile::Asr).is_ok());
        assert!(servers.close(SECOND));
    }
}

#[test]
fn preview_is_reaped_on_drop_and_stop_all_covers_a_pending_start() {
    let folder = Folder::new();
    let servers = haas_pair(&folder, 7_u64 << 30, "haas");
    let preview = servers.start_preview(1).unwrap();
    wait_for(|| preview.health().state == State::Ready);
    let pid = preview.pid().unwrap();
    drop(preview);
    wait_for(|| gone(pid));
    assert!(servers.binding(Profile::Asr).is_ok());
    assert!(servers.close(SECOND));
    let other = Folder::new();
    let servers = haas_pair(&other, 7_u64 << 30, "haas");
    let preview = servers.start_preview(1).unwrap();
    assert!(servers.stop_before(servers.next_owner(), SECOND, || true, |_, _| {}));
    assert!(preview.health().base_url.is_none());
    assert!(preview.pid().is_none_or(gone));
    assert!(servers.start_preview(1).is_err());
    assert!(servers.close(SECOND));
}

#[cfg(unix)]
#[test]
fn a_crashed_preview_cannot_end_or_replace_either_recognizer() {
    let folder = Folder::new();
    let servers = haas_pair(&folder, 7_u64 << 30, "haas");
    let listening = Profile::AsrListening;
    servers.start(listening, options(&folder, "asr", listening, None), 0).unwrap();
    wait_for(|| servers.binding(listening).is_ok());
    let normal = servers.binding(Profile::Asr).unwrap();
    let separate = servers.binding(listening).unwrap();
    let preview = servers.start_preview(1).unwrap();
    wait_for(|| preview.health().state == State::Ready);
    let pid = preview.pid().unwrap();
    assert!(std::process::Command::new("kill").args(["-9", &pid.to_string()]).status().unwrap().success());
    wait_for(|| preview.health().state == State::Failed);
    assert!(preview.close(SECOND));
    assert!(gone(pid));
    assert_eq!(servers.binding(Profile::Asr).unwrap(), normal);
    assert_eq!(servers.binding(listening).unwrap(), separate);
    let next = servers.start_preview(1).unwrap();
    wait_for(|| next.health().state == State::Ready);
    assert!(servers.stop(Profile::Asr, Some(1), None));
    wait_for(|| next.health().state == State::Stopped);
    assert!(next.close(SECOND));
    assert_eq!(servers.binding(listening).unwrap(), separate);
    assert!(servers.close(SECOND));
}

#[test]
fn a_timed_out_preview_is_rechecked_before_stop_all_or_restart_can_succeed() {
    check_preview_recovery(true);
}

#[test]
fn restarting_asr_rechecks_a_timed_out_preview_without_another_stop() {
    check_preview_recovery(false);
}

fn check_preview_recovery(retry_stop: bool) {
    let folder = Folder::new();
    let held = held_process();
    let servers = haas_with_launch(&folder, 7_u64 << 30, "haas", |launch| {
        launch.slow_preview_end = Some(held.clone());
        launch.end_check_limit = Duration::ZERO;
    });
    let profile = Profile::Asr;
    let preview = servers.start_preview(1).unwrap();
    wait_for(|| preview.health().state == State::Ready);
    let pid = preview.pid().unwrap();
    preview.stop();
    wait_for(|| preview.health().error_code == Some(Code::SpeechServerCleanupUnconfirmed));
    assert!(!preview.close(SECOND));
    assert_eq!(servers.start_preview(1).err(), Some(Code::SpeechServerBusy));
    let limit = servers.next_owner();
    let stop_all = || servers.stop_before(limit, SECOND, || true, |_, _| {});
    let opts = options(&folder, "haas", profile, None);
    let restart = || servers.start(profile, opts.clone(), servers.profile_state(profile).generation);
    assert!(!stop_all());
    assert_eq!(servers.profile_state(profile).health.state, State::Stopped);
    assert!(!stop_all());
    assert_eq!(restart().err(), Some(Code::SpeechServerBusy));
    drop(preview);
    held.store(false, Ordering::SeqCst);
    if retry_stop {
        assert!(stop_all(), "the parent must be able to confirm the same preview is gone");
    }
    restart().unwrap();
    assert!(gone(pid));
    wait_for(|| servers.binding(profile).is_ok());
    assert!(stop_all(), "the old stop must not reach the replacement");
    assert!(servers.binding(profile).is_ok());
    assert!(servers.close(SECOND));
}

/// Decided on 2026-12-23: a recognizer says Stopped only once its preview has ended too. A start
/// before that is refused, so a user who saw Stopped and pressed Start was told to wait.
#[test]
fn a_recognizer_says_stopped_only_once_its_preview_has_ended() {
    // `haas_mismatch`: the preview has already failed by itself, and its process is still there.
    for (mode, before) in [("haas", State::Ready), ("haas_mismatch", State::Failed)] {
        let folder = Folder::new();
        let process = held_process();
        let servers = haas_with_launch(&folder, 7_u64 << 30, mode, |launch| {
            launch.slow_preview_end = Some(process.clone());
            launch.end_check_limit = NEVER;
        });
        let profile = Profile::Asr;
        let state = || servers.profile_state(profile);
        let opts = options(&folder, "haas", profile, None);
        let preview = servers.start_preview(1).unwrap();
        wait_for(|| preview.health().state == before);
        // It waits for the recognizer's own end, and says no because of the preview's process.
        assert!(!servers.stop_before(servers.next_owner(), SECOND, || true, |_, _| {}));
        assert_eq!(state().health.state, State::Stopping, "{mode}");
        assert_eq!(servers.start(profile, opts.clone(), state().generation).err(), Some(Code::SpeechServerBusy));
        process.store(false, Ordering::SeqCst);
        wait_for(|| state().health.state == State::Stopped);
        servers.start(profile, opts.clone(), state().generation).unwrap();
        wait_for(|| servers.binding(profile).is_ok());
        // The same with nothing held: the preview ends a little after its recognizer.
        let preview = servers.start_preview(servers.current_run(profile).unwrap()).unwrap();
        wait_for(|| preview.health().state != State::Preparing);
        assert!(servers.stop(profile, None, None));
        wait_for(|| state().health.state == State::Stopped);
        servers.start(profile, opts, state().generation).unwrap();
        assert!(servers.close(SECOND));
    }
}

#[test]
fn a_recognizer_says_its_failure_while_its_preview_still_ends() {
    let folder = Folder::new();
    let process = held_process();
    let configure = |launch: &mut Launch| {
        launch.slow_preview_end = Some(process.clone());
        launch.end_check_limit = NEVER;
    };
    let servers = haas_with_end(&folder, 7_u64 << 30, "haas", configure, |_, _| panic!("the notice of the end fails"));
    let preview = servers.start_preview(1).unwrap();
    wait_for(|| preview.health().state == State::Ready);
    assert!(servers.stop(Profile::Asr, None, None));
    wait_for(|| servers.profile_state(Profile::Asr).health.state == State::Failed);
    assert_eq!(servers.profile_state(Profile::Asr).health.error_code, Some(Code::SpeechServerNotificationFailed));
    assert_eq!(preview.health().state, State::Stopping);
    process.store(false, Ordering::SeqCst);
    wait_for(|| preview.health().state == State::Stopped);
}

fn blocked_preview_query(folder: &Folder, servers: &SpeechServers) -> (astarot_speech_server::server::PreviewServer, u32) {
    let hold = folder.0.join("hold-devices");
    std::fs::write(&hold, "").unwrap();
    let preview = servers.start_preview(1).unwrap();
    let query_pid = || std::fs::read_to_string(folder.0.join("devices.pid")).ok()?.parse::<u32>().ok();
    wait_for(|| query_pid().is_some());
    let pid = query_pid().unwrap();
    assert!(preview.pid().is_none());
    (preview, pid)
}

#[test]
fn stop_all_cancels_a_blocked_preview_device_query_before_restarting_asr() {
    let folder = Folder::new();
    let servers = haas_pair(&folder, 7_u64 << 30, "haas");
    let (preview, pid) = blocked_preview_query(&folder, &servers);
    let stopped = servers.stop_before(servers.next_owner(), SECOND, || true, |_, _| {});
    let reaped = gone(pid);
    let profile = Profile::Asr;
    let restarted = servers.start(profile, options(&folder, "haas", profile, None), servers.profile_state(profile).generation);
    std::fs::remove_file(folder.0.join("hold-devices")).unwrap();
    assert!(stopped, "the held devices command blocked stop all, restart error: {:?}", restarted.err());
    assert!(reaped, "stop all returned before reaping the devices command");
    assert!(preview.close(Duration::ZERO));
    assert!(preview.pid().is_none());
    assert!(!folder.0.join("preview.args").exists());
    restarted.unwrap();
    wait_for(|| servers.binding(profile).is_ok());
    assert!(servers.close(SECOND));
}

#[test]
fn a_cancelled_query_still_needs_confirmed_cleanup_even_without_a_serve_pid() {
    let folder = Folder::new();
    let held = held_process();
    let servers = haas_with_launch(&folder, 7_u64 << 30, "haas", |launch| {
        launch.slow_preview_end = Some(held.clone());
        launch.end_check_limit = Duration::ZERO;
    });
    let (preview, pid) = blocked_preview_query(&folder, &servers);
    let limit = servers.next_owner();
    let stop_all = || servers.stop_before(limit, SECOND, || true, |_, _| {});
    assert!(!stop_all());
    wait_for(|| preview.health().error_code == Some(Code::SpeechServerCleanupUnconfirmed));
    assert!(preview.pid().is_none());
    drop(preview);
    let profile = Profile::Asr;
    let opts = options(&folder, "haas", profile, None);
    let restart = || servers.start(profile, opts.clone(), servers.profile_state(profile).generation);
    assert_eq!(restart().err(), Some(Code::SpeechServerBusy));
    assert!(!stop_all());
    held.store(false, Ordering::SeqCst);
    assert!(stop_all());
    assert!(gone(pid));
    assert!(!folder.0.join("preview.args").exists());
    restart().unwrap();
    wait_for(|| servers.binding(profile).is_ok());
    assert!(servers.close(SECOND));
}
