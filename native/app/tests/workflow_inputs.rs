//! Turning a workflow on starts the microphone and Listening where it turns them into text (decided
//! on 2026-12-24), over a running core. The devices and the speech recognition are stand-ins.

mod support;

use std::path::Path;
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use astarot_app::start_realtime_controller;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
use astarot_core::controller::Services;
use astarot_i18n::keys::{io_flow, main_page::switch_blocked, node_graph as ng, realtime_toggle};
use astarot_i18n::tr;
use astarot_overlay::OverlayError;
use astarot_platform::{AppCommand, HotkeyId, Platform, TrayService, TrayRun, TrayState};
use astarot_test_fakes::asr::FakeAsr;
use astarot_test_fakes::transcription_capture::FakeCapture;
use astarot_transcription::capture::Source;
use astarot_ui::feature_switches::Feature;
use astarot_ui::{RealtimeController, SettingsApp};
use cpui::accesskit::{Role, Toggled};
use segal_cpui::FontConfig;
use serde_json::{Value, json};
use support::{Stage, eventually};

const MIC: &str = "alsa.mic";
const SPEAKER: &str = "alsa.speaker";
const NAME: &str = "Captions of both";

/// What the tray was last told.
#[derive(Default)]
struct Tray(Mutex<(TrayState, String, TrayRun)>);

impl Tray {
    /// The workflow in the menu with whether its microphone is on, where it has one. Stop all can be
    /// pressed while there is one.
    fn menu(&self) -> Option<(String, Option<bool>)> {
        let told = self.0.lock().unwrap();
        assert_eq!(told.2.can_stop_all, told.2.workflow.is_some());
        told.2.workflow.as_ref().map(|on| (on.name.clone(), on.mic.map(|mic| mic.on)))
    }

    /// Whether Mic input can not be pressed, as while it stops.
    fn mic_is_held(&self) -> bool {
        self.0.lock().unwrap().2.workflow.as_ref().and_then(|on| on.mic).is_some_and(|mic| !mic.can_switch)
    }

    fn icon(&self) -> (TrayState, String) {
        let told = self.0.lock().unwrap();
        (told.0, told.1.clone())
    }
}

impl TrayService for Tray {
    fn is_available(&self) -> bool {
        true
    }
    fn set_state(&self, state: TrayState) {
        self.0.lock().unwrap().0 = state;
    }
    fn set_tooltip(&self, tooltip: &str) {
        self.0.lock().unwrap().1 = tooltip.to_owned();
    }
    fn set_visible(&self, _: bool) {}
    fn set_run(&self, run: Option<TrayRun>) {
        self.0.lock().unwrap().2 = run.unwrap_or_default();
    }
}

struct Run {
    stage: Stage<SettingsApp>,
    tray: Arc<Tray>,
    realtime: Arc<RealtimeController>,
    capture: FakeCapture,
    _asr: Option<FakeAsr>,
    _dir: tempfile::TempDir,
}

impl Run {
    /// The app with one saved workflow, where every node except those of `off` is on. `model`
    /// is the one that the speech server is asked for.
    fn start(model: &str, template: WorkflowTemplate, off: &[&str]) -> Self {
        let asr = FakeAsr::start();
        let base = asr.base();
        let mut run = Self::with(template, off, |_, settings, _| {
            settings["REALTIME_ASR_SETTINGS"]["server"] = "external".into();
            settings["REALTIME_ASR_SETTINGS"]["base_url"] = base.into();
            settings["REALTIME_ASR_SETTINGS"]["model"] = model.into();
        });
        run._asr = Some(asr);
        run
    }

    /// [`Self::start`] over the speech server that the app starts by itself, here a script that
    /// never gets ready. Once stopped, it is still there while `ending` is true.
    #[cfg(unix)]
    fn bundled(ending: &Arc<AtomicBool>) -> Self {
        let held = Arc::clone(ending);
        Self::with(WorkflowTemplate::CaptionOnly, &[], |dir, settings, services| {
            let model = |name: &str| {
                let path = dir.join(format!("{name}.gguf"));
                std::fs::write(&path, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
                path.canonicalize().unwrap()
            };
            let none = json!({
                "model": "", "vad_model": "", "diarization_model": "", "listening_model": "",
                "voice_file": "", "device": "auto", "low_latency": false,
            });
            let mut asr = none.clone();
            asr["model"] = json!(model("asr"));
            asr["vad_model"] = json!(model("vad"));
            settings["SPEECH_SERVER_SETTINGS"] = json!({ "version": 1, "profiles": { "japanese": none, "multilingual": none, "asr": asr } });
            services.speech_server_launch = Arc::new(move |_| {
                let mut launch = astarot_speech_server::server::Launch::fixed(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/speech_server.sh"));
                launch.slow_end = Some(Arc::clone(&held));
                launch
            });
        })
    }

    fn with(template: WorkflowTemplate, off: &[&str], change: impl FnOnce(&Path, &mut Value, &mut Services)) -> Self {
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
        let mut settings = json!({
            "FIRST_RUN_SETUP_AUTO_OPEN": false,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
            "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "bundled", "base_url": "http://127.0.0.1:8080", "model": "", "mic": input, "speaker": input,
            },
        });
        let mut services = support::services();
        let devices = capture.clone();
        services.transcription.capture = Arc::new(move |_| Arc::new(devices.clone()));
        change(dir.path(), &mut settings, &mut services);
        std::fs::write(dir.path().join("config.json"), settings.to_string()).unwrap();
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

        let tray = Arc::new(Tray::default());
        let mut platform = Platform::noop("test", true);
        platform.tray = tray.clone();
        let app = SettingsApp::new(realtime.config(), platform, FontConfig::default())
            .with_realtime(Arc::clone(&realtime))
            .with_close_config_on_exit(false)
            .with_graph_workspace(true)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        let mut stage = Stage::new(app, theme, 1280., 800.);
        stage.frames_until("the workflow has a row", |stage| stage.find(Role::Switch, NAME).is_some());
        Self { stage, tray, realtime, capture, _asr: None, _dir: dir }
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
        // Advance past the 400 ms double-click guard (30 * 16 ms = 480 ms).
        self.stage.frames(30);
        self.stage.click(Role::Button, &io_flow::CONFIRM_STOP_ALL.to_string());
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

    /// Waits until the tray menu has this, as [`Tray::menu`] does. It is told twice a second.
    fn menu_becomes(&mut self, wanted: Option<(&str, Option<bool>)>) {
        let (tray, wanted) = (Arc::clone(&self.tray), wanted.map(|(name, mic)| (name.to_owned(), mic)));
        self.stage.frames_until("the tray menu follows", |_| tray.menu() == wanted && !tray.mic_is_held());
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

/// The server stops with the workflow, and a start is refused until it has ended.
#[cfg(unix)]
#[test]
fn a_workflow_turned_on_again_waits_for_its_speech_server_to_end() {
    let _language = astarot_i18n::testing::use_language("en");
    let ending = Arc::new(AtomicBool::new(false));
    let mut run = Run::bundled(&ending);
    let server = |realtime: &RealtimeController| realtime.backend().core().speech_servers().state()["asr"].clone();
    run.turn_on();
    let realtime = Arc::clone(&run.realtime);
    run.stage.frames_until("the microphone's server starts", |_| server(&realtime)["state"] == "preparing");
    let first = server(&realtime)["generation"].as_u64();

    ending.store(true, Ordering::SeqCst);
    run.stop_all();
    run.turn_on();
    run.stay(Duration::from_millis(500));
    assert_eq!(server(&realtime)["state"], "stopping");
    assert!(!run.stage.says(&realtime_toggle::SPEECH_SERVER_BUSY.to_string()));

    ending.store(false, Ordering::SeqCst);
    run.stage.frames_until("the server starts again", |_| {
        let now = server(&realtime);
        now["state"] == "preparing" && now["generation"].as_u64() > first
    });
    assert!(run.is_on());

    // The same where the tray menu turned only the microphone off.
    let second = server(&realtime)["generation"].as_u64();
    ending.store(true, Ordering::SeqCst);
    run.stage.app.apply_command(AppCommand::SetMicInput(false));
    run.stage.frames_until("the server is told to stop", |_| server(&realtime)["state"] == "stopping");
    run.stage.app.apply_command(AppCommand::SetMicInput(true));
    run.stay(Duration::from_millis(500));
    assert_eq!(server(&realtime)["state"], "stopping");
    assert!(!run.stage.says(&realtime_toggle::SPEECH_SERVER_BUSY.to_string()));
    run.menu_becomes(Some((NAME, Some(true))));
    ending.store(false, Ordering::SeqCst);
    run.stage.frames_until("the server starts for the third time", |_| {
        let now = server(&realtime);
        now["state"] == "preparing" && now["generation"].as_u64() > second
    });
}

#[test]
fn a_workflow_for_the_voices_of_others_starts_listening_alone() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::Listening, &[]);
    run.turn_on();
    assert_eq!(run.recording(1), [Source::Speaker]);
    assert!(!run.realtime.snapshot().mic_active);
    // The tray menu has no Mic input then, and a menu that was drawn before starts none.
    run.menu_becomes(Some((NAME, None)));
    run.stage.app.apply_command(AppCommand::SetMicInput(true));
    assert_eq!(run.recording(1), [Source::Speaker]);
}

#[test]
fn a_workflow_whose_microphone_is_off_records_nothing() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::CaptionOnly, &["tpl.mic"]);
    run.turn_on();
    run.stay(Duration::from_millis(500));
    assert_eq!(run.capture.opened(), []);
    run.menu_becomes(Some((NAME, None)));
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

/// The default workflow runs with its chatbox off, which waits for consent, and in the languages
/// of the settings. Its row says that another version runs only once a change in the settings
/// waits for the next start.
#[test]
fn the_row_of_the_default_workflow_tells_of_another_version_only_after_a_change() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::CaptionOnly, &[]);
    let listening = |run: &Run, on: bool| {
        run.realtime.backend().core().config().set("ROUTE_SWITCHES", json!({ "speaker_caption": { "on": on } })).unwrap();
    };
    listening(&run, false);
    let name = ng::sidebar::DEFAULT_NAME.to_string();
    let row = |stage: &Stage<SettingsApp>| stage.labels(Role::Button).into_iter().find(|label| label.contains(&name)).expect("its row");
    run.stage.click(Role::Switch, &name);
    run.stage.frames_until("the default workflow is on", |stage| {
        stage.find(Role::Switch, &name).is_some_and(|switch| switch.toggled() == Some(Toggled::True))
    });
    run.stay(Duration::from_millis(300));
    let other = ng::sidebar::DIFFERENT.to_string();
    assert!(!row(&run.stage).contains(&other), "{}", row(&run.stage));

    // It follows the language preset of the settings as it runs.
    run.realtime.backend().core().config().set("SELECTED_TAB_NO", json!("2")).unwrap();
    run.stay(Duration::from_millis(300));
    assert!(!row(&run.stage).contains(&other), "{}", row(&run.stage));

    listening(&run, true);
    run.stage.frames_until("the row tells of the change", |stage| row(stage).contains(&other));
}

#[test]
fn the_tray_shows_what_a_workflow_does_from_its_menu_to_the_stop() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut run = Run::start("haas-ja", WorkflowTemplate::CaptionOnly, &[]);
    let tray = Arc::clone(&run.tray);
    let default = ng::sidebar::DEFAULT_NAME.to_string();
    run.stage.frames_until("the tray knows the workflow", |_| tray.icon() == (TrayState::Off, format!("{default}\nOff")));
    run.menu_becomes(None);
    // A menu that was drawn while a workflow was on starts nothing without it.
    run.stage.app.apply_command(AppCommand::SetMicInput(true));
    run.stay(Duration::from_millis(500));
    assert_eq!(run.capture.opened(), []);

    run.turn_on();
    assert_eq!(run.recording(1), [Source::Mic]);
    run.stage.frames_until("the icon says that it runs", |_| tray.icon() == (TrayState::Running, format!("{NAME}\nRunning: Microphone")));
    run.menu_becomes(Some((NAME, Some(true))));

    // Mic input goes off and on again under the workflow, and a second press for the same changes
    // nothing.
    for _ in 0..2 {
        run.stage.app.apply_command(AppCommand::SetMicInput(false));
        run.menu_becomes(Some((NAME, Some(false))));
        assert_eq!((run.is_on(), run.recording(1)), (true, vec![]));
    }
    for _ in 0..2 {
        run.stage.app.apply_command(AppCommand::SetMicInput(true));
        run.menu_becomes(Some((NAME, Some(true))));
        assert_eq!((run.is_on(), run.recording(2)), (true, vec![Source::Mic]));
    }

    run.stage.app.apply_command(AppCommand::StopAll);
    run.stage.frames(30);
    assert!(run.is_on(), "nothing stops before the answer");
    run.stage.click(Role::Button, &io_flow::CONFIRM_STOP_ALL.to_string());
    run.stage.frames_until("the icon has no mark", |_| tray.icon().0 == TrayState::Off && tray.menu().is_none());
    assert!(!run.is_on());

    // The default workflow runs without the chat, which waits for consent there, whatever the
    // settings have. Nothing says that it is sent to.
    run.realtime.backend().core().config().set("SEND_MESSAGE_TO_VRC", json!(true)).unwrap();
    run.stage.click(Role::Switch, &default);
    run.stage.frames_until("the icon says that it runs", |_| tray.icon().0 == TrayState::Running);
    run.menu_becomes(Some((&default, Some(true))));
    let said = tray.icon().1;
    assert!(said.contains("Running: Microphone") && !said.contains("VRChat"), "{said}");
}
