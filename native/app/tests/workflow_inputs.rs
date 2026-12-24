//! Turning a workflow on starts the microphone and Listening where it turns them into text (decided
//! on 2026-12-24), over a running core. The devices and the speech recognition are stand-ins.

mod support;

use std::sync::Arc;
use std::time::Duration;

use astarot_app::start_realtime_controller;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
use astarot_i18n::keys::{io_flow, main_page::switch_blocked, node_graph as ng};
use astarot_i18n::tr;
use astarot_overlay::OverlayError;
use astarot_platform::{AppCommand, HotkeyId, Platform};
use astarot_test_fakes::asr::FakeAsr;
use astarot_test_fakes::transcription_capture::FakeCapture;
use astarot_transcription::capture::Source;
use astarot_ui::feature_switches::Feature;
use astarot_ui::{RealtimeController, SettingsApp};
use cpui::accesskit::Role;
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, eventually};

const MIC: &str = "alsa.mic";
const SPEAKER: &str = "alsa.speaker";
const NAME: &str = "Captions of both";

struct Run {
    stage: Stage<SettingsApp>,
    realtime: Arc<RealtimeController>,
    capture: FakeCapture,
    _asr: FakeAsr,
    _dir: tempfile::TempDir,
}

impl Run {
    /// The app with one saved workflow, where every node except those of `off` is on. `model`
    /// is the one that the speech server is asked for.
    fn start(model: &str, template: WorkflowTemplate, off: &[&str]) -> Self {
        let asr = FakeAsr::start();
        let capture = FakeCapture::new();
        for (source, name, label) in [(Source::Mic, MIC, "USB Mic"), (Source::Speaker, SPEAKER, "Speakers")] {
            capture.add_endpoint(source, name, label);
            capture.set_default(source, Some(name));
            // Nothing here listens to what the inputs hear. On a busy computer their sound would
            // reach the recognition too late, which ends it (`stale_capture`, `input_overflow`).
            capture.stall(source, true);
        }
        let dir = tempfile::tempdir().unwrap();
        let input = json!({ "language": "ja", "endpoint": null, "follow_default": true, "follow_devices": false });
        let settings = json!({
            "FIRST_RUN_SETUP_AUTO_OPEN": false,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
            "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "base_url": asr.base(), "model": model, "mic": input, "speaker": input,
            },
        });
        std::fs::write(dir.path().join("config.json"), settings.to_string()).unwrap();
        let mut services = support::services();
        let devices = capture.clone();
        services.transcription.capture = Arc::new(move |_| Arc::new(devices.clone()));
        let env = Environment {
            version: "0.10.0-cpui-test".into(),
            state_dir: dir.path().into(),
            app_dir: dir.path().into(),
            data_dir: dir.path().into(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let realtime = start_realtime_controller(env, true, Some(services), Err(OverlayError::Unsupported("test")));
        assert!(realtime.wait_ready(support::TIMEOUT));
        eventually("the link hears that the core is ready", || realtime.link().is_ready());

        let core = realtime.backend().core();
        let mut project = core.default_project().duplicate(NAME.into());
        project.graph = template.build_graph("1");
        for node in &mut project.graph.nodes {
            node.settings.insert("enabled".into(), (!off.contains(&node.id.as_str())).into());
        }
        // The core may be saving its settings, and a save waits only half a second for that.
        eventually("the workflow is saved", || core.save_project(project.clone()).is_ok());

        let app = SettingsApp::new(realtime.config(), Platform::noop("test", true), FontConfig::default())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_graph_workspace(true)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        let mut stage = Stage::new(app, theme, 1280., 800.);
        stage.frames_until("the workflow has a row", |stage| stage.find(Role::Switch, NAME).is_some());
        Self { stage, realtime, capture, _asr: asr, _dir: dir }
    }

    fn is_on(&self) -> bool {
        self.realtime.backend().core().running_workflow().is_some_and(|project| project.name == NAME)
    }

    /// Turns the workflow on with the switch of its row.
    fn turn_on(&mut self) {
        self.stage.click(Role::Switch, NAME);
        let realtime = Arc::clone(&self.realtime);
        self.stage.frames_until("the workflow is on", |_| {
            realtime.backend().core().running_workflow().is_some_and(|project| project.name == NAME)
        });
    }

    fn stop_all(&mut self) {
        self.stage.app.apply_command(AppCommand::Hotkey(HotkeyId("stop_all".into())));
        self.stage.frames(3);
        self.stage.click(Role::Button, &io_flow::STOP_ALL.to_string());
        let (realtime, capture) = (Arc::clone(&self.realtime), self.capture.clone());
        self.stage.frames_until("everything is off", |_| {
            realtime.backend().core().running_workflow().is_none()
                && [Source::Mic, Source::Speaker].iter().all(|source| capture.running(*source) == 0)
        });
        // The stop is over for the screen too once the row can be pressed again.
        self.stage.frames_until("the row waits for a press", |stage| {
            stage.find(Role::Switch, NAME).is_some_and(|row| !row.is_disabled())
        });
    }

    /// The sources that record, once `count` were opened since the launch.
    fn recording(&mut self, count: usize) -> Vec<Source> {
        let capture = self.capture.clone();
        self.stage.frames_until("the inputs are opened", |_| capture.opened().len() >= count);
        self.stay(Duration::from_millis(300));
        assert_eq!(capture.opened().len(), count, "{:?}", capture.opened());
        [Source::Mic, Source::Speaker].into_iter().filter(|source| capture.running(*source) == 1).collect()
    }

    /// Draws for `time`, for what must not happen in it.
    fn stay(&mut self, time: Duration) {
        let start = std::time::Instant::now();
        self.stage.frames_until("some time passes", |_| start.elapsed() > time);
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.realtime.shutdown();
    }
}

#[test]
fn turning_a_workflow_on_starts_its_microphone_each_time_and_a_launch_does_not() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::CaptionOnly, &[]);
    run.stay(Duration::from_millis(500));
    assert_eq!(run.capture.opened(), [], "a launch starts nothing");

    run.turn_on();
    assert_eq!(run.recording(1), [Source::Mic]);
    assert!(run.realtime.snapshot().mic_active);
    // The other switches have starts of their own.
    let config = run.realtime.config();
    assert!(!config.read(astarot_core::config::keys::ENABLE_TRANSLATION));

    run.stop_all();
    assert!(!run.is_on());
    run.turn_on();
    assert_eq!(run.recording(2), [Source::Mic]);
}

#[test]
fn a_workflow_for_the_voices_of_others_starts_listening_alone() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::Listening, &[]);
    run.turn_on();
    assert_eq!(run.recording(1), [Source::Speaker]);
    assert!(!run.realtime.snapshot().mic_active);
}

#[test]
fn a_workflow_whose_microphone_is_off_records_nothing() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::CaptionOnly, &["tpl.mic"]);
    run.turn_on();
    run.stay(Duration::from_millis(500));
    assert_eq!(run.capture.opened(), []);
}

#[test]
fn a_workflow_without_a_speech_recognition_model_is_on_and_says_what_is_missing() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("", WorkflowTemplate::CaptionOnly, &[]);
    run.turn_on();
    run.stage.frames_until("why nothing is recorded", |stage| stage.says(&switch_blocked::ASR_EXTERNAL_MODEL.to_string()));
    assert!(run.is_on());
    assert_eq!(run.capture.opened(), []);
}

#[test]
fn apply_says_which_inputs_it_starts() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::CaptionOnly, &[]);
    let hint = |run: &Run| run.stage.node(Role::Button, &ng::APPLY_ROUTE.to_string()).description().unwrap_or_default().to_owned();
    let words = tr!(ng::APPLY_STARTS, inputs = Feature::MicInput.label().to_string()).to_string();
    // The default workflow is open, and is the one that is applied.
    assert!(!hint(&run).contains(&words), "{}", hint(&run));
    let row = run.stage.labels(Role::Button).into_iter().find(|name| name.contains(NAME)).expect("its row");
    run.stage.click(Role::Button, &row);
    run.stage.frames_until("Apply says it", |stage| stage.says(&words));
    assert!(hint(&run).contains(&words), "{}", hint(&run));

    run.stage.click(Role::Button, &ng::APPLY_ROUTE.to_string());
    assert_eq!(run.recording(1), [Source::Mic]);
    assert!(run.is_on());
}
