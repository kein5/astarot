//! The one-time notice about usage data against a running core: the core says an answer is
//! pending on a fresh profile, reading it answers nothing, "Don't send" is saved, and after it
//! the notice is not due again.
//!
//! No test here answers "send": nothing leaves this PC. The core runs in-process with stand-ins,
//! as in `core_link.rs`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_audio_routing::graph::OutputOption;
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::manager::{DeviceBackend, Topology, Watch as DeviceWatch};
use astarot_audio_routing::platform::AudioPlatform;
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::snapshot::{DefaultMic, RawLists};
use astarot_audio_routing::tracker::{Flow, MeterFactory, MeterSource};
use astarot_audio_routing::virtual_mic::CableDevices;
use astarot_core::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::Services;
use astarot_ui::core_link::{CoreLink, Hooks};
use astarot_ui::telemetry::{NoticeAnswer, NoticeState, Telemetry};
use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(20);

// ------------------------------------------------------------------------- stand-ins

struct NoMeters;
impl MeterFactory for NoMeters {
    fn available(&self) -> bool {
        false
    }
    fn open(&self, _: Flow) -> Option<Box<dyn MeterSource>> {
        None
    }
}

struct NoWatch;
impl DeviceWatch for NoWatch {}

/// A PC with no audio device.
#[derive(Clone)]
struct NoAudio;

impl DeviceBackend for NoAudio {
    fn enumerate(&self) -> RawLists {
        RawLists {
            default_mic_device: DefaultMic::none(),
            default_speaker_device: Device::no_device(),
            mic_devices: Vec::new(),
            speaker_devices: Vec::new(),
        }
    }
    fn endpoint_ids(&self) -> std::collections::HashMap<String, Vec<String>> {
        std::collections::HashMap::new()
    }
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn DeviceWatch>> {
        Some(Box::new(NoWatch))
    }
    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}

impl AudioPlatform for NoAudio {
    fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        Arc::new(self.clone())
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok(Vec::new())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        None
    }
}

fn services() -> Services {
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(NoAudio),
        ..Services::default()
    };
    services.translation.transport = astarot_translation::http::loopback_only();
    services.transcription.transport = astarot_translation::http::loopback_only();
    services.translation.endpoints =
        astarot_translation::providers::Endpoints::all_at("http://provider.invalid");
    services.transcription.endpoints =
        astarot_transcription::providers::Endpoints::all_at("http://provider.invalid");
    services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
    // The notice is asked for here, as on a PC that has not turned usage data off by its
    // environment. No test in this file gives the answer "send", so nothing is sent.
    services.ops.telemetry_forced_off = Arc::new(|| false);
    services
}

fn start(dir: &std::path::Path) -> Arc<CoreLink> {
    let mut options = Options::new(Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    });
    options.watchdog = None;
    options.services = services();
    let link = CoreLink::start(options, Hooks::default());
    assert!(link.backend().wait_ready(Duration::from_secs(60)), "the core did not finish its start-up");
    eventually("the link hears that the core is ready", || link.is_ready());
    link
}

fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn saved(dir: &std::path::Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("config.json")).expect("read config.json")).expect("config.json is JSON")
}

#[test]
fn the_notice_is_pending_on_a_fresh_profile_and_dont_send_settles_it_for_good() {
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = json!({ "OSC_QUERY": false, "SELECTED_TRANSCRIPTION_ENGINE": null, "CHECK_SOFTWARE_UPDATES": false });
    std::fs::write(dir.path().join("config.json"), settings.to_string()).expect("write config.json");

    let link = start(dir.path());
    let mut telemetry = Telemetry::new();
    eventually("the core says whether an answer is pending", || {
        telemetry.poll(&link);
        telemetry.state().is_some()
    });
    assert_eq!(telemetry.state(), Some(NoticeState { pending: true, enabled: true }));
    assert!(telemetry.notice_is_due());
    assert!(!telemetry.state().unwrap().shown(), "the setting shows off: nothing is sent before the answer");
    // Reading, frame after frame, answers nothing.
    for _ in 0..20 {
        telemetry.poll(&link);
    }
    assert!(!telemetry.is_answering());
    assert_eq!(telemetry.state().map(|state| state.pending), Some(true));

    // "Decide later" answers nothing either.
    assert!(!telemetry.answer(&link, NoticeAnswer::Later));
    assert!(!telemetry.notice_is_due());
    assert!(!telemetry.is_answering());

    // "Don't send" is the answer, and the core keeps it.
    assert!(telemetry.answer(&link, NoticeAnswer::DontSend));
    assert!(!telemetry.answer(&link, NoticeAnswer::DontSend), "no second answer while one is on its way");
    eventually("the core takes the answer", || {
        telemetry.poll(&link);
        !telemetry.is_answering()
    });
    assert_eq!(telemetry.state(), Some(NoticeState { pending: false, enabled: false }));
    assert!(telemetry.is_settled());
    assert!(link.shutdown(TIMEOUT));
    let saved = saved(dir.path());
    assert_eq!(saved["ENABLE_TELEMETRY"], json!(false), "{saved}");
    assert!(saved["TELEMETRY_NOTICE"].as_i64().is_some_and(|seen| seen >= 1), "{saved}");

    // The next run does not ask again.
    let link = start(dir.path());
    let mut telemetry = Telemetry::new();
    eventually("the core says whether an answer is pending", || {
        telemetry.poll(&link);
        telemetry.state().is_some()
    });
    assert!(!telemetry.notice_is_due());
    assert_eq!(telemetry.state(), Some(NoticeState { pending: false, enabled: false }));
    assert!(link.shutdown(TIMEOUT));
}