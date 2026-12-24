//! A backend driven the way the UI drives it: request lines in, answer and notification lines
//! out, with the settings in a temporary folder.
#![allow(dead_code)]

pub mod fake_asr;
pub mod fake_audio;
pub mod fake_capture;
pub mod fake_osc;
pub mod fake_tts;
pub mod fake_voice;
pub mod net;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use astarot_core::config::{Environment, Platform, SaveOutcome};
use astarot_core::controller::Services;
use astarot_core::protocol::{request_line, request_line_with_id};
use astarot_core::{Backend, Options, Sink};

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const VERSION: &str = "0.4.0";

#[derive(Default)]
struct Seen {
    lines: Vec<Value>,
    exit: Option<i32>,
}

pub struct Ui {
    pub backend: Backend,
    seen: Arc<(Mutex<Seen>, Condvar)>,
    next_request_id: AtomicU64,
    pub dir: PathBuf,
    _temp: Option<tempfile::TempDir>,
}

pub struct Setup {
    pub saved: Option<Value>,
    pub raw: Option<String>,
    pub services: Services,
    pub grace: Duration,
    /// The start-up's deadline; none unless a test is about it.
    pub startup_limit: Option<Duration>,
    pub platform: Platform,
    pub dir: Option<PathBuf>,
    /// Write process.log after what an earlier run left there (a run started again).
    pub continue_logs: bool,
    /// Who hears each change the windows can see (`ui_snapshot`, #1352), and the generation the
    /// run starts after.
    pub ui_observer: Option<astarot_core::ui_snapshot::Observer>,
    pub first_generation: u64,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            saved: None,
            raw: None,
            // The OSC link without mDNS: no test joins UDP 5353 on every interface. The
            // translation providers never leave this PC: a saved key is not sent anywhere. No
            // audio device is listed or watched. No VR runtime: a SteamVR that does not run.
            services: Services::default().with(|s| {
                s.adapters.osc = fake_osc::factory(false).0;
                s.translation.transport = astarot_translation::http::loopback_only();
                s.transcription.transport = astarot_translation::http::loopback_only();
                s.translation.endpoints = astarot_translation::providers::Endpoints::all_at("http://provider.invalid");
                s.audio = fake_audio::FakeAudio::new().platform();
                s.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
                s.vr.steamvr_poll = Duration::from_millis(20);
                // No real microphone or speaker, and no recognition service beyond this PC.
                s.transcription.capture = fake_capture::FakeCapture::new().factory();
                s.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at("http://provider.invalid");
                // No speech output, microphone, gate or worker runtime of the PC.
                s.voice = fake_voice::FakeVoice::new().platform();
                // The app's key store over `secrets.json`, with a stand-in for the OS store that
                // lives as long as the test process: keys survive a restart in the same folder,
                // and the PC's own credentials are never touched.
                s.secret_store = shared_vault().system_source();
                // The PC's memory sizes are not read: safe mode draws no limit and holds nothing.
                s.machine_memory = Arc::new(astarot_core::controller::resource_budget::Machine::default);
            }),
            grace: Duration::from_secs(5),
            startup_limit: None,
            platform: Platform::current(),
            dir: None,
            continue_logs: false,
            ui_observer: None,
            first_generation: 0,
        }
    }
}

/// Reads the system's subtitle fonts once in this test process, before a test that draws the VR
/// logs starts its core (#861). Each core still loads the fonts itself, now from the file cache.
/// The first read on a Windows runner took 2 to 3 s (the font names, then the Japanese and Latin
/// faces); in a test that waits for pictures, it was time the test did not mean to measure.
pub fn warm_system_fonts() {
    static WARM: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    WARM.get_or_init(|| {
        let library = astarot_core::vr_overlay::fonts::FontLibrary::new(Vec::new());
        let _ = library.faces("Default");
        let _ = library.faces("Latin");
    });
}

/// The stand-in OS key store of this test process. Each settings folder has its own id in it.
pub fn shared_vault() -> Arc<astarot_core::config::secrets::MemoryStore> {
    static VAULT: std::sync::OnceLock<Arc<astarot_core::config::secrets::MemoryStore>> = std::sync::OnceLock::new();
    Arc::clone(VAULT.get_or_init(astarot_core::config::secrets::MemoryStore::new))
}

pub fn environment(dir: &Path, platform: Platform) -> Environment {
    Environment {
        version: VERSION.into(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".into()),
    }
}

impl Ui {
    pub fn start() -> Ui {
        Self::with(Setup::default())
    }

    pub fn with(setup: Setup) -> Ui {
        let (temp, dir) = match setup.dir {
            Some(dir) => (None, dir),
            None => {
                let temp = tempfile::tempdir().unwrap();
                let dir = temp.path().to_path_buf();
                (Some(temp), dir)
            }
        };
        if let Some(saved) = &setup.saved {
            std::fs::write(dir.join("config.json"), serde_json::to_string_pretty(saved).unwrap()).unwrap();
        }
        if let Some(raw) = &setup.raw {
            std::fs::write(dir.join("config.json"), raw).unwrap();
        }
        let seen = Arc::new((Mutex::new(Seen::default()), Condvar::new()));
        let lines = Arc::clone(&seen);
        let exits = Arc::clone(&seen);
        let sink = Sink {
            line: Arc::new(move |line| {
                let value: Value = serde_json::from_str(&line).expect("every line is JSON");
                lines.0.lock().unwrap().lines.push(value);
                lines.1.notify_all();
            }),
            exit: Arc::new(move |code| {
                exits.0.lock().unwrap().exit = Some(code);
                exits.1.notify_all();
            }),
        };
        let mut options = Options::new(environment(&dir, setup.platform));
        options.grace = setup.grace;
        options.startup_limit = setup.startup_limit;
        options.continue_logs = setup.continue_logs;
        options.services = setup.services;
        options.ui_observer = setup.ui_observer;
        options.first_generation = setup.first_generation;
        let backend = Backend::start(options, sink);
        Ui { backend, seen, next_request_id: AtomicU64::new(1), dir, _temp: temp }
    }

    pub fn send(&self, endpoint: &str, data: Option<Value>) -> usize {
        let mark = self.seen.0.lock().unwrap().lines.len();
        self.backend.write_line(&request_line(endpoint, data.as_ref()));
        mark
    }

    /// Sends a request with a monotonic `request_id`, returning the log mark and id so
    /// [`Ui::wait_reply`] matches only its direct answer and skips unsolicited pushes (#2468).
    pub fn send_request(&self, endpoint: &str, data: Option<Value>) -> (usize, String) {
        let id = format!("test-req-{}", self.next_request_id.fetch_add(1, Ordering::Relaxed));
        let mark = self.seen.0.lock().unwrap().lines.len();
        self.backend.write_line(&request_line_with_id(endpoint, data.as_ref(), &id));
        (mark, id)
    }

    pub fn send_raw(&self, line: &str) -> usize {
        let mark = self.seen.0.lock().unwrap().lines.len();
        self.backend.write_line(line);
        mark
    }

    /// The first line after `from` that matches.
    pub fn wait_from(&self, from: usize, what: &str, matches: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        let (lock, cond) = &*self.seen;
        let mut seen = lock.lock().unwrap();
        loop {
            if let Some(found) = seen.lines.iter().skip(from).find(|l| matches(l)) {
                return found.clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "no {what} within {TIMEOUT:?}; lines: {:#?}", seen.lines);
            seen = cond.wait_timeout(seen, left).unwrap().0;
        }
    }

    pub fn wait_endpoint(&self, from: usize, endpoint: &str) -> Value {
        self.wait_from(from, endpoint, |l| l["endpoint"] == endpoint)
    }

    /// Waits for the direct reply to a request sent with [`Ui::send_request`].
    pub fn wait_reply(&self, from: usize, endpoint: &str, request_id: &str) -> Value {
        self.wait_from(from, &format!("{endpoint} ({request_id})"), |l| {
            l["endpoint"] == endpoint && l["request_id"] == request_id
        })
    }

    /// Sends a request and returns its direct answer, matched by `request_id`.
    pub fn request(&self, endpoint: &str, data: Option<Value>) -> Value {
        let (mark, id) = self.send_request(endpoint, data);
        self.wait_reply(mark, endpoint, &id)
    }

    /// The result of a request that must succeed.
    pub fn ok(&self, endpoint: &str, data: Option<Value>) -> Value {
        let answer = self.request(endpoint, data);
        assert_eq!(answer["status"], 200, "{endpoint}: {answer}");
        answer["result"].clone()
    }

    pub fn ready(&self) -> Value {
        self.wait_endpoint(0, "/run/initialization_complete")["result"].clone()
    }

    pub fn lines(&self) -> Vec<Value> {
        self.seen.0.lock().unwrap().lines.clone()
    }

    /// Lines after `from` on an endpoint, in order.
    pub fn on(&self, from: usize, endpoint: &str) -> Vec<Value> {
        self.lines().into_iter().skip(from).filter(|l| l["endpoint"] == endpoint).collect()
    }

    pub fn wait_exit(&self, timeout: Duration) -> Option<i32> {
        let deadline = Instant::now() + timeout;
        let (lock, cond) = &*self.seen;
        let mut seen = lock.lock().unwrap();
        while seen.exit.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            seen = cond.wait_timeout(seen, left).unwrap().0;
        }
        seen.exit
    }

    pub fn saved(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join("config.json")).unwrap()).unwrap()
    }

    /// [`Ui::saved`] without waiting for the delayed save, for a test that is not about when the
    /// core saves. Most settings are saved 2 s after the last change, and waits of 5 s for that
    /// save ran out in CI (#1073). If the core counts any change as unsaved, this saves now, and
    /// otherwise it only reads. `a_change_is_saved_two_seconds_after_the_last_one`
    /// (`lifecycle.rs`) checks that the delayed save comes.
    pub fn saved_changes(&self) -> Value {
        let config = self.backend.core().config();
        if config.holds_unsaved_change() {
            assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        }
        self.saved()
    }

    /// Waits until the log has written every line it was handed so far. It writes on a thread of
    /// its own (#1797), so a file read right after an answer may not hold the answer's line yet.
    pub fn flush_log(&self) {
        assert!(self.backend.core().log().flush(TIMEOUT), "the log did not write its lines in time");
    }

    /// One saved API key, from the key store (`config.json` holds none): `null` if none is kept.
    pub fn kept_key(&self, map: &str, provider: &str) -> Value {
        assert!(self.saved().get(map).is_none(), "{map} is not written to config.json");
        let store = self.backend.core().config().secret_store();
        store.read(&format!("{map}/{provider}")).expect("the store answers").map_or(Value::Null, Value::String)
    }

    /// The saved API keys of a map, from the key store: only the providers that have one.
    pub fn kept_keys(&self, map: &str) -> Value {
        let providers = self.backend.core().config().get(map);
        let kept = providers
            .as_object()
            .expect("a map of keys")
            .keys()
            .filter_map(|provider| match self.kept_key(map, provider) {
                Value::Null => None,
                key => Some((provider.clone(), key)),
            })
            .collect();
        Value::Object(kept)
    }

    /// Stops the run (`Backend::kill`), waits until it has told its end, and then waits for the
    /// core's own stop (`Core::shutdown`: the device monitor, the servers, the last save of the
    /// settings and the rest), which runs on a thread of its own (`Backend::kill_and_wait`). Only
    /// then does the settings folder go with `self`: a save still running wrote into a folder
    /// already removed and told `/run/config_save_failed` after the end (#1073). A stop that takes
    /// longer than [`TIMEOUT`] is not waited for further, and a run started next on the same
    /// stand-ins may then meet what it has not stopped yet.
    pub fn stop(self) -> Option<i32> {
        self.backend.kill();
        let code = self.wait_exit(TIMEOUT);
        self.backend.kill_and_wait(TIMEOUT);
        code
    }
}

/// The files under `dir` that hold any of `texts`, as written or escaped as JSON escapes them.
pub fn files_holding(dir: &Path, texts: &[&str]) -> Vec<PathBuf> {
    let escaped = |text: &str| -> String {
        text.chars().map(|c| if c.is_ascii() { c.to_string() } else { format!("\\u{:04x}", u32::from(c)) }).collect()
    };
    let forms: Vec<String> = texts.iter().flat_map(|&text| [text.to_owned(), escaped(text)]).collect();
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    // A file or folder gone by the time it is read holds nothing. Any other error leaves it
    // unread, and then the test cannot say the conversation is not there.
    let gone = |error: &std::io::Error| error.kind() == std::io::ErrorKind::NotFound;
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if gone(&error) => continue,
            Err(error) => panic!("cannot read {}: {error}", folder.display()),
        };
        for entry in entries {
            let path = entry.unwrap_or_else(|error| panic!("cannot read an entry of {}: {error}", folder.display())).path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) if gone(&error) => continue,
                Err(error) => panic!("cannot read {}: {error}", path.display()),
            };
            let text = String::from_utf8_lossy(&bytes).to_lowercase();
            if forms.iter().any(|form| text.contains(form.as_str())) {
                found.push(path);
            }
        }
    }
    found
}

pub fn error_code(answer: &Value) -> &str {
    answer["result"]["error_code"].as_str().unwrap_or_default()
}

pub fn languages(language: &str, country: &str) -> Value {
    json!({ "language": language, "country": country, "enable": true })
}

/// A runtime folder the fake RVC worker (`fake_voice`) accepts, a model, and the options of an RVC
/// start. The model's text says how the worker behaves (`convert`, `cpu`, `silence`, ...). It is
/// here rather than in `fake_voice.rs`, which the browser's core host includes and which has no
/// `tempfile` there (native/browser-core-bridge/src/services.rs).
pub fn rvc_files(behaviour: &str) -> (tempfile::TempDir, Value) {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("rvc");
    std::fs::create_dir_all(runtime.join("lib")).unwrap();
    std::fs::write(runtime.join("lib").join(astarot_voice_conversion::worker::ort_library()), b"x").unwrap();
    for asset in astarot_voice_conversion::worker::ASSETS {
        let path = runtime.join("assets").join(asset);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }
    let model = dir.path().join("voice.pth");
    std::fs::write(&model, behaviour).unwrap();
    let options = json!({ "engine": "rvc", "runtime": runtime.to_str().unwrap(), "model": model.to_str().unwrap(), "index": "", "pitch": 0, "index_rate": 0 });
    (dir, options)
}
