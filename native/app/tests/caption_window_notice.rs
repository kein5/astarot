//! The notice that the desktop captions' window could not be opened, updated or closed (#397), over
//! a running core. The window is a stand-in that refuses while the test says so.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use astarot_app::start_realtime_controller;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_i18n::keys::common_error::window;
use astarot_i18n::keys::node_graph::INSPECTOR_CLOSE;
use astarot_overlay::{OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec};
use astarot_platform::Platform;
use astarot_test_fakes::asr::FakeAsr;
use astarot_test_fakes::transcription_capture::FakeCapture;
use astarot_transcription::capture::Source;
use astarot_ui::settings::control_panel_window;
use astarot_ui::{RealtimeController, RealtimePhase, SettingsApp};
use cpui::Window;
use cpui::accesskit::Role;
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, eventually};

const MIC: &str = "alsa.mic";
/// What the operating system said; no screen shows it.
const DETAIL: &str = "stand-in refused";

#[derive(Clone, Default)]
struct Captions {
    refuses: Arc<AtomicBool>,
    stays: Arc<AtomicBool>,
    open: Arc<AtomicBool>,
    refusals: Arc<AtomicUsize>,
}

impl Captions {
    fn draw(&self) -> Result<(), OverlayError> {
        if self.refuses.load(Ordering::SeqCst) {
            self.refusals.fetch_add(1, Ordering::SeqCst);
            return Err(OverlayError::Backend(DETAIL.into()));
        }
        self.open.store(true, Ordering::SeqCst);
        Ok(())
    }
}

impl OverlayBackend for Captions {
    fn capabilities(&self) -> OverlayCapabilities {
        OverlayCapabilities {
            always_on_top: true,
            frameless: true,
            transparent: true,
            click_through: true,
            skip_taskbar: true,
            programmatic_placement: true,
        }
    }

    fn open(&mut self, _: &OverlayWindowSpec) -> Result<(), OverlayError> {
        self.draw()
    }

    fn update(&mut self, _: &OverlayWindowSpec) -> Result<(), OverlayError> {
        self.draw()
    }

    fn set_click_through(&mut self, _: OverlayKind, _: bool) -> Result<(), OverlayError> {
        Ok(())
    }

    fn close(&mut self, _: OverlayKind) -> Result<(), OverlayError> {
        if self.stays.load(Ordering::SeqCst) {
            return Err(OverlayError::Backend(DETAIL.into()));
        }
        self.open.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn is_open(&self, _: OverlayKind) -> bool {
        self.open.load(Ordering::SeqCst)
    }
}

struct Run {
    stage: Stage<SettingsApp>,
    realtime: Arc<RealtimeController>,
    window: Captions,
    asr: FakeAsr,
    _dir: tempfile::TempDir,
}

impl Run {
    /// Mic input is on, and nothing has been said yet.
    fn start() -> Self {
        let window = Captions::default();
        Self::start_with(window.clone(), Ok(Box::new(window)))
    }

    fn start_with(window: Captions, backend: Result<Box<dyn OverlayBackend>, OverlayError>) -> Self {
        let asr = FakeAsr::start();
        asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, MIC, "USB Mic");
        capture.set_default(Source::Mic, Some(MIC));
        let dir = tempfile::tempdir().unwrap();
        let settings = json!({
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
            "OVERLAY_DESKTOP": true,
            "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "base_url": asr.base(), "model": "haas-ja",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true, "follow_devices": false },
                "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            },
        });
        std::fs::write(dir.path().join("config.json"), settings.to_string()).unwrap();
        let mut services = support::services();
        services.transcription.capture = Arc::new(move |_| Arc::new(capture.clone()));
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
        let realtime = start_realtime_controller(env, true, Some(services), backend);
        assert!(realtime.wait_ready(support::TIMEOUT));
        eventually("the link hears that the core is ready", || realtime.link().is_ready());
        eventually("the desktop captions are on", || realtime.snapshot().caption_overlay_enabled);
        let app = SettingsApp::new(realtime.config(), Platform::noop("test", true), FontConfig::default())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_graph_workspace(true)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        let run = Self { stage: Stage::new(app, theme, 1200., 800.), realtime, window, asr, _dir: dir };
        support::caption_own_voice(run.realtime.backend().core());
        run.realtime.start_mic_pipeline();
        eventually("Mic input is on", || run.realtime.snapshot().mic_active);
        run
    }

    fn says_something(&self) {
        self.asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    }

    /// Says something while the window refuses, and waits until it has refused.
    fn is_refused(&self) {
        self.window.refuses.store(true, Ordering::SeqCst);
        let before = self.window.refusals.load(Ordering::SeqCst);
        self.says_something();
        eventually("the window refused the caption", || self.window.refusals.load(Ordering::SeqCst) > before);
    }

    /// Says something while the window works, and waits until the caption shows.
    fn is_shown(&self) {
        self.window.refuses.store(false, Ordering::SeqCst);
        let before = self.realtime.snapshot().caption_updates;
        self.says_something();
        eventually("the caption shows", || self.realtime.snapshot().caption_updates > before);
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.realtime.shutdown();
    }
}

fn cannot_open(stage: &Stage<SettingsApp>) -> bool {
    stage.says(&window::CAPTION_OVERLAY_OPEN_FAILED.to_string())
}

#[test]
fn a_caption_window_that_cannot_open_is_told_once_until_a_caption_shows() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start();
    run.is_refused();
    run.stage.frames_until("the notice", |stage| cannot_open(stage));
    assert!(!run.stage.says(DETAIL));

    run.stage.click(Role::Button, &INSPECTOR_CLOSE.to_string());
    run.stage.frames_until("the notice closes", |stage| !cannot_open(stage));
    run.is_refused();
    run.stage.frames(30);
    assert!(!cannot_open(&run.stage), "the same trouble was told again after it was closed");

    run.is_shown();
    run.stage.frames(3);
    run.realtime.stop_mic_pipeline();
    // `Stopped` and not only off: the core drops a start that comes before the stop has ended.
    eventually("Mic input has stopped and the window is closed", || {
        run.realtime.snapshot().phase == RealtimePhase::Stopped && !run.window.open.load(Ordering::SeqCst)
    });
    run.realtime.start_mic_pipeline();
    eventually("Mic input is on again", || run.realtime.snapshot().mic_active);
    run.is_refused();
    run.stage.frames_until("new trouble is told", |stage| cannot_open(stage));
}

#[test]
fn a_caption_window_that_stops_taking_captions_is_told_until_it_takes_one() {
    let _language = astarot_i18n::testing::use_language("en");
    let words = window::CAPTION_OVERLAY_UPDATE_FAILED.to_string();
    for shown_in in [Window::MAIN, control_panel_window()] {
        let mut run = Run::start();
        run.stage.ctx.set_windows(shown_in, &[Window::MAIN, control_panel_window()]);
        run.is_shown();
        run.is_refused();
        run.stage.frames_until("the notice", |stage| stage.says(&words));

        run.is_shown();
        run.stage.frames_until("the notice goes once a caption shows", |stage| !stage.says(&words));
    }
}

#[test]
fn a_caption_that_could_not_be_updated_is_told_until_it_leaves_the_screen() {
    let _language = astarot_i18n::testing::use_language("en");
    let words = window::CAPTION_OVERLAY_UPDATE_FAILED.to_string();
    let mut run = Run::start();
    run.is_shown();
    run.is_refused();
    run.stage.frames_until("the notice", |stage| stage.says(&words));

    run.stage.frames_until("the notice goes once the caption's time is over", |stage| !stage.says(&words));
    assert!(!run.window.open.load(Ordering::SeqCst));
}

#[test]
fn turning_the_desktop_captions_off_puts_their_notice_away_unless_the_window_stays() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start();
    run.is_refused();
    run.stage.frames_until("the notice", |stage| cannot_open(stage));
    run.realtime.set_caption_overlay_enabled(false);
    run.stage.frames_until("the notice goes", |stage| !cannot_open(stage));

    run.realtime.set_caption_overlay_enabled(true);
    run.is_shown();
    run.window.stays.store(true, Ordering::SeqCst);
    run.realtime.set_caption_overlay_enabled(false);
    let words = window::CAPTION_OVERLAY_CLOSE_FAILED.to_string();
    run.stage.frames_until("the window that stays is told", |stage| stage.says(&words));
}

#[test]
fn a_desktop_that_cannot_show_the_captions_is_told_while_they_are_on() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start_with(Captions::default(), Err(OverlayError::Unsupported(DETAIL)));
    let words = window::CAPTION_OVERLAY_UNSUPPORTED.to_string();
    run.stage.frames_until("the notice", |stage| stage.says(&words));

    run.realtime.set_caption_overlay_enabled(false);
    run.stage.frames_until("the notice goes once the captions are off", |stage| !stage.says(&words));
}
