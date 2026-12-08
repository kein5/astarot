//! The virtual microphone guide against a running core: the guide reads whether a virtual cable
//! is needed and found, and plays nothing by reading.
//!
//! The core runs in-process with stand-ins, as in `core_link.rs`: a PC with no audio device and
//! no way to check a cable. What the guide draws for a cable that is found, and for each outcome
//! of its test sound, is covered in `native/ui/tests/virtual_mic.rs`.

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
use astarot_ui::virtual_mic::{Check, VirtualMic};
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
    services.ops.telemetry_forced_off = Arc::new(|| true);
    services
}

#[test]
fn the_guide_reads_the_cables_and_plays_nothing_where_none_can_be_checked() {
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = json!({ "OSC_QUERY": false, "SELECTED_TRANSCRIPTION_ENGINE": null, "CHECK_SOFTWARE_UPDATES": false });
    std::fs::write(dir.path().join("config.json"), settings.to_string()).expect("write config.json");
    let mut options = Options::new(Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    });
    options.watchdog = None;
    options.services = services();
    let link = CoreLink::start(options, Hooks::default());
    assert!(link.backend().wait_ready(Duration::from_secs(60)), "the core did not finish its start-up");

    let mut guide = VirtualMic::new();
    let deadline = Instant::now() + TIMEOUT;
    while guide.status().is_none() {
        assert!(Instant::now() < deadline, "the core did not say whether a cable is found");
        guide.poll(&link, Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = guide.status().expect("read").clone();
    assert!(!status.supported, "this stand-in PC has no cable to check");
    assert!(status.cables.is_empty());
    assert!(!guide.is_supported(), "so the guide's row is not shown");
    // With no cable there is nothing to play into: a press starts no test.
    assert!(!guide.start_check(&link));
    assert_eq!(*guide.check(), Check::Idle);
    assert!(!guide.is_checking());

    assert!(link.backend().core().log().flush(TIMEOUT));
    let log = std::fs::read_to_string(dir.path().join("logs").join("process.log")).unwrap_or_default();
    let tested = log.lines().filter_map(|line| serde_json::from_str::<Value>(&line[line.find('{')?..]).ok()).any(|record| {
        record["log"].as_str().is_some_and(|endpoint| endpoint.contains("virtual_mic_test"))
    });
    assert!(!tested, "reading the cables played no test sound");
    assert!(link.shutdown(TIMEOUT));
}