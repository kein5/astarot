//! What the app says while an input's device is not open, over a running core: the notice that Mic
//! input's microphone has not opened yet (#1300, #2607), and why Listening could not start. The
//! devices are stand-ins. The microphone's open is held, as Windows holds one until its permission
//! question is answered, and the speaker's is refused.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_app::start_realtime_controller;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_i18n::Key;
use astarot_i18n::keys::cpui::realtime::MIC_OPEN_FAILED;
use astarot_i18n::keys::node_graph::INSPECTOR_CLOSE;
use astarot_i18n::keys::realtime::mic_wait;
use astarot_i18n::keys::realtime_toggle::{self, listening};
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_test_fakes::asr::FakeAsr;
use astarot_test_fakes::transcription_capture::FakeCapture;
use astarot_transcription::capture::Source;
use astarot_transcription::realtime::Code;
use astarot_ui::core_link::Push;
use astarot_ui::feature_switches::{Feature, SwitchRefusal};
use astarot_ui::notices::notice_of;
use astarot_ui::settings::control_panel_window;
use astarot_ui::{RealtimeController, RealtimePhase, SettingsApp};
use cpui::Window;
use cpui::accesskit::Role;
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, eventually};

const MIC: &str = "alsa.mic";
const SPEAKER: &str = "alsa.speaker";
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
        // Nothing here listens to what the microphone hears. On a busy computer its sound would
        // reach the recognition too late, which ends it (`stale_capture`, `input_overflow`).
        capture.stall(Source::Mic, true);
        capture.set_default(Source::Mic, Some(MIC));
        capture.add_endpoint(Source::Speaker, SPEAKER, "Speakers");
        capture.set_default(Source::Speaker, Some(SPEAKER));
        let dir = tempfile::tempdir().unwrap();
        let settings = json!({
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
            "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "base_url": asr.base(), "model": "haas-ja",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true, "follow_devices": false },
                "speaker": { "language": "ja", "endpoint": null, "follow_default": true, "follow_devices": false },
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

    run.stage.click(Role::Button, &INSPECTOR_CLOSE.to_string());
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

#[test]
fn a_speaker_that_does_not_open_is_not_called_a_microphone() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start(false);
    run.capture.refuse(SPEAKER);
    run.stage.ctx.set_windows(control_panel_window(), &[Window::MAIN, control_panel_window()]);
    let switch = Feature::Listening.label().to_string();
    run.stage.frames_until("the control panel", |stage| stage.find(Role::Switch, &switch).is_some());
    run.stage.click(Role::Switch, &switch);
    let words = listening::ASR_CAPTURE_STREAM_CREATE_FAILED.to_string();
    let of_the_microphone = [MIC_OPEN_FAILED, realtime_toggle::ASR_CAPTURE_STREAM_CREATE_FAILED].map(|key| key.to_string());
    run.stage.frames_until("why Listening is off", |stage| {
        assert!(!of_the_microphone.iter().any(|words| stage.says(words)), "said as the microphone's failure");
        stage.says(&words)
    });
}

/// A failure reaches the screen as the answer to the press of the switch, or as a line of its own
/// once the press was answered.
#[test]
fn no_failure_of_listening_names_the_microphone_alone() {
    let named = Key::all().iter().filter_map(|key| key.name().strip_prefix("realtime_toggle.")).filter(|code| !code.contains('.'));
    let codes: Vec<&str> = Code::ALL.iter().map(|code| code.as_str()).chain(named).collect();
    let mut wrong = Vec::new();
    for (language, microphone, own) in [("en", "microphone", ["speaker", "listening"]), ("ja", "マイク", ["スピーカー", "聞き取り"])] {
        let _language = astarot_i18n::testing::use_language(language);
        for &code in &codes {
            let result = json!({ "error_code": "TRANSCRIPTION_RECEIVE_NOT_READY", "details": { "reason": code } });
            let line = Push { seq: 1, endpoint: "/set/enable/transcription_receive".into(), status: 400, result };
            let on_the_switch = SwitchRefusal { feature: Feature::Listening, code: code.into() }.words();
            for words in notice_of(&line).map(|notice| notice.text).into_iter().chain([on_the_switch]) {
                let said = words.to_lowercase();
                if said.contains(microphone) && !own.iter().any(|name| said.contains(name)) {
                    wrong.push(format!("{language} {code}: {words}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
