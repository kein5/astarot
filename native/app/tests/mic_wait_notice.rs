//! The notice that Mic input's microphone has not opened yet (#1300, #2607), on the main window
//! over a running core. The microphone is a stand-in whose open is held, as Windows holds one until
//! its permission question is answered.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_app::start_realtime_controller;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_i18n::keys::realtime::mic_wait;
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_test_fakes::asr::FakeAsr;
use astarot_test_fakes::transcription_capture::FakeCapture;
use astarot_transcription::capture::Source;
use astarot_ui::{RealtimeController, RealtimePhase, SettingsApp};
use cpui::accesskit::Role;
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, eventually};

const MIC: &str = "alsa.mic";
/// How long the core lets an open run before it reports a wait.
const WAIT_BEFORE_NOTICE: Duration = Duration::from_secs(3);
/// How often a screen reads the captions' state while Mic input is on.
const READ_EVERY: Duration = Duration::from_millis(500);

struct Run {
    stage: Stage<SettingsApp>,
    realtime: Arc<RealtimeController>,
    capture: FakeCapture,
    _asr: FakeAsr,
    _dir: tempfile::TempDir,
}

impl Run {
    fn start(graph: bool) -> Self {
        let asr = FakeAsr::start();
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, MIC, "USB Mic");
        capture.set_default(Source::Mic, Some(MIC));
        let dir = tempfile::tempdir().unwrap();
        let settings = json!({
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
            "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "base_url": asr.base(), "model": "haas-ja",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true, "follow_devices": false },
                "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            },
        });
        std::fs::write(dir.path().join("config.json"), settings.to_string()).unwrap();
        let mut services = support::services();
        let mic = capture.clone();
        services.transcription.capture = Arc::new(move |_| Arc::new(mic.clone()));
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
        let app = SettingsApp::new(realtime.config(), Platform::noop("test", true), FontConfig::default())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_graph_workspace(graph)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        Self { stage: Stage::new(app, theme, 1200., 800.), realtime, capture, _asr: asr, _dir: dir }
    }

    fn turn_on(&mut self) -> Instant {
        let pressed = Instant::now();
        self.realtime.start_mic_pipeline();
        pressed
    }

    fn told(stage: &Stage<SettingsApp>) -> bool {
        let words = if cfg!(windows) { mic_wait::WINDOWS } else { mic_wait::LINUX };
        stage.says(&words.to_string())
    }

    /// Lets the held open go and waits, without drawing, until Mic input is off.
    fn wait_until_off(&self) {
        self.capture.let_go(MIC);
        eventually("Mic input is off and its open has ended", || {
            self.realtime.snapshot().phase == RealtimePhase::Stopped && !self.capture.waiting(MIC)
        });
    }

    fn draw_until_told(&mut self) {
        let realtime = Arc::clone(&self.realtime);
        self.stage.frames_until("the notice", |stage| {
            assert_ne!(realtime.snapshot().phase, RealtimePhase::Error, "{:?}", realtime.snapshot().last_error);
            Self::told(stage)
        });
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.capture.let_go(MIC);
        self.realtime.shutdown();
    }
}

#[test]
fn a_microphone_that_has_not_opened_is_told_until_it_opens() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start(true);
    run.capture.hold(MIC);
    let pressed = run.turn_on();
    run.draw_until_told();
    assert!(pressed.elapsed() >= WAIT_BEFORE_NOTICE, "{:?}", pressed.elapsed());

    run.capture.let_go(MIC);
    run.stage.frames_until("the notice goes once the microphone is open", |stage| !Run::told(stage));
    assert_eq!(run.capture.running(Source::Mic), 1);
    assert!(run.realtime.snapshot().mic_active);
}

#[test]
fn each_wait_is_told_once() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start(false);
    run.capture.hold(MIC);
    run.turn_on();
    run.draw_until_told();
    run.realtime.stop_mic_pipeline();
    run.stage.frames_until("the notice goes with the stop", |stage| !Run::told(stage));
    run.wait_until_off();

    run.capture.hold(MIC);
    let pressed = run.turn_on();
    run.draw_until_told();
    assert!(pressed.elapsed() >= WAIT_BEFORE_NOTICE, "the last wait was told again: {:?}", pressed.elapsed());

    let ok = |stage: &Stage<SettingsApp>| stage.node(Role::Button, "OK").bounds();
    let mut last = None;
    run.stage.frames_until("the notice has slid in", |stage| std::mem::replace(&mut last, ok(stage)) == ok(stage));
    run.stage.click(Role::Button, "OK");
    run.stage.frames_until("the notice closes", |stage| !Run::told(stage));
    let closed = Instant::now();
    run.stage.frames_until("the captions are read again after the notice was closed", |stage| {
        assert!(!Run::told(stage), "told again {:?} after it was closed", closed.elapsed());
        closed.elapsed() > READ_EVERY * 2
    });

    run.realtime.stop_mic_pipeline();
    run.wait_until_off();
    run.capture.hold(MIC);
    let pressed = run.turn_on();
    run.draw_until_told();
    assert!(pressed.elapsed() >= WAIT_BEFORE_NOTICE, "the closed wait was told again: {:?}", pressed.elapsed());
}
