//! The model downloads against a running core: the catalog is read, nothing starts without the
//! consent, and the core refuses a consent given for a catalog that has changed since.
//!
//! No download is started here: every start in this file is one the core refuses before it
//! reaches the network. The core runs in-process with stand-ins, as in `core_link.rs`.

use std::collections::BTreeSet;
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
use astarot_ui::model_downloads::{ModelDownloads, RESTRICTIONS, can_start};
use astarot_ui::runtime_setup::RuntimeSetup;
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

struct Run {
    link: Arc<CoreLink>,
    dir: tempfile::TempDir,
}

impl Run {
    fn start() -> Self {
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
        let run = Self { link, dir };
        eventually("the link hears that the core is ready", || run.link.is_ready());
        run
    }

    /// The request lines the core was handed, by endpoint, from its log.
    fn received(&self) -> Vec<String> {
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
        assert!(self.link.backend().core().log().flush(TIMEOUT), "the log was not written");
        // A log that cannot be read is no proof that nothing was sent: the test fails on it.
        let log = std::fs::read_to_string(self.dir.path().join("logs").join("process.log")).expect("the core's log is read");
        let received: Vec<String> = log
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(&line[line.find('{')?..]).ok())
            .filter(|record| record["data"].get("receive_data").is_some())
            .map(|record| record["log"].as_str().unwrap_or("?").to_owned())
            .collect();
        // The catalog's read is always there, so an empty list would mean the log is not the one.
        assert!(received.iter().any(|endpoint| endpoint.contains("_catalog")), "the log shows no read of a catalog: {received:?}");
        received
    }
}

fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_catalog(run: &Run) -> ModelDownloads {
    let mut downloads = ModelDownloads::new();
    eventually("the catalog is read", || {
        downloads.poll(&run.link, Instant::now());
        !downloads.models().is_empty()
    });
    downloads
}

#[test]
fn showing_the_list_reads_the_catalog_and_starts_no_download() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    // As frames go on, the list only reads.
    for _ in 0..20 {
        downloads.poll(&run.link, Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(downloads.models().iter().all(|model| !model.license.is_empty()), "every model names its license");
    assert!(downloads.models().iter().all(|model| model.total_bytes > 0), "every model names its size");
    assert!(downloads.models().iter().all(|model| downloads.job(&model.id).is_none()), "nothing runs");
    let received = run.received();
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_model_download")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_review_without_the_consent_sends_nothing() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    let id = downloads.models()[0].id.clone();
    downloads.review_for_test(&id, None);
    assert!(!downloads.start_reviewed(&run.link, Instant::now()), "nothing is ticked");
    // Every restriction ticked, and still no consent.
    let kinds: Vec<&str> = RESTRICTIONS.to_vec();
    downloads.tick_for_test(false, &kinds);
    assert!(!downloads.start_reviewed(&run.link, Instant::now()));
    assert!(!downloads.is_busy());
    let received = run.received();
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_model_download")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_consent_given_for_another_catalog_is_refused_by_the_core_and_nothing_is_downloaded() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    // A model whose restrictions this screen can all show.
    let model = downloads
        .models()
        .iter()
        .find(|model| model.restrictions.iter().all(|kind| RESTRICTIONS.contains(&kind.as_str())))
        .expect("a model this screen can review")
        .clone();
    let all: BTreeSet<String> = model.restrictions.iter().cloned().collect();
    assert!(can_start(&model, true, &all));

    // The review was opened with a catalog the core has replaced since.
    downloads.review_for_test(&model.id, Some("a-catalog-of-before"));
    let kinds: Vec<&str> = model.restrictions.iter().map(String::as_str).collect();
    downloads.tick_for_test(true, &kinds);
    assert!(downloads.start_reviewed(&run.link, Instant::now()), "the start is sent with the consent");
    eventually("the core answers the start", || {
        downloads.poll(&run.link, Instant::now());
        downloads.refusal().is_some()
    });
    let _language = astarot_i18n::testing::use_language("en");
    assert_eq!(
        downloads.refusal(),
        Some(astarot_i18n::keys::model_downloads::errors::CATALOG_CHANGED.to_string()),
        "the core says the catalog changed, and the screen says it in words"
    );
    assert!(downloads.job(&model.id).is_none(), "no download was started");
    assert!(!downloads.is_downloaded(&model.id));
    assert!(!run.dir.path().join("downloaded_models").exists(), "nothing was written");
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the runtimes

fn read_runtimes(run: &Run) -> RuntimeSetup {
    let mut runtimes = RuntimeSetup::new();
    eventually("the runtimes' catalog is read", || {
        runtimes.poll(&run.link, Instant::now());
        !runtimes.runtimes().is_empty()
    });
    runtimes
}

#[test]
fn showing_the_runtimes_reads_the_catalog_and_starts_no_setup() {
    let run = Run::start();
    let mut runtimes = read_runtimes(&run);
    for _ in 0..20 {
        runtimes.poll(&run.link, Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(runtimes.runtimes().iter().all(|runtime| !runtime.license.is_empty()), "every runtime names its license");
    assert!(runtimes.runtimes().iter().all(|runtime| runtime.download_bytes > 0 && runtime.disk_bytes > 0), "every runtime names its sizes");
    assert!(runtimes.runtimes().iter().all(|runtime| !runtime.destination.is_empty()), "every runtime names where it is saved");
    assert!(runtimes.runtimes().iter().all(|runtime| runtimes.job(&runtime.id).is_none()), "nothing runs");
    // The search finds each runtime by the name its row shows.
    for runtime in runtimes.runtimes() {
        assert!(astarot_ui::settings_frame::search::RUNTIME_NAMES.contains(&runtime.name.as_str()), "the search does not know {:?}", runtime.name);
    }
    // A review without the consent sends nothing either.
    let id = runtimes.runtimes()[0].id.clone();
    runtimes.review_for_test(&id, None, false);
    assert!(!runtimes.start_reviewed(&run.link, Instant::now()));
    assert!(!runtimes.is_busy());
    let received = run.received();
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_vc_runtime_setup")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_consent_given_for_another_version_of_a_runtime_is_refused_and_nothing_is_fetched() {
    let run = Run::start();
    let mut runtimes = read_runtimes(&run);
    let id = runtimes.runtimes()[0].id.clone();
    // The review was opened with contents the core has replaced since.
    runtimes.review_for_test(&id, Some("a-version-of-before"), true);
    assert!(runtimes.start_reviewed(&run.link, Instant::now()), "the start is sent with the consent");
    eventually("the core answers the start", || {
        runtimes.poll(&run.link, Instant::now());
        runtimes.refusal().is_some()
    });
    let _language = astarot_i18n::testing::use_language("en");
    assert_eq!(runtimes.refusal().as_deref(), Some("The download contents were updated. Review them again."));
    assert!(runtimes.job(&id).is_none(), "no setup was started");
    assert!(!runtimes.is_installed(&id));
    assert!(!run.dir.path().join("vc_runtimes").exists(), "nothing was written");
    assert!(run.link.shutdown(TIMEOUT));
}
