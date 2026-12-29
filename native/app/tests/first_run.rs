//! The first-run setup against a running core: it opens by itself once on a new profile, only
//! after the usage data notice is settled, and turns that off; it does not open over saved
//! settings; what it turns on and "Done" are saved by the core.
//!
//! The core runs in-process with stand-ins (`support`). Nothing is downloaded and no microphone
//! is opened.

mod support;

use std::sync::Arc;

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::first_run_setup as text;
use astarot_i18n::tr;
use astarot_ui::core_link::CoreLink;
use astarot_ui::first_run::{FirstRun, Found, Outcome, Step};
use astarot_ui::setup_progress::SetupMonitor;
use cpui::accesskit::Role;
use cpui::{App, Ui};
use segal_cpui::SegalTheme;
use serde_json::json;
use support::{Run, Stage, eventually};

fn poll_until_loaded(first_run: &mut FirstRun, link: &CoreLink, notice_settled: bool) {
    eventually("the setup applies both startup flags and finishes any write", || {
        first_run.poll(link, notice_settled);
        first_run.startup_flags_loaded()
    });
    // Give the next frame a chance to act on the loaded flags.
    first_run.poll(link, notice_settled);
}

#[test]
fn on_a_new_profile_it_opens_once_after_the_notice_and_stops_opening_by_itself() {
    // A new profile: the core has not turned the opening off for settings saved before it.
    let run = Run::start_with(|settings, _| settings["FIRST_RUN_SETUP_AUTO_OPEN"] = json!(true));
    run.ready();
    assert_eq!(run.read("first_run_setup_auto_open"), json!(true));

    let mut first_run = FirstRun::new();
    // While the usage data notice waits for its answer, it does not open.
    poll_until_loaded(&mut first_run, &run.link, false);
    assert!(!first_run.is_open());
    assert_eq!(run.read("first_run_setup_auto_open"), json!(true), "nothing was written");

    eventually("it opens once the notice is settled", || {
        first_run.poll(&run.link, true);
        first_run.is_open()
    });
    assert_eq!(first_run.step(), Step::Uses);
    assert!(first_run.is_suggested());
    eventually("the core stops it opening by itself", || run.read("first_run_setup_auto_open") == json!(false));
    // Opening it does not end the suggestion.
    assert_eq!(run.read("first_run_setup"), json!(true));

    // Closed, it does not open again by itself, here or with the next window's state.
    first_run.close();
    assert!(!first_run.is_open());
    poll_until_loaded(&mut first_run, &run.link, true);
    assert!(!first_run.is_open());
    let mut next = FirstRun::new();
    poll_until_loaded(&mut next, &run.link, true);
    assert!(!next.is_open());
    assert!(run.link.shutdown(support::TIMEOUT));
}

#[test]
fn opened_by_hand_first_it_does_not_open_by_itself_after_later() {
    let run = Run::start_with(|settings, _| settings["FIRST_RUN_SETUP_AUTO_OPEN"] = json!(true));
    run.ready();
    let mut first_run = FirstRun::new();
    // Opened from its line before the notice is settled, and closed with "Later".
    first_run.open();
    poll_until_loaded(&mut first_run, &run.link, false);
    eventually("the core stops it opening by itself", || {
        first_run.poll(&run.link, false);
        run.read("first_run_setup_auto_open") == json!(false)
    });
    first_run.close();
    assert!(!first_run.is_open());
    // Once the notice is settled, it does not open again by itself.
    poll_until_loaded(&mut first_run, &run.link, true);
    assert!(!first_run.is_open());
    assert!(run.link.shutdown(support::TIMEOUT));
}

#[test]
fn over_saved_settings_it_never_opens_by_itself() {
    // Settings saved before the setup existed: an update never opens it.
    let run = Run::start();
    run.ready();
    assert_eq!(run.read("first_run_setup_auto_open"), json!(false));
    let mut first_run = FirstRun::new();
    poll_until_loaded(&mut first_run, &run.link, true);
    assert!(!first_run.is_open());
    assert!(run.link.shutdown(support::TIMEOUT));
}

/// The core tells of a change once, so a change told while the answer to the first question still
/// waits for a frame must stay: the answer is the older of the two.
#[test]
fn a_change_told_before_the_older_answer_is_taken_stays_in_the_checklist() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let mut monitor = SetupMonitor::new();
    let frame = |monitor: &mut SetupMonitor| {
        monitor.poll(link, config, std::time::Instant::now(), false);
        monitor.readiness().recognition_block().map(|block| block.reason)
    };
    // Asked while no speech recognition engine is chosen, and answered before the next frame.
    frame(&mut monitor);
    assert!(link.backend().dispatcher().wait_idle(support::TIMEOUT));
    // An engine is chosen, and the core says what is missing now, before that frame too.
    let _ = link.request_command(astarot_core::dispatch::CoreCommand::SetSelectedTranscriptionEngine(
        astarot_core::protocol::input::Text("SpeechCpp".into()),
    ));
    eventually("the core tells of the change", || {
        link.latest_event(astarot_ui::core_link::LatestPush::FeatureReadiness).is_some_and(|told| told.result["transcription_send"]["reason"] == "asr_external_model")
    });
    assert_eq!(frame(&mut monitor).as_deref(), Some("asr_external_model"));
    assert_eq!(frame(&mut monitor).as_deref(), Some("asr_external_model"), "and in the frames after it");
    assert!(run.link.shutdown(support::TIMEOUT));
}

/// Draws the setup over a running core, as the settings window does.
struct Host {
    applied_language: String,
    first_run: FirstRun,
    monitor: SetupMonitor,
    link: Arc<CoreLink>,
    theme: SegalTheme,
    outcomes: Vec<Outcome>,
}

impl Host {
    fn config(&self) -> &Config {
        self.link.backend().core().config()
    }
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let before = astarot_i18n::language();
        let theme = self.theme;
        let link = Arc::clone(&self.link);
        self.first_run.poll(&link, true);
        let found = Found::default();
        let config = link.backend().core().config();
        let poll_vrchat = self.first_run.is_open() && self.first_run.step() == Step::Prepare;
        self.monitor.poll(&link, config, std::time::Instant::now(), poll_vrchat);
        let progress = self.monitor.evaluate(config, &found);
        let outcome = self.first_run.show(ui, &theme, config, Some(&link), &found, &progress);
        assert_eq!(astarot_i18n::language(), before, "a selector must not preview an unconfirmed language");
        astarot_ui::settings::apply_saved_language(ui, config, &mut self.applied_language);
        if outcome != Outcome::default() {
            self.outcomes.push(outcome);
        }
    }
}

#[test]
fn the_ticked_display_settings_and_done_are_saved_by_the_core() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["USAGE_ENVIRONMENT"] = json!("vr");
        settings["OVERLAY_SMALL_LOG"] = json!(false);
    });
    run.ready();
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    let mut first_run = FirstRun::new();
    first_run.open();
    let applied_language = run.link.backend().core().config().read(keys::UI_LANGUAGE);
    let host = Host { applied_language, first_run, monitor: SetupMonitor::new(), link: Arc::clone(&run.link), theme, outcomes: Vec::new() };
    let mut stage = Stage::new(host, theme.to_cpui_theme(), 900.0, 1400.0);
    stage.frames_until("the flags are read", |stage| stage.app.first_run.is_suggested());

    // In VR, with its captions off: those captions are offered. Ticked, "Next" turns them on.
    let words = tr!(text::uses::DISPLAY_DEFAULTS, items = text::uses::display_default::VR_CAPTIONS.to_string()).to_string();
    stage.click(Role::CheckBox, &words);
    stage.click(Role::Button, &text::uses::NEXT.to_string());
    stage.frames_until("the core turns the captions in VR on", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG));
    assert_eq!(stage.app.first_run.step(), Step::Prepare);
    assert_eq!(run.read("first_run_setup"), json!(true), "the suggestion stands until Done");

    // "Done" ends the suggestion and turns nothing else on.
    stage.click(Role::Button, &text::DONE.to_string());
    eventually("the core ends the suggestion", || run.read("first_run_setup") == json!(false));
    assert!(!stage.app.first_run.is_open());
    assert_eq!(run.read("first_run_setup_auto_open"), json!(false));
    assert!(run.link.shutdown(support::TIMEOUT));
}

#[test]
fn choosing_a_language_in_first_run_switches_the_screen_at_once() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    let mut first_run = FirstRun::new();
    first_run.open();
    let applied_language = run.link.backend().core().config().read(keys::UI_LANGUAGE);
    let host = Host { applied_language, first_run, monitor: SetupMonitor::new(), link: Arc::clone(&run.link), theme, outcomes: Vec::new() };
    let mut stage = Stage::new(host, theme.to_cpui_theme(), 900.0, 1400.0);
    stage.frames_until("language radios are ready", |stage| {
        stage.find(Role::RadioButton, "日本語").is_some_and(|node| !node.is_disabled())
    });

    stage.click(Role::RadioButton, "日本語");
    stage.frames_until("the saved language reaches the screen", |stage| {
        stage.app.config().read(keys::UI_LANGUAGE) == "ja" && stage.app.applied_language == "ja"
    });
    assert_eq!(astarot_i18n::language(), "ja");
    let ja_next = astarot_i18n::keys::first_run_setup::uses::NEXT.to_string();
    stage.frames_until("step 1 switches to Japanese immediately", |stage| stage.find(Role::Button, &ja_next).is_some());
    assert!(!stage.says("再起動すると"), "no restart-later notice is shown");
    assert!(run.link.shutdown(support::TIMEOUT));
}

/// In a window that becomes too narrow, the languages move under their heading. The keyboard stays
/// on the one it was on.
#[test]
fn a_language_keeps_the_keyboard_when_the_window_becomes_narrow() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let theme = SegalTheme::lilac().with_reduced_motion(true).with_ui_scaling(125);
    let mut first_run = FirstRun::new();
    first_run.open();
    let applied_language = run.link.backend().core().config().read(keys::UI_LANGUAGE);
    let host = Host { applied_language, first_run, monitor: SetupMonitor::new(), link: Arc::clone(&run.link), theme, outcomes: Vec::new() };
    let mut stage = Stage::new(host, theme.to_cpui_theme(), 900.0, 1400.0);
    stage.frames_until("language radios are ready", |stage| {
        stage.find(Role::RadioButton, "English").is_some_and(|node| !node.is_disabled())
    });
    let under_its_heading = |stage: &Stage<Host>| {
        let heading = stage.node(Role::Heading, "1. UI Language / 言語").bounds().expect("bounds");
        stage.node(Role::RadioButton, "English").bounds().expect("bounds").y0 >= heading.y1
    };
    let english = Some((Role::RadioButton, "English".to_owned()));

    stage.click(Role::RadioButton, "English");
    assert_eq!((under_its_heading(&stage), stage.focused()), (false, english.clone()));

    for (width, under) in [(420.0, true), (900.0, false)] {
        stage.target = cpui::Offscreen::new(width, 1400.0, 1.0).expect("offscreen");
        stage.frames(3);
        assert_eq!((under_its_heading(&stage), stage.focused()), (under, english.clone()), "{width} px");
    }
    assert!(run.link.shutdown(support::TIMEOUT));
}

mod walkthrough {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use astarot_app::start_realtime_controller;
    use astarot_core::config::{Environment, Platform as CorePlatform, keys};
    use astarot_core::controller::Services;
    use astarot_core::controller::messages::{Recognized, Source as Heard};
    use astarot_core::controller::messages::plan::node_values::{NodeValue, Saved};
    use astarot_audio_routing::graph::Endpoint;
    use astarot_audio_routing::platform::AudioPlatform;
    use astarot_transcription::capture::{
        Capture, CaptureError, CapturePlatform, Code as CaptureCode, OnAudio, OnError,
        Source as CaptureSource, Target as CaptureTarget,
    };
    use astarot_i18n::keys::config_page::device::mic_host_device;
    use astarot_i18n::keys::cpui::first_run as own_text;
    use astarot_i18n::keys::cpui::safeguard;
    use astarot_i18n::keys::first_run_setup as text;
    use astarot_overlay::{OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec};
    use astarot_platform::{AppCommand, Platform};
    use astarot_ui::RealtimeController;
    use astarot_ui::first_run::Step;
    use astarot_ui::settings::SettingsApp;
    use astarot_ui::settings_frame::PageId;
    use astarot_ui::setup_progress::{ReadinessSource, SetupStepId, StepStatus};
    use cpui::accesskit::Role;
    use cpui::{Context, Offscreen, Rect};
    use segal_cpui::{FontConfig, FontStrategy};
    use serde_json::json;

    use super::support;

    #[derive(Default)]
    struct OverlayRecord {
        open: BTreeMap<OverlayKind, OverlayWindowSpec>,
        updates: usize,
    }

    struct RecordingOverlay {
        state: Arc<Mutex<OverlayRecord>>,
    }

    impl OverlayBackend for RecordingOverlay {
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

        fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            let mut st = self.state.lock().unwrap();
            st.open.insert(spec.kind, spec.clone());
            st.updates += 1;
            Ok(())
        }

        fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            let mut st = self.state.lock().unwrap();
            if !st.open.contains_key(&spec.kind) {
                return Err(OverlayError::NotOpen(spec.kind));
            }
            st.open.insert(spec.kind, spec.clone());
            st.updates += 1;
            Ok(())
        }

        fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
            let mut st = self.state.lock().unwrap();
            let Some(spec) = st.open.get_mut(&kind) else {
                return Err(OverlayError::NotOpen(kind));
            };
            spec.click_through = enabled;
            Ok(())
        }

        fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
            let mut st = self.state.lock().unwrap();
            st.open.remove(&kind);
            Ok(())
        }

        fn is_open(&self, kind: OverlayKind) -> bool {
            self.state.lock().unwrap().open.contains_key(&kind)
        }

        fn supports_caption_glyph_rendering(&self) -> bool {
            true
        }
    }

    /// The button of the settings' menu, which this window is too narrow to keep beside the page.
    fn menu_button() -> String {
        astarot_i18n::keys::config_page::SIDE_MENU_LABEL.to_string()
    }

    struct AppStage {
        ctx: Context,
        target: Offscreen,
        app: SettingsApp,
        start: Instant,
        ms: u64,
    }

    impl AppStage {
        fn new(app: SettingsApp, width: f32, height: f32, font_config: &FontConfig) -> Self {
            let font_set = font_config.to_cpui_font_set();
            let mut ctx = Context::new(app.theme().to_cpui_theme());
            ctx.set_window_focused(true);
            let target = Offscreen::with_fonts(width, height, 1.0, &font_set).expect("offscreen");
            Self { ctx, target, app, start: Instant::now(), ms: 0 }
        }

        fn frame(&mut self) {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.app);
        }

        fn frames(&mut self, count: u32) {
            for _ in 0..count {
                self.frame();
            }
        }

        fn until(&mut self, what: &str, mut cond: impl FnMut(&mut Self) -> bool) {
            let deadline = Instant::now() + support::TIMEOUT;
            while Instant::now() < deadline {
                self.frame();
                if cond(self) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{what} did not happen within {:?}", support::TIMEOUT);
        }

        fn find(&self, role: Role, label: &str) -> Option<cpui::accesskit::Node> {
            self.ctx
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, n)| n.role() == role && n.label() == Some(label))
                .map(|(_, n)| n)
        }

        fn says(&self, needle: &str) -> bool {
            self.ctx.accessibility().nodes.iter().any(|(_, n)| {
                [n.label(), n.value(), n.description()]
                    .into_iter()
                    .flatten()
                    .any(|t| t.contains(needle))
            })
        }

        /// Opens the settings' menu, looks for "First-run setup" in it and closes it again.
        fn menu_offers_setup(&mut self) -> bool {
            self.click(Role::Button, &menu_button());
            let offers = self.find(Role::Button, &text::TITLE.to_string()).is_some();
            self.click(Role::Button, &menu_button());
            offers
        }

        fn click(&mut self, role: Role, label: &str) {
            let node = self.find(role, label).unwrap_or_else(|| {
                let buttons: Vec<String> = self
                    .ctx
                    .accessibility()
                    .nodes
                    .iter()
                    .filter(|(_, n)| n.role() == role)
                    .filter_map(|(_, n)| n.label().map(str::to_owned))
                    .collect();
                panic!("no {role:?} named {label:?}; available: {buttons:?}");
            });
            let b = node.bounds().expect("bounds");
            let r = Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
            self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
            self.frame();
            (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
            self.frame();
            (self.ctx.input.released, self.ctx.input.down) = (true, false);
            self.frame();
            self.ctx.input.pointer = None;
            self.frames(3);
        }
    }

    fn test_services() -> Services {
        let mut services = support::services();
        services.ops.telemetry_forced_off = Arc::new(|| true);
        services
    }

    fn env_for(dir: &std::path::Path, platform: CorePlatform) -> Environment {
        Environment {
            version: "0.10.0-beta.1".to_string(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            platform,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        }
    }

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("repo root")
            .to_path_buf()
    }

    struct SilentCapture;

    struct SilentStream;
    impl Capture for SilentStream {
        fn request_stop(&self) {}
        fn stop(&mut self) -> bool {
            true
        }
    }

    impl CapturePlatform for SilentCapture {
        fn open(
            &self,
            _: CaptureSource,
            _: &CaptureTarget,
            _: Duration,
            _: OnAudio,
            _: OnError,
        ) -> Result<Box<dyn Capture>, CaptureError> {
            Ok(Box::new(SilentStream))
        }

        fn endpoints(&self, _: CaptureSource) -> Result<Vec<(Endpoint, String)>, CaptureError> {
            Ok(Vec::new())
        }

        fn default_endpoint(&self, _: CaptureSource) -> Result<Endpoint, CaptureError> {
            Err(CaptureCode::RealtimeDefaultEndpointMissing.into())
        }
    }

    #[test]
    fn empty_profile_walkthrough_reaches_captions_without_dead_ends() {
        let _language = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().expect("empty config dir");
        assert!(!dir.path().join("config.json").exists(), "starts from a completely empty config directory");

        let overlay_state = Arc::new(Mutex::new(OverlayRecord::default()));
        let overlay: Box<dyn OverlayBackend> = Box::new(RecordingOverlay { state: Arc::clone(&overlay_state) });

        let mut services = test_services();
        // An empty VR font library makes the missing-font notice independent of the host.
        services.vr.fonts = Arc::new(|_| Arc::new(astarot_core::vr_overlay::fonts::FontLibrary::only(Vec::new())));
        services.audio = Arc::new(support::TwoOfEach);
        services.transcription.capture = Arc::new(|_| Arc::new(SilentCapture) as Arc<dyn CapturePlatform>);
        services.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at("http://127.0.0.1:1");

        // Start real in-process core + realtime controller from the empty folder (Windows platform
        // keeps UI_LANGUAGE deterministic "en" regardless of host LANG while still exercising
        // empty-profile onboarding).
        let realtime = start_realtime_controller(
            env_for(dir.path(), CorePlatform::Windows),
            true,
            Some(services),
            Ok(overlay),
        );
        let config = realtime.config();
        let platform = Platform::noop("0.10.0-beta.1", true);
        let commands = Arc::clone(&platform.commands);
        let font_config = FontConfig::default();
        let app = SettingsApp::new(Arc::clone(&config), platform, font_config.clone())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut stage = AppStage::new(app, 900.0, 1400.0, &font_config);

        // 1. Wait for core ready and telemetry notice, then settle telemetry notice ("Decide later").
        stage.until("core is ready", |s| s.app.realtime().is_some_and(|r| r.link().is_ready()));
        let decide_later = astarot_i18n::keys::telemetry_notice::LATER.to_string();
        stage.until("telemetry notice opens or first-run auto-opens", |s| {
            s.find(Role::Button, &decide_later).is_some() || s.app.first_run_mut().is_open()
        });
        if stage.find(Role::Button, &decide_later).is_some() {
            stage.click(Role::Button, &decide_later);
        }

        // 2. First-run setup auto-opens on Step 1.
        stage.until("first-run setup auto-opens on Step 1", |s| {
            s.app.first_run_mut().is_open() && s.app.first_run_mut().step() == Step::Uses
        });
        stage.click(Role::Button, &text::uses::NEXT.to_string());
        stage.until("Step 2 loads core feature_readiness", |s| {
            s.app.first_run_mut().step() == Step::Prepare
                && matches!(s.app.setup_monitor_mut().readiness(), ReadinessSource::Loaded(_))
        });

        // Unselected ASR engine must report asr_engine (not ready!) via core feature_readiness.
        let initial = stage.app.setup_progress();
        assert_eq!(initial.step(SetupStepId::Models).status, StepStatus::NeedsSetup);
        assert_eq!(
            stage.app.setup_monitor_mut().readiness().recognition_block().map(|b| b.reason),
            Some("asr_engine".to_string())
        );
        assert_eq!(initial.step(SetupStepId::Device).status, StepStatus::Ready);
        assert_eq!(initial.step(SetupStepId::Captions).status, StepStatus::NeedsSetup);
        assert!(stage.says(&own_text::REASON_ASR_ENGINE.to_string()));

        // 3. Follow checklist -> Speech recognition (ASR) page -> configure engine & models.
        stage.click(Role::Button, "Open the Speech recognition (ASR) page");
        assert!(!stage.app.first_run_mut().is_open());
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Transcription);
        stage.frames(3);
        // The page says so too, without sending the user to the page they are on.
        assert!(stage.says(&own_text::REASON_ASR_ENGINE.to_string()));
        assert!(!stage.says(&astarot_i18n::keys::main_page::switch_blocked::ASR_ENGINE.to_string()));
        // Contextual bridges to VRChat / Captions, Back to setup, and the permanent menu entry exist.
        assert!(stage.find(Role::Button, "Open the Captions and VR page").is_some());
        assert!(stage.find(Role::Button, &safeguard::RETURN_SETUP.to_string()).is_some());
        assert!(stage.menu_offers_setup());

        // Simulate applying SpeechCpp with local model + VAD GGUF files (no large model download).
        let mock_asr = dir.path().join("mock-asr.gguf");
        let mock_vad = dir.path().join("mock-vad.gguf");
        std::fs::write(&mock_asr, b"GGUFtest").expect("write mock asr gguf");
        std::fs::write(&mock_vad, b"GGUFtest").expect("write mock vad gguf");
        config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("SpeechCpp".to_string())).unwrap();
        config.update("REALTIME_ASR_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["server"] = json!("bundled");
            next
        });
        config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["asr"]["model"] = json!(mock_asr.to_string_lossy());
            next["profiles"]["asr"]["vad_model"] = json!(mock_vad.to_string_lossy());
            next
        });
        // Trigger core readiness push and wait until core reports transcription_send ready.
        let _ = realtime.link().request_command(astarot_core::dispatch::CoreCommand::SetSelectedTranscriptionEngine(
            astarot_core::protocol::input::Text("SpeechCpp".into()),
        ));
        stage.until("core readiness marks speech recognition ready", |s| {
            s.app.setup_monitor_mut().readiness().is_ready(astarot_ui::Feature::MicInput) == Some(true)
        });
        // Even after ASR is ready, BOTH "Back to setup" and the menu's "First-run setup" remain!
        assert!(stage.find(Role::Button, &safeguard::RETURN_SETUP.to_string()).is_some());
        assert!(stage.menu_offers_setup());

        // 4. Return to checklist -> Translation -> configure a ready translator (no download needed).
        stage.click(Role::Button, &safeguard::RETURN_SETUP.to_string());
        assert!(stage.app.first_run_mut().is_open() && stage.app.first_run_mut().step() == Step::Prepare);
        stage.click(Role::Button, "Open the Translation page");
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Translation);
        // Simulate local translation model being installed on disk for the selected weight.
        let weight: String = config.read(keys::CTRANSLATE2_WEIGHT_TYPE);
        config.update("SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT", |saved| {
            let mut next = saved.clone();
            next[&weight] = json!(true);
            next
        });
        let _ = realtime.link().request_command(astarot_core::dispatch::CoreCommand::GetFeatureReadiness);
        stage.app.setup_monitor_mut().retry_readiness(realtime.link());
        stage.until("Models step becomes Ready", |s| {
            s.app.setup_progress().step(SetupStepId::Models).status == StepStatus::Ready
        });

        // 5. Return -> Device -> confirm microphone list and switch to Mic B via core endpoint.
        stage.click(Role::Button, &safeguard::RETURN_SETUP.to_string());
        stage.click(Role::Button, &own_text::STEP_DEVICE.to_string());
        stage.click(Role::Button, "Open the Device page");
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Device);
        let _ = realtime.link().request_command(astarot_core::dispatch::CoreCommand::SetSwitch {
            switch: astarot_core::dispatch::CoreSwitch::AutoMicSelect,
            enabled: false,
        });
        let _ = realtime.link().request_command(astarot_core::dispatch::CoreCommand::SetSelectedMicDevice(
            Some(astarot_core::protocol::input::DeviceNameInput("Mic B".into())),
        ));
        stage.until("Mic B is selected and Device step stays Ready", |s| {
            config.read(keys::SELECTED_MIC_DEVICE) == "Mic B"
                && s.app.setup_progress().step(SetupStepId::Device).status == StepStatus::Ready
        });

        // 6. Return -> VRChat -> verify VRChat page reachable, then bridge to Captions and VR.
        stage.click(Role::Button, &safeguard::RETURN_SETUP.to_string());
        if stage.find(Role::Button, "Open the VRChat page").is_none() {
            stage.click(Role::Button, &own_text::STEP_VRCHAT.to_string());
        }
        stage.click(Role::Button, "Open the VRChat page");
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Vrchat);
        stage.frames(3);
        // Contextual bridge from VRChat page to Captions and VR is present while captions are off.
        stage.click(Role::Button, "Open the Captions and VR page");
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Vr);
        stage.frames(2);

        // 7. Turn on desktop captions -> Captions step becomes Ready -> open control panel.
        realtime.set_caption_overlay_enabled(true);
        // The font check can finish after the switch turns on. Its notice moves the link
        // down, so wait for both before taking the click coordinates.
        let desktop = astarot_i18n::keys::config_page::vr::desktop_overlay::LABEL.to_string();
        stage.until("desktop captions enabled, Captions step Ready and font notice visible", |s| {
            s.app.setup_progress().step(SetupStepId::Captions).status == StepStatus::Ready
                && s.find(Role::Switch, &desktop).and_then(|node| node.toggled()) == Some(cpui::accesskit::Toggled::True)
                && s.says("No installed font can show")
        });
        stage.click(Role::Button, &own_text::OPEN_CONTROL_PANEL.to_string());
        let drained = commands.drain();
        assert!(
            drained.contains(&AppCommand::OpenControlPanel),
            "expected OpenControlPanel command, got {drained:?}"
        );

        // 8. Start the microphone pipeline (simulated capture + OpenAI_Whisper key in memory store)
        //    and deliver a simulated recognition result through the running core -> desktop caption
        //    overlay opens and renders it.
        config
            .update_key(keys::TRANSCRIPTION_AUTH_KEYS, "OpenAI_Whisper", Some("sk-walkthrough-test-key-0123456789"))
            .unwrap();
        config.update("SELECTABLE_TRANSCRIPTION_ENGINE_STATUS", |saved| {
            let mut next = saved.clone();
            next["OpenAI_Whisper"] = json!(true);
            next
        });
        config.write(keys::MIC_ENABLE_VAD, false).unwrap();
        config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("OpenAI_Whisper".to_string())).unwrap();
        stage.app.setup_monitor_mut().retry_readiness(realtime.link());
        stage.until("OpenAI_Whisper selected and ready", |s| {
            config.read(keys::SELECTED_TRANSCRIPTION_ENGINE).as_deref() == Some("OpenAI_Whisper")
                && s.app.setup_monitor_mut().readiness().is_ready(astarot_ui::Feature::MicInput) == Some(true)
        });
        support::caption_own_voice(realtime.backend().core());
        realtime.start_mic_pipeline();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            stage.frame();
            let s = realtime.snapshot();
            if s.mic_active && s.phase == astarot_ui::RealtimePhase::Listening {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let snap = realtime.snapshot();
        let log_tail = std::fs::read_to_string(dir.path().join("logs/process.log")).unwrap_or_default();
        assert!(
            snap.mic_active && snap.phase == astarot_ui::RealtimePhase::Listening,
            "microphone pipeline did not enter Listening: {snap:?}\nlog:\n{log_tail}"
        );
        let core = realtime.link().backend().core();
        core.deliver_transcription(
            Heard::Mic,
            Recognized {
                text: "Walkthrough caption ok".into(),
                language: Some("English".into()),
                ..Recognized::default()
            },
            None,
        );
        stage.until("caption overlay opens after recognition delivery", |_| {
            let snap = realtime.snapshot();
            let st = overlay_state.lock().unwrap();
            snap.caption_overlay_open
                && snap.caption_updates >= 1
                && snap.latest_original == "Walkthrough caption ok"
                && st.open.contains_key(&OverlayKind::Caption)
                && st.updates >= 1
        });

        realtime.shutdown();
    }

    #[test]
    fn missing_mic_exposes_device_bridge_from_step2_and_transcription_page() {
        let _language = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().expect("empty config dir");
        let overlay: Box<dyn OverlayBackend> = Box::new(RecordingOverlay {
            state: Arc::new(Mutex::new(OverlayRecord::default())),
        });
        // NoAudio simulates a PC where no microphone is connected yet.
        let realtime = start_realtime_controller(
            env_for(dir.path(), CorePlatform::Windows),
            true,
            Some(test_services()),
            Ok(overlay),
        );
        let config = realtime.config();
        let font_config = FontConfig::default();
        let app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-beta.1", true), font_config.clone())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut stage = AppStage::new(app, 900.0, 1400.0, &font_config);
        stage.until("core ready", |s| s.app.realtime().is_some_and(|r| r.link().is_ready()));
        let decide_later = astarot_i18n::keys::telemetry_notice::LATER.to_string();
        stage.until("notice or setup opens", |s| {
            s.find(Role::Button, &decide_later).is_some() || s.app.first_run_mut().is_open()
        });
        if stage.find(Role::Button, &decide_later).is_some() {
            stage.click(Role::Button, &decide_later);
        }
        stage.until("Step 1 opens", |s| s.app.first_run_mut().is_open());
        stage.click(Role::Button, &text::uses::NEXT.to_string());
        stage.until("Step 2 readiness loaded", |s| {
            matches!(s.app.setup_monitor_mut().readiness(), ReadinessSource::Loaded(_))
        });

        assert_eq!(stage.app.setup_progress().step(SetupStepId::Device).status, StepStatus::NeedsSetup);
        stage.click(Role::Button, &own_text::STEP_DEVICE.to_string());
        assert!(stage.find(Role::Button, "Open the Device page").is_some());
        stage.click(Role::Button, &own_text::STEP_MODELS.to_string());

        // Navigating to Speech recognition also keeps a direct bridge to Device while mic is missing.
        stage.click(Role::Button, "Open the Speech recognition (ASR) page");
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Transcription);
        stage.frames(3);
        assert!(stage.says(&own_text::BRIDGE_MIC_MISSING.to_string()));
        stage.click(Role::Button, "Open the Device page");
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Device);

        realtime.shutdown();
    }

    /// The settings window of someone past the first run, over a core that is ready.
    fn returning_user(dir: &std::path::Path, audio: Arc<dyn AudioPlatform>, saved: serde_json::Value) -> (Arc<RealtimeController>, AppStage) {
        let mut settings = json!({
            "UI_LANGUAGE": "en",
            "TELEMETRY_NOTICE": 1,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
        settings.as_object_mut().unwrap().extend(saved.as_object().unwrap().clone());
        std::fs::write(dir.join("config.json"), settings.to_string()).unwrap();
        let mut services = test_services();
        services.audio = audio;
        let overlay: Box<dyn OverlayBackend> = Box::new(RecordingOverlay { state: Arc::default() });
        let realtime = start_realtime_controller(env_for(dir, CorePlatform::Windows), true, Some(services), Ok(overlay));
        let font_config = FontConfig::default();
        let app = SettingsApp::new(realtime.config(), Platform::noop("0.10.0-beta.1", true), font_config.clone())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut stage = AppStage::new(app, 900.0, 1400.0, &font_config);
        stage.until("core is ready", |s| s.app.realtime().is_some_and(|r| r.link().is_ready()));
        (realtime, stage)
    }

    #[test]
    fn a_chosen_mic_that_is_unplugged_is_not_shown_as_ready() {
        let _language = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().expect("config dir");
        let (realtime, mut stage) = returning_user(dir.path(), Arc::new(support::TwoOfEach), json!({
            "AUTO_MIC_SELECT": false,
            "SELECTED_MIC_HOST": support::AUDIO_SYSTEM,
            "SELECTED_MIC_DEVICE": "Mic C",
        }));
        assert_eq!(realtime.config().read(keys::SELECTED_MIC_DEVICE), "Mic C", "the core keeps the choice");
        assert_eq!(stage.app.setup_progress().step(SetupStepId::Device).status, StepStatus::NeedsSetup);

        stage.click(Role::Button, &menu_button());
        stage.click(Role::Button, &text::TITLE.to_string());
        stage.click(Role::Button, &text::uses::NEXT.to_string());
        assert!(stage.says(&own_text::MIC_ABSENT.to_string()));
        stage.click(Role::Button, &own_text::STEP_DEVICE.to_string());
        assert!(stage.says(&text::found::MIC_MISSING.to_string()));
        assert!(!stage.says("Mic C"));
        stage.click(Role::Button, &own_text::STEP_MODELS.to_string());

        stage.click(Role::Button, "Open the Speech recognition (ASR) page");
        stage.frames(3);
        assert!(stage.says(&mic_host_device::DISCONNECTED.to_string()));
        assert!(!stage.says(&own_text::BRIDGE_MIC_MISSING.to_string()), "a microphone is selected");
        stage.click(Role::Button, "Open the Device page");
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Device);

        realtime.shutdown();
    }

    #[test]
    fn the_setup_asks_for_the_speaker_where_the_uses_listen() {
        let _language = astarot_i18n::testing::use_language("en");
        let device_step = |audio: Arc<dyn AudioPlatform>, saved: serde_json::Value| {
            let dir = tempfile::tempdir().expect("config dir");
            let (realtime, mut stage) = returning_user(dir.path(), audio, saved);
            let status = stage.app.setup_progress().step(SetupStepId::Device).status;
            stage.app.first_run_mut().open_checklist();
            stage.frames(3);
            if stage.find(Role::Button, "Open the Device page").is_none() {
                stage.click(Role::Button, &own_text::STEP_DEVICE.to_string());
            }
            let said = ["Speaker: Speaker A", "Speaker: Headset", "Speaker: None found. Connect speakers or headphones. You can also choose them in Settings → Device."]
                .map(|words| stage.says(words));
            realtime.shutdown();
            (status, said)
        };
        let listens = json!({ "USAGE_PRESETS": ["accessibility"] });
        let unplugged = json!({
            "USAGE_PRESETS": ["accessibility"],
            "AUTO_SPEAKER_SELECT": false,
            "SELECTED_SPEAKER_DEVICE": "Headset",
            "SELECTED_SPEAKER_DEVICE_ID": "pipewire:gone",
        });
        let own_input = json!({
            "USAGE_PRESETS": ["accessibility"],
            "REALTIME_ASR_SETTINGS": { "speaker": { "follow_devices": false } },
        });
        assert_eq!(
            [
                device_step(Arc::new(support::TwoOfEach), listens.clone()),
                device_step(Arc::new(support::NoAudio), listens),
                device_step(Arc::new(support::TestAudio::PipeWireSpeaker), unplugged),
                device_step(Arc::new(support::NoAudio), own_input),
                device_step(Arc::new(support::TwoOfEach), json!({ "USAGE_PRESETS": ["voice_changer"], "USAGE_ENVIRONMENT": "both" })),
            ],
            [
                (StepStatus::Ready, [true, false, false]),
                (StepStatus::NeedsSetup, [false, false, true]),
                (StepStatus::NeedsSetup, [false, false, true]),
                (StepStatus::Ready, [false; 3]),
                (StepStatus::Ready, [false; 3]),
            ],
            "a speaker, no speaker, the chosen one unplugged, an input of Listening's own, a use that does not listen"
        );
    }

    /// The core listens to a device a node of the applied workflow holds before an input of speech
    /// recognition's own.
    #[test]
    fn the_setup_asks_for_the_device_of_the_workflows_node_and_not_for_recognitions_own() {
        let _language = astarot_i18n::testing::use_language("en");
        for node_id in ["in.mic", "in.speaker"] {
            let dir = tempfile::tempdir().expect("config dir");
            let saved = json!({ "USAGE_PRESETS": ["translation"], "REALTIME_ASR_SETTINGS": own_inputs() });
            let (realtime, stage) = returning_user(dir.path(), Arc::new(support::NoAudio), saved);
            let core = realtime.backend().core();
            let mut plan = core.default_project().duplicate("Headset".into());
            let default_device = Saved { auto: true, ..Saved::default() };
            assert!(plan.graph.nodes.iter_mut().find(|node| node.id == node_id).unwrap().set_own(&NodeValue::Capture(default_device)));
            let plan = core.save_project(plan).unwrap();
            for (project, status) in [(plan, StepStatus::NeedsSetup), (core.default_project(), StepStatus::Ready)] {
                assert!(core.select_project(project, core.delivery_epoch()));
                assert_eq!(stage.app.setup_progress().step(SetupStepId::Device).status, status, "{node_id}: {status:?}");
            }
            realtime.shutdown();
        }
    }

    /// Speech recognition with a microphone and a speaker of its own, as 0.8 saved them.
    fn own_inputs() -> serde_json::Value {
        json!({ "mic": { "follow_devices": false }, "speaker": { "follow_devices": false } })
    }

    /// Speech recognition does not open the Device page's microphone where it has its own, and the
    /// voice changer still does.
    #[test]
    fn the_setup_asks_for_the_device_pages_microphone_only_where_something_hears_it() {
        let _language = astarot_i18n::testing::use_language("en");
        let look = |audio: Arc<dyn AudioPlatform>, saved: serde_json::Value| {
            let dir = tempfile::tempdir().expect("config dir");
            let (realtime, mut stage) = returning_user(dir.path(), audio, saved);
            stage.app.settings_frame_mut().open_page(PageId::Transcription);
            stage.frames(3);
            let warned = stage.says(&own_text::BRIDGE_MIC_MISSING.to_string());
            stage.app.first_run_mut().open_checklist();
            stage.frames(3);
            if stage.find(Role::Button, "Open the Device page").is_none() {
                stage.click(Role::Button, &own_text::STEP_DEVICE.to_string());
            }
            let said = ["Microphone: Mic A".to_owned(), format!("Microphone: {}", text::found::MIC_MISSING)].map(|words| stage.says(&words));
            realtime.shutdown();
            (said, warned)
        };
        let uses = |uses: &[&str], own: bool| {
            let realtime = if own { own_inputs() } else { json!({}) };
            json!({ "USAGE_PRESETS": uses, "USAGE_ENVIRONMENT": "both", "REALTIME_ASR_SETTINGS": realtime })
        };
        let none = || Arc::new(support::NoAudio);
        assert_eq!(
            [
                look(none(), uses(&["translation"], false)),
                look(none(), uses(&["translation"], true)),
                look(Arc::new(support::TwoOfEach), uses(&["translation"], true)),
                look(none(), uses(&["translation", "voice_changer"], true)),
                look(Arc::new(support::TwoOfEach), uses(&["translation", "voice_changer"], true)),
                look(none(), uses(&["voice_changer"], true)),
            ],
            [
                ([false, true], true),
                ([false, false], false),
                ([false, false], false),
                ([false, true], false),
                ([true, false], false),
                ([false, true], false),
            ],
            "(the checklist names it, the checklist finds none), the Speech recognition page warns"
        );
    }

    /// While the setup is suggested, a page leads on to VRChat and the captions only for a use that
    /// has them.
    #[test]
    fn a_page_leads_on_only_to_what_the_uses_have() {
        let _language = astarot_i18n::testing::use_language("en");
        let leads = |uses: &str| {
            let dir = tempfile::tempdir().expect("config dir");
            let (realtime, mut stage) = returning_user(dir.path(), Arc::new(support::TwoOfEach), json!({ "USAGE_PRESETS": [uses], "USAGE_ENVIRONMENT": "both" }));
            stage.until("the setup is suggested", |s| s.app.first_run_mut().is_suggested());
            let found = [PageId::Device, PageId::Transcription].map(|page| {
                stage.app.settings_frame_mut().open_page(page);
                stage.frames(3);
                ["Open the VRChat page", "Open the Captions and VR page"].map(|way| stage.find(Role::Button, way).is_some())
            });
            realtime.shutdown();
            found
        };
        assert_eq!(
            ["translation", "accessibility", "voice_changer"].map(leads),
            [[[true, true]; 2], [[false, true]; 2], [[false, false]; 2]],
            "from the Device page and the Speech recognition page: (to VRChat, to the captions)"
        );
    }

    #[test]
    fn a_missing_virtual_cable_is_not_told_as_a_missing_mic() {
        let _language = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().expect("config dir");
        let (realtime, mut stage) = returning_user(dir.path(), Arc::new(support::TestAudio::TwoOfEachWithoutCable), json!({}));
        stage.until("the missing cable is found out", |s| {
            s.app.setup_progress().step(SetupStepId::Device).status == StepStatus::NeedsSetup
        });

        stage.app.settings_frame_mut().open_page(PageId::Transcription);
        stage.frames(3);
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Transcription);
        assert!(!stage.says(&own_text::BRIDGE_MIC_MISSING.to_string()));

        realtime.shutdown();
    }

    /// Listening may have a recognition model of its own, so it can miss a file that Mic input has.
    #[test]
    fn the_setup_asks_for_the_recognition_model_of_every_source_the_uses_need() {
        let _language = astarot_i18n::testing::use_language("en");
        let words = astarot_i18n::keys::main_page::switch_blocked::ASR_MODEL_INVALID;
        let recognition_without = |gone: &str, uses: &str| {
            let dir = tempfile::tempdir().expect("config dir");
            let files = ["model", "listening_model", "vad_model"].map(|field| {
                let file = dir.path().join(format!("{field}.gguf"));
                if field != gone {
                    std::fs::write(&file, b"GGUFtest").expect("write the model file");
                }
                (field.to_owned(), json!(file.to_string_lossy()))
            });
            let (realtime, mut stage) = returning_user(dir.path(), Arc::new(support::TwoOfEach), json!({
                "USAGE_PRESETS": [uses],
                "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": serde_json::Map::from_iter(files) } },
            }));
            stage.until("the core says what is missing", |s| {
                matches!(s.app.setup_monitor_mut().readiness(), ReadinessSource::Loaded(_))
            });
            let recognition = stage.app.setup_progress().features[0].status;
            stage.app.settings_frame_mut().open_page(PageId::Transcription);
            stage.frames(3);
            let page_names_listening = stage.says(&format!("Listening: {words}"));
            realtime.shutdown();
            (recognition, page_names_listening)
        };
        assert_eq!(recognition_without("nothing", "translation"), (StepStatus::Ready, false));
        assert_eq!(recognition_without("listening_model", "translation"), (StepStatus::NeedsSetup, true));
        assert_eq!(recognition_without("listening_model", "accessibility"), (StepStatus::NeedsSetup, true));
        assert_eq!(recognition_without("model", "accessibility"), (StepStatus::Ready, false), "this use only listens");
    }

    #[test]
    fn existing_profile_does_not_auto_open_and_the_menu_reopens_after_done() {
        let _language = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().expect("existing config dir");
        std::fs::write(
            dir.path().join("config.json"),
            json!({
                "UI_LANGUAGE": "en",
                "TELEMETRY_NOTICE": 1,
                "OSC_QUERY": false,
                "CHECK_SOFTWARE_UPDATES": false,
                "SEND_MESSAGE_TO_VRC": false,
            })
            .to_string(),
        )
        .unwrap();

        let overlay: Box<dyn OverlayBackend> = Box::new(RecordingOverlay {
            state: Arc::new(Mutex::new(OverlayRecord::default())),
        });
        let realtime = start_realtime_controller(
            env_for(dir.path(), CorePlatform::Linux),
            true,
            Some(test_services()),
            Ok(overlay),
        );
        let config = realtime.config();
        let font_config = FontConfig::default();
        let app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-beta.1", true), font_config.clone())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        // High enough for every step of the setup, down to its last button.
        let mut stage = AppStage::new(app, 900.0, 1800.0, &font_config);

        stage.until("core is ready", |s| s.app.realtime().is_some_and(|r| r.link().is_ready()));
        for _ in 0..15 {
            stage.frame();
            std::thread::sleep(Duration::from_millis(10));
        }
        // Existing user: never auto-opens, stays on the first page of the settings, language untouched.
        assert!(!stage.app.first_run_mut().is_open());
        assert_eq!(stage.app.settings_frame_mut().page(), PageId::Appearance);
        assert_eq!(config.read(keys::UI_LANGUAGE), "en");

        // Reopen from the permanent menu entry -> advance to Step 2 -> click "End setup guide".
        stage.click(Role::Button, &menu_button());
        stage.click(Role::Button, &text::TITLE.to_string());
        assert!(stage.app.first_run_mut().is_open());
        assert_eq!(stage.app.first_run_mut().step(), Step::Uses);
        stage.click(Role::Button, &text::uses::NEXT.to_string());
        assert_eq!(stage.app.first_run_mut().step(), Step::Prepare);
        stage.click(Role::Button, &text::DONE.to_string());
        stage.until("first_run_setup_pending turns false", |_| !config.read(keys::FIRST_RUN_SETUP_PENDING));
        assert!(!stage.app.first_run_mut().is_open());

        // Even after Done, the menu can still reopen First-run setup. It closed as the setup opened.
        stage.click(Role::Button, &menu_button());
        stage.click(Role::Button, &text::TITLE.to_string());
        assert!(stage.app.first_run_mut().is_open());

        realtime.shutdown();
    }

    #[test]
    #[ignore = "requires ASTAROT_FIRST_RUN_SHOTS_DIR"]
    fn capture_first_run_state_screenshots() {
        let folder = PathBuf::from(std::env::var("ASTAROT_FIRST_RUN_SHOTS_DIR").expect("set ASTAROT_FIRST_RUN_SHOTS_DIR"));
        std::fs::create_dir_all(&folder).expect("create shots dir");
        let bundled_font = repo_root().join("fonts").join("NotoSansJP[wght].ttf");
        assert!(bundled_font.is_file(), "bundled font missing: {}", bundled_font.display());

        let save_shot = |name: &str, target: &Offscreen| {
            let pic = target.snapshot();
            let rgba: Vec<u8> = pic
                .pixels
                .iter()
                .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 0xff])
                .collect();
            let img = image::RgbaImage::from_raw(pic.width, pic.height, rgba).expect("rgba image");
            let path = folder.join(format!("{name}.png"));
            img.save(&path).expect("save png");
            println!("wrote {}", path.display());
        };

        let make_stage = |lang: &str, saved: Option<serde_json::Value>, height: f32| {
            let dir = tempfile::tempdir().expect("tempdir");
            if let Some(json) = saved {
                std::fs::write(dir.path().join("config.json"), json.to_string()).unwrap();
            }
            let overlay: Box<dyn OverlayBackend> = Box::new(RecordingOverlay {
                state: Arc::new(Mutex::new(OverlayRecord::default())),
            });
            let realtime = start_realtime_controller(
                env_for(dir.path(), CorePlatform::Windows),
                true,
                Some(test_services()),
                Ok(overlay),
            );
            let config = realtime.config();
            config.write(keys::UI_LANGUAGE, lang.to_string()).unwrap();
            let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile {
                path: bundled_font.clone(),
                fallback_os: true,
            });
            let app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.10.0-beta.1", true), font_config.clone())
                .with_realtime(Arc::clone(&realtime))
                .with_close_config_on_exit(false)
                .with_bench_disabled();
            let mut stage = AppStage::new(app, 870.0, height, &font_config);
            stage.until("core ready", |s| s.app.realtime().is_some_and(|r| r.link().is_ready()));
            (dir, realtime, stage)
        };

        // 1. Unconfigured (ja) - Step 2 checklist (fresh install default: translation use)
        {
            let _language = astarot_i18n::testing::use_language("ja");
            let (_dir, realtime, mut stage) = make_stage("ja", Some(json!({ "TELEMETRY_NOTICE": 1, "UI_LANGUAGE": "ja", "USAGE_PRESETS": ["translation"], "USAGE_ENVIRONMENT": "both", "FIRST_RUN_SETUP_PENDING": true, "FIRST_RUN_SETUP_AUTO_OPEN": false })), 860.0);
            stage.app.setup_monitor_mut().set_for_test(
                ReadinessSource::Loaded(json!({
                    "translation": { "ready": false, "reason": "translation_model", "action": "translation" },
                    "transcription_send": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                    "transcription_receive": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                    "ocr": { "ready": false, "reason": "ocr_models", "action": "ocr_models" },
                    "tts": { "ready": false, "reason": "tts_source", "action": "tts" },
                    "rvc": { "ready": false, "reason": "rvc_model", "action": "rvc" },
                })),
                Some("not_found"),
            );
            stage.app.first_run_mut().open_checklist();
            stage.frames(4);
            save_shot("01-unconfigured-step2-ja", &stage.target);
            realtime.shutdown();
        }

        // 2. Waiting (ja) - Step 2 checklist while readiness & VRChat check are pending
        {
            let _language = astarot_i18n::testing::use_language("ja");
            let (_dir, realtime, mut stage) = make_stage("ja", Some(json!({ "TELEMETRY_NOTICE": 1, "UI_LANGUAGE": "ja", "USAGE_PRESETS": ["translation"], "USAGE_ENVIRONMENT": "both", "FIRST_RUN_SETUP_PENDING": true, "FIRST_RUN_SETUP_AUTO_OPEN": false, "SEND_MESSAGE_TO_VRC": true, "VRCHAT_PRESENCE_CHECK": true, "OSC_QUERY": true })), 860.0);
            stage.app.first_run_mut().open_checklist();
            stage.frames(2);
            stage.app.setup_monitor_mut().set_for_test(ReadinessSource::Waiting, None);
            stage.frames(2);
            save_shot("02-waiting-step2-ja", &stage.target);
            realtime.shutdown();
        }

        // 3. Failed (ja) - Step 2 checklist when readiness fetch fails
        {
            let _language = astarot_i18n::testing::use_language("ja");
            let (_dir, realtime, mut stage) = make_stage("ja", Some(json!({ "TELEMETRY_NOTICE": 1, "UI_LANGUAGE": "ja", "USAGE_PRESETS": ["translation"], "USAGE_ENVIRONMENT": "both", "FIRST_RUN_SETUP_PENDING": true, "FIRST_RUN_SETUP_AUTO_OPEN": false })), 860.0);
            stage.app.first_run_mut().open_checklist();
            stage.frames(2);
            stage.app.setup_monitor_mut().set_for_test(ReadinessSource::Failed, Some("not_found"));
            stage.frames(2);
            save_shot("03-failed-step2-ja", &stage.target);
            realtime.shutdown();
        }

        // 4. Transcription page showing sidebar reopen entry + feature_readiness warning + Device/VRChat/Captions bridges
        {
            let _language = astarot_i18n::testing::use_language("ja");
            let (_dir, realtime, mut stage) = make_stage("ja", Some(json!({ "TELEMETRY_NOTICE": 1, "UI_LANGUAGE": "ja", "FIRST_RUN_SETUP_PENDING": true, "FIRST_RUN_SETUP_AUTO_OPEN": false })), 654.0);
            stage.app.settings_frame_mut().open_page(PageId::Transcription);
            stage.frames(6);
            save_shot("04-transcription-bridges-ja", &stage.target);
            realtime.shutdown();
        }

        // 5. Existing profile startup (ja) - no modal, quiet pinned sidebar reopen entry
        {
            let _language = astarot_i18n::testing::use_language("ja");
            let (_dir, realtime, mut stage) = make_stage("ja", Some(json!({ "TELEMETRY_NOTICE": 1, "UI_LANGUAGE": "ja", "FIRST_RUN_SETUP_PENDING": false, "FIRST_RUN_SETUP_AUTO_OPEN": false })), 654.0);
            stage.frames(6);
            save_shot("05-existing-profile-ja", &stage.target);
            realtime.shutdown();
        }

        // 6. Unconfigured (en) - Step 2 checklist
        {
            let _language = astarot_i18n::testing::use_language("en");
            let (_dir, realtime, mut stage) = make_stage("en", Some(json!({ "TELEMETRY_NOTICE": 1, "UI_LANGUAGE": "en", "USAGE_PRESETS": ["translation"], "USAGE_ENVIRONMENT": "both", "FIRST_RUN_SETUP_PENDING": true, "FIRST_RUN_SETUP_AUTO_OPEN": false })), 860.0);
            stage.app.setup_monitor_mut().set_for_test(
                ReadinessSource::Loaded(json!({
                    "translation": { "ready": false, "reason": "translation_model", "action": "translation" },
                    "transcription_send": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                    "transcription_receive": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                    "ocr": { "ready": false, "reason": "ocr_models", "action": "ocr_models" },
                    "tts": { "ready": false, "reason": "tts_source", "action": "tts" },
                    "rvc": { "ready": false, "reason": "rvc_model", "action": "rvc" },
                })),
                Some("not_found"),
            );
            stage.app.first_run_mut().open_checklist();
            stage.frames(4);
            save_shot("06-unconfigured-step2-en", &stage.target);
            realtime.shutdown();
        }
    }
}
