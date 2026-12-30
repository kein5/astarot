//! Stop speech and Mute against a running core: the presses of the control panel, the tray menu
//! and the hotkeys reach the core's voice, and the tray menu is told what its two items can do.
//!
//! The core runs in-process with stand-ins: no audio device is listed, no SteamVR runs, the API
//! keys stay in memory and the providers are not on any network. What the panel draws from a
//! state is covered in `native/ui/tests/control_panel.rs`.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use astarot_audio_routing::graph::OutputOption;
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::manager::{DeviceBackend, Topology};
use astarot_audio_routing::platform::AudioPlatform;
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::snapshot::{DefaultMic, RawLists};
use astarot_audio_routing::tracker::{Flow, MeterFactory, MeterSource};
use astarot_audio_routing::virtual_mic::CableDevices;
use astarot_core::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::Services;
use astarot_platform::{AppCommand, HotkeyId, Platform, TrayLabels, TrayService, TrayState, TrayVoice};
use astarot_ui::core_link::{CoreLink, Hooks};
use astarot_ui::message_box::{MessageBox, SendRules};
use astarot_ui::settings::CommandEffect;
use astarot_ui::{Feature, FeatureSwitches, SettingsApp, StopPhase, SwitchInputs, VoiceControls};
use segal_cpui::FontConfig;
use serde_json::{Value, json};

/// How long a wait may take on a busy machine before the test says what it saw.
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
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn std::any::Any>> {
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
    services.translation.endpoints = astarot_translation::providers::Endpoints::all_at("http://provider.invalid");
    services.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at("http://provider.invalid");
    services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
    services.ops.telemetry_forced_off = Arc::new(|| true);
    services
}

/// A core started through a link, with its settings in a folder of its own.
struct Run {
    link: Arc<CoreLink>,
    _dir: tempfile::TempDir,
}

impl Run {
    fn start() -> Self {
        Self::start_with(|_, _, _| {})
    }

    fn start_with(configure: impl FnOnce(&std::path::Path, &mut Value, &mut Services)) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        // Nothing a test sends leaves the process: no message goes to a VRChat that may run here.
        let mut settings = json!({
            "OSC_QUERY": false,
            "SELECTED_TRANSCRIPTION_ENGINE": null,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
        let mut services = services();
        configure(dir.path(), &mut settings, &mut services);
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
        options.services = services;
        let link = CoreLink::start(options, Hooks::default());
        Self { link, _dir: dir }
    }

    fn ready(&self) {
        assert!(self.link.backend().wait_ready(Duration::from_secs(60)), "the core did not finish its start-up");
        eventually("the link hears that the core is ready", || self.link.is_ready());
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
    }

    /// The answer to a read of `name`, waited for.
    fn read(&self, name: &str) -> Value {
        let command = match name {
            "voice_status" => astarot_core::dispatch::CoreCommand::GetVoiceStatus,
            "voice_route" => astarot_core::dispatch::CoreCommand::GetVoiceRoute,
            "direct_voice_state" => astarot_core::dispatch::CoreCommand::GetDirectVoiceState,
            "selected_tab_no" => astarot_core::dispatch::CoreCommand::GetSelectedTabNo,
            "selected_target_languages" => astarot_core::dispatch::CoreCommand::GetSelectedTargetLanguages,
            other => panic!("unmapped test read: {other}"),
        };
        let id = self.link.request_command(command);
        let mut reply = None;
        eventually("the read is answered", || {
            reply = self.link.take_reply(id);
            reply.is_some()
        });
        reply.expect("answered").outcome.expect("a read is not refused")
    }
}

fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Polls the controls as frames do until `condition` holds.
fn poll_until(what: &str, voice: &mut VoiceControls, link: &CoreLink, mut condition: impl FnMut(&VoiceControls) -> bool) {
    eventually(what, || {
        voice.poll(link, Instant::now());
        condition(voice)
    });
}

/// A tray that keeps what its menu was told of the voice.
#[derive(Default)]
struct RecordingTray {
    labels: Mutex<Vec<TrayLabels>>,
    told: Mutex<Vec<Option<TrayVoice>>>,
}

impl TrayService for RecordingTray {
    fn is_available(&self) -> bool {
        true
    }
    fn set_state(&self, _: TrayState) {}
    fn set_tooltip(&self, _: &str) {}
    fn set_visible(&self, _: bool) {}
    fn set_labels(&self, labels: TrayLabels) {
        self.labels.lock().unwrap().push(labels);
    }
    fn set_voice(&self, voice: Option<TrayVoice>) {
        self.told.lock().unwrap().push(voice);
    }
}

impl RecordingTray {
    fn last(&self) -> Option<TrayVoice> {
        self.told.lock().unwrap().last().copied().flatten()
    }
}

// ------------------------------------------------------------------------- the controls

#[test]
fn nothing_is_asked_of_a_core_that_is_not_ready() {
    let run = Run::start();
    run.ready();
    // A core that has ended is not ready, and stays so: the same refusal as before the
    // start-up ends, without a race against the start-up.
    assert!(run.link.shutdown(TIMEOUT));
    assert!(!run.link.is_ready());
    let mut voice = VoiceControls::new();
    assert!(!voice.press_stop(&run.link, Instant::now()));
    assert!(!voice.press_stop_unseen(&run.link, Instant::now()));
    assert!(!voice.toggle_mute(&run.link));
    assert_eq!(voice.state().stop_phase(), StopPhase::Idle);
    assert_eq!(voice.state().refusal(), None);
}

#[test]
fn mute_and_unmute_go_through_the_core_and_leave_the_switches_alone() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut voice = VoiceControls::new();
    poll_until("the route's mute is reported", &mut voice, link, |voice| voice.state().mute_known());
    assert!(!voice.state().muted(), "nothing is muted at the start");
    let speech_before = run.read("voice_status");

    assert!(voice.toggle_mute(link), "the mute is sent");
    assert_eq!(voice.state().refusal(), None, "the core takes the mute");
    assert!(voice.state().muted(), "the core's answer says it is muted");
    // The core agrees, read apart from the controls.
    assert_eq!(run.read("voice_route")["requested_muted"], json!(true));
    // Muting turned no switch: text to speech is as it was.
    let speech_muted = run.read("voice_status");
    assert_eq!(speech_muted["tts_enabled"], speech_before["tts_enabled"]);

    // Unmuting waits for the route to confirm the mute, then goes through.
    poll_until("the route confirms the mute", &mut voice, link, |voice| !voice.state().resume_blocked());
    assert!(voice.toggle_mute(link), "the resume is sent");
    assert_eq!(voice.state().refusal(), None);
    poll_until("the route reports the resume", &mut voice, link, |voice| !voice.state().muted());
    assert_eq!(run.read("voice_route")["requested_muted"], json!(false));

    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn stop_is_answered_by_the_core_and_changes_nothing_about_the_mute() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut voice = VoiceControls::new();
    poll_until("the route's mute is reported", &mut voice, link, |voice| voice.state().mute_known());
    assert!(voice.toggle_mute(link));
    assert!(voice.state().muted());

    // Nothing plays: the panel does not offer the stop, and its press is not sent.
    assert!(!voice.state().stop_offered());
    assert!(!voice.press_stop(link, Instant::now()));

    // A press from the tray or a hotkey is sent whatever the last read says, since speech may
    // have begun after it, and the core answers it.
    assert!(voice.press_stop_unseen(link, Instant::now()));
    assert_eq!(voice.state().stop_phase(), StopPhase::Stopped, "the core answered inside the press");
    assert_eq!(voice.state().refusal(), None);
    assert!(voice.state().muted(), "stopping does not unmute");
    assert_eq!(run.read("voice_route")["requested_muted"], json!(true));

    assert!(link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the app

fn app_on(run: &Run, tray: &Arc<RecordingTray>) -> SettingsApp {
    let mut platform = Platform::noop("0.8.0-cpui-test", true);
    platform.tray = tray.clone();
    SettingsApp::new(Arc::clone(run.link.backend().core().config()), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled()
        .with_core_link(Arc::clone(&run.link))
}

#[test]
fn tab_reaches_mute_without_an_idle_speech_stop_after_scrolling_a_short_settings_window() {
    for (language, scaling) in [("ja", 100), ("ja", 200), ("en", 200)] {
        check_scrolled_voice_actions(language, scaling);
    }
}

fn check_scrolled_voice_actions(language: &str, scaling: i64) {
    use astarot_i18n::keys::voice_ui;
    let _language = astarot_i18n::testing::use_language(language);
    let run = Run::start();
    run.ready();
    run.link.backend().core().config().write(astarot_core::config::keys::UI_SCALING, scaling).unwrap();
    let mut app = app_on(&run, &Arc::new(RecordingTray::default()));
    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = cpui::Offscreen::new(400.0, 300.0, 1.0).unwrap();
    for _ in 0..4 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    let top = app.settings_frame().layout().page.y;
    ctx.input.pointer = Some((200.0, 200.0));
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.scroll = 600.0;
    for _ in 0..4 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    assert!(app.settings_frame().layout().page.y < top - 100.0, "top={top}, now={:?}", app.settings_frame().layout());
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&voice_ui::TOPBAR_STOP.to_string())));
    let label = voice_ui::MUTE_ROW.to_string();
    let tab = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp, back: bool| {
        ctx.input.shift = back;
        ctx.input.push_key(cpui::Key::Tab);
        let _ = ctx.frame(target, app);
        ctx.input.shift = false;
        let tree = ctx.accessibility();
        tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, node)| node.clone())
    };
    // The keyboard passes the sidebar first, then what stands above the page.
    let mut focused = None;
    for _ in 0..40 {
        focused = tab(&mut ctx, &mut target, &mut app, false).filter(|node| node.label() == Some(&label));
        if focused.is_some() {
            break;
        }
    }
    for back in [false, true] {
        if back {
            let _ = tab(&mut ctx, &mut target, &mut app, false);
            focused = tab(&mut ctx, &mut target, &mut app, true);
        }
        let node = focused.as_ref().filter(|node| node.label() == Some(&label)).expect("Tab reaches the mute");
        let bounds = node.bounds().unwrap();
        assert!(bounds.x0 >= 0.0 && bounds.x1 <= 400.0 && bounds.y0 >= 0.0 && bounds.y1 <= 300.0, "{language} {scaling}%: {bounds:?}");
    }
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_tray_menu_follows_each_saved_language_change_once() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let tray = Arc::new(RecordingTray::default());
    let mut app = app_on(&run, &tray);
    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    let mut target = cpui::Offscreen::new(900.0, 800.0, 1.0).unwrap();
    let config = run.link.backend().core().config();
    let english = astarot_app::tray::default_labels();
    for language in ["ja", "en"] {
        config.write(astarot_core::config::keys::UI_LANGUAGE, language.to_string()).unwrap();
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);
    }
    let labels = tray.labels.lock().unwrap();
    assert_eq!(labels.len(), 2);
    assert_eq!(labels[0].stop_speech, "読み上げを停止");
    assert_ne!(labels[0].mute, english.mute);
    assert_eq!(labels[1], english);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_tray_menu_and_the_hotkeys_press_the_same_mute_and_the_tray_is_told() {
    let run = Run::start();
    run.ready();
    let tray = Arc::new(RecordingTray::default());
    let mut app = app_on(&run, &tray);

    // Stop speech from the tray, before anything looked at the voice: sent, and answered by the
    // core inside the press. No window is asked for.
    assert_eq!(app.apply_command(AppCommand::StopSpeech), CommandEffect::None);
    assert_eq!(app.voice().state().stop_phase(), StopPhase::Stopped);
    assert!(!tray.last().expect("the tray was told of the voice").can_stop_speech, "a press being answered takes no other");

    // The tray menu's Mute.
    assert_eq!(app.apply_command(AppCommand::ToggleMute), CommandEffect::None);
    assert!(app.voice().state().muted());
    let told = tray.last().expect("the tray was told of the voice");
    assert!(told.muted, "the menu's Mute carries its check mark");
    assert_eq!(run.read("voice_route")["requested_muted"], json!(true));

    // The hotkey unmutes once the route has confirmed the mute.
    eventually("the route confirms the mute", || run.read("voice_route")["phase"] == json!("muted"));
    eventually("the hotkey's press unmutes", || {
        app.apply_command(AppCommand::Hotkey(HotkeyId("toggle_voice_mute".into())));
        !app.voice().state().muted() && run.read("voice_route")["requested_muted"] == json!(false)
    });
    assert!(!tray.last().expect("told again").muted);

    // The hotkey's stop is the same press: once the first stop has been said, it sends one more
    // stop to the core, whatever the last read says, and asks for no window either.
    eventually("the first stop has been said", || {
        app.sync_voice();
        app.voice().state().stop_phase() == StopPhase::Idle
    });
    let stops = |run: &Run| received(run).iter().filter(|endpoint| endpoint.as_str() == "/run/stop_voice").count();
    let before = stops(&run);
    assert_eq!(app.apply_command(AppCommand::Hotkey(HotkeyId("stop_voice".into()))), CommandEffect::None);
    assert_eq!(app.voice().state().stop_phase(), StopPhase::Stopped);
    assert_eq!(stops(&run), before + 1, "the hotkey's press reached the core");

    // The panel has a command of its own, which the app's turn carries out.
    assert_eq!(app.apply_command(AppCommand::OpenControlPanel), CommandEffect::OpenControlPanel);
    assert!(SettingsApp::SERVED_HOTKEYS.contains(&"stop_voice"));
    assert!(SettingsApp::SERVED_HOTKEYS.contains(&"toggle_voice_mute"));

    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the switches

const NO_INPUTS: SwitchInputs<'static> = SwitchInputs { realtime: None, muted: false };

/// Polls the switches as frames do until `condition` holds.
fn switches_until(what: &str, switches: &mut FeatureSwitches, link: &CoreLink, mut condition: impl FnMut(&FeatureSwitches) -> bool) {
    eventually(what, || {
        switches.poll(link, Instant::now(), &NO_INPUTS);
        condition(switches)
    });
}

#[test]
fn drawing_the_switches_turns_nothing_on_and_a_blocked_press_sends_nothing() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut switches = FeatureSwitches::new();
    // The core says what each switch misses on a PC with no audio device and no model.
    switches_until("the core answers which switches are blocked", &mut switches, link, |switches| {
        switches.view(Feature::Rvc, &NO_INPUTS, Instant::now()).block.is_some()
    });
    for _ in 0..5 {
        switches.poll(link, Instant::now(), &NO_INPUTS);
    }
    let views = switches.views(&NO_INPUTS, Instant::now());
    assert!(views.iter().all(|view| !view.on && !view.pending), "{views:?}");
    assert_eq!(run.read("voice_status")["tts_enabled"], json!(false), "reading the switches turned nothing on");
    assert_eq!(run.read("direct_voice_state")["requested"], json!(false));

    // The voice changer has no model: the press turns nothing on and shows why instead.
    let rvc = switches.view(Feature::Rvc, &NO_INPUTS, Instant::now());
    let block = rvc.block.expect("blocked");
    assert!(!block.words().is_empty());
    assert!(!switches.press(Feature::Rvc, link, None, &NO_INPUTS, Instant::now()), "nothing is sent");
    assert_eq!(switches.explained(), Some(Feature::Rvc));
    assert_eq!(switches.refusal(), None);
    assert_eq!(run.read("direct_voice_state")["requested"], json!(false));
    // Pressed again, the reason is put away.
    assert!(!switches.press(Feature::Rvc, link, None, &NO_INPUTS, Instant::now()));
    assert_eq!(switches.explained(), None);

    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn safe_mode_stops_a_listening_press_before_the_model_starts() {
    use astarot_core::controller::resource_budget::Machine;
    const MIB: u64 = 1 << 20;
    let run = Run::start_with(|dir, settings, services| {
        // Leave 512 MiB after the default 4 GiB deduction. Only the paths are needed for the forecast.
        services.machine_memory = Arc::new(|| Machine { gpu: Some(4608 * MIB), ram: Some(16384 * MIB) });
        let models = dir.join("downloaded_models");
        let asr_model = models.join("qwen3-asr-06b-q8/rev/Qwen3-ASR-0.6B-Q8_0.gguf");
        let vad_model = models.join("silero-vad-v62/rev/v.gguf");
        for path in [&asr_model, &vad_model] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"GGUFtest").unwrap();
        }
        settings["SELECTED_TRANSCRIPTION_ENGINE"] = json!("SpeechCpp");
        settings["REALTIME_ASR_SETTINGS"] = json!({ "server": "bundled" });
        settings["SPEECH_SERVER_SETTINGS"] = json!({ "version": 1, "profiles": { "asr": {
            "model": asr_model,
            "vad_model": vad_model
        } } });
    });
    run.ready();
    let link = &run.link;
    let mut switches = FeatureSwitches::new();
    let view = |s: &FeatureSwitches| s.view(Feature::Listening, &NO_INPUTS, Instant::now());
    switches_until("safe mode holds Listening", &mut switches, link, |s| s.is_known() && view(s).block.is_some());
    let block = view(&switches).block.unwrap();
    assert_eq!(block.reason, "resource_budget");
    let budget = block.budget.unwrap();
    assert!(budget.vram);
    assert_eq!((budget.predicted_bytes, budget.limit_bytes), (1007 * MIB, 512 * MIB));

    assert!(!switches.press(Feature::Listening, link, None, &NO_INPUTS, Instant::now()));
    assert_eq!(switches.explained(), Some(Feature::Listening));
    assert!(!view(&switches).pending);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(!received(&run).contains(&"/set/enable/transcription_receive".to_owned()));

    link.request_command(astarot_core::dispatch::CoreCommand::SetSwitch {
        switch: astarot_core::dispatch::CoreSwitch::SafeMode,
        enabled: false,
    });
    switches_until("safe mode releases Listening", &mut switches, link, |s| view(s).block.is_none());
    assert!(!view(&switches).on);
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn a_press_asks_the_core_and_the_switch_ends_on_the_cores_answer() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut switches = FeatureSwitches::new();
    // Both of the answers a press needs: with only one of them in, the press would wait.
    switches_until("the core's answers are read", &mut switches, link, |switches| switches.is_known());

    for feature in [Feature::Listening, Feature::ChatReading] {
        let before = switches.view(feature, &NO_INPUTS, Instant::now());
        if before.block.is_some() {
            // Blocked on this PC: covered by the test above.
            continue;
        }
        assert!(switches.press(feature, link, None, &NO_INPUTS, Instant::now()), "{feature:?}: the press is sent");
        switches_until("the press is answered", &mut switches, link, |switches| {
            !switches.view(feature, &NO_INPUTS, Instant::now()).pending
        });
        let after = switches.view(feature, &NO_INPUTS, Instant::now());
        // On this PC there is nothing to listen to and nothing to read: the core refuses, and
        // says why; were it to accept, the switch would show on. Never both, never neither.
        match switches.refusal() {
            Some(refusal) => {
                assert_eq!(refusal.feature, feature);
                assert!(!after.on, "{feature:?}: a refused switch stays off");
                assert!(!refusal.words().is_empty());
            }
            None => assert!(after.on, "{feature:?}: accepted, so it is on"),
        }
        if after.on {
            assert!(switches.press(feature, link, None, &NO_INPUTS, Instant::now()));
            switches_until("the switch is off again", &mut switches, link, |switches| {
                let view = switches.view(feature, &NO_INPUTS, Instant::now());
                !view.on && !view.pending
            });
        }
    }
    // Without the voice pipeline, its three switches take no press.
    assert!(!switches.press(Feature::MicInput, link, None, &NO_INPUTS, Instant::now()));

    assert!(link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the message box

/// The request lines the core was handed, by endpoint, from its log.
fn received(run: &Run) -> Vec<String> {
    assert!(run.link.backend().core().log().flush(TIMEOUT), "the log was not written");
    let log = std::fs::read_to_string(run._dir.path().join("logs").join("process.log")).unwrap_or_default();
    log.lines()
        .filter_map(|line| serde_json::from_str::<Value>(&line[line.find('{')?..]).ok())
        .filter(|record| record["data"].get("receive_data").is_some())
        .map(|record| record["log"].as_str().unwrap_or("?").to_owned())
        .collect()
}

#[test]
fn a_message_is_sent_once_by_a_submit_and_blank_text_sends_nothing() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut message = MessageBox::new();
    let rules = SendRules::default();

    // Blank text: nothing goes, and the box is emptied.
    message.text = "   ".into();
    assert!(!message.submit(link, rules));
    assert_eq!(message.text, "");

    // Typing shows VRChat's typing indicator, asked for once while it goes on.
    message.text = "h".into();
    let now = Instant::now();
    message.edited(link, now);
    message.text = "hello".into();
    message.edited(link, now + Duration::from_millis(300));
    // Emptied and typed again within two seconds: the indicator goes at once, and is not asked
    // for a second time yet.
    message.text.clear();
    message.edited(link, now + Duration::from_millis(400));
    message.text = "hello".into();
    message.edited(link, now + Duration::from_millis(500));

    assert!(message.submit(link, rules), "the message is sent");
    assert!(message.is_sending());
    assert_eq!(message.text, "", "the box is emptied, as the setting says");
    message.text = "second".into();
    assert!(!message.submit(link, rules), "no other message goes while one is on its way");
    assert_eq!(message.text, "second");
    eventually("the core answers the message", || {
        message.poll(link);
        !message.is_sending()
    });
    assert_eq!(message.failure(), None, "the core took the message");

    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    let received = received(&run);
    let count = |endpoint: &str| received.iter().filter(|line| line.as_str() == endpoint).count();
    assert_eq!(count("/run/send_message_box"), 1, "{received:?}");
    assert_eq!(count("/run/typing_message_box"), 1, "{received:?}");
    assert_eq!(count("/run/stop_typing_message_box"), 1, "emptying the box takes the indicator away, once; {received:?}");

    // With "keep the text" chosen, the box keeps what was sent.
    message.text = "kept".into();
    assert!(message.submit(link, SendRules { clear_on_send: false, ..rules }));
    assert_eq!(message.text, "kept");
    eventually("the core answers", || {
        message.poll(link);
        !message.is_sending()
    });

    assert!(link.shutdown(TIMEOUT));
}

/// Quick Chat sends as the control panel's box does, and keeps the text until the core has taken
/// the message: the answer says whether it did, in the one poll it comes in.
// CT-24 (docs/spec/contracts.md): one send reaches the core once, and an unsent text is kept.
#[test]
fn quick_chat_keeps_its_text_until_the_core_takes_the_message() {
    let run = Run::start();
    let link = &run.link;
    let mut message = MessageBox::new();
    let keep = SendRules { clear_on_send: false, ..SendRules::default() };

    // Before the core is ready, nothing is sent and the text stays.
    message.text = "まだ".into();
    if !link.is_ready() {
        assert!(!message.submit(link, keep));
        assert_eq!(message.text, "まだ");
        assert_eq!(message.poll(link), None);
    }
    run.ready();

    message.text = "クイックチャット".into();
    assert!(message.submit(link, keep));
    assert_eq!(message.text, "クイックチャット", "kept while the message is on its way");
    let mut answer = None;
    eventually("the core answers the message", || {
        answer = message.poll(link);
        answer.is_some()
    });
    assert_eq!(answer, Some(true), "the core took the message");
    assert_eq!(message.poll(link), None, "the answer is told once");
    assert!(!message.is_sending());
    // "Send message to VRChat" is off in new settings: the core takes the message, and its answer
    // says that VRChat did not get it. The next edit forgets that.
    let off = astarot_i18n::keys::main_page::message_log::SENT_VRCHAT_OFF.to_string();
    assert_eq!(message.undelivered().map(|output| (output.words.as_str(), output.failed)), Some((off.as_str(), false)));
    message.forget_undelivered();
    assert_eq!(message.undelivered(), None);

    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    let received = received(&run);
    assert_eq!(received.iter().filter(|line| line.as_str() == "/run/send_message_box").count(), 1, "{received:?}");
    // Quick Chat shows no typing indicator, as in the shipping app.
    assert!(!received.iter().any(|line| line.contains("typing_message_box")), "{received:?}");

    assert!(link.shutdown(TIMEOUT));
}
#[test]
fn a_switch_turned_on_before_the_cores_first_answers_waits_for_them() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut switches = FeatureSwitches::new();
    // Nothing has been read yet, as when a hotkey is pressed with no panel ever opened: the
    // press is not sent, since the core has not said what the switch misses.
    assert!(!switches.press(Feature::Rvc, link, None, &NO_INPUTS, Instant::now()));
    assert!(switches.is_waiting(), "the press waits, so the app keeps taking the core's answers");
    assert!(switches.view(Feature::Rvc, &NO_INPUTS, Instant::now()).pending);
    assert_eq!(switches.take_queued(&NO_INPUTS, Instant::now()), [], "not before the answers are in");
    // A second press on the switch that waits takes the press back, and sends nothing either.
    assert!(!switches.press(Feature::Rvc, link, None, &NO_INPUTS, Instant::now()));
    assert!(!switches.is_waiting());
    assert!(!switches.view(Feature::Rvc, &NO_INPUTS, Instant::now()).pending);
    assert!(!switches.press(Feature::Rvc, link, None, &NO_INPUTS, Instant::now()));
    assert!(switches.is_waiting());

    // The switch shows that its press waits, and can be pressed to take it back.
    let waiting = switches.view(Feature::Rvc, &NO_INPUTS, Instant::now());
    assert!(waiting.waiting && waiting.pressable());
    let mut queued = Vec::new();
    eventually("the core's answers come in", || {
        switches.poll(link, Instant::now(), &NO_INPUTS);
        queued = switches.take_queued(&NO_INPUTS, Instant::now());
        !queued.is_empty()
    });
    assert_eq!(queued, [Feature::Rvc]);
    // Made now, the press meets what the core said: on this PC the voice changer has no model,
    // so nothing is turned on and the reason is shown.
    assert!(!switches.press(Feature::Rvc, link, None, &NO_INPUTS, Instant::now()));
    assert_eq!(switches.explained(), Some(Feature::Rvc));
    assert_eq!(run.read("direct_voice_state")["requested"], json!(false));
    assert!(!switches.is_waiting());
    assert!(link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the notices

#[test]
fn the_cores_own_lines_reach_the_screens_as_progress_and_notices() {
    use astarot_ui::notices::{NoticeTone, Notices, STARTUP_STEPS};

    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut notices = Notices::new();
    notices.poll(link);
    // The start-up said its steps on the way; the last one is kept.
    assert_eq!(notices.startup_step(), Some(STARTUP_STEPS));
    assert!(notices.was_ready());
    // Nothing went wrong while it started on this PC.
    let at_start = notices.take();
    assert!(at_start.iter().all(|notice| notice.tone != NoticeTone::Failed), "{at_start:?}");

    // Something sent without an id that the core refuses: its refusal is a notice.
    link.send_command(astarot_core::dispatch::CoreCommand::SetUiScaling(astarot_core::protocol::input::Int(None)));
    let mut heard = Vec::new();
    eventually("the refusal is heard", || {
        notices.poll(link);
        heard.extend(notices.take());
        !heard.is_empty()
    });
    let _language = astarot_i18n::testing::use_language("en");
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0].tone, NoticeTone::Failed);
    assert!(!heard[0].text.is_empty());
    // Read once: polling again brings nothing back.
    notices.poll(link);
    assert!(notices.take().is_empty());

    // The core ends after it had started: said once, and it stays.
    assert!(link.shutdown(TIMEOUT));
    notices.poll(link);
    let ended = notices.take();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert!(ended[0].sticky);
    notices.poll(link);
    assert!(notices.take().is_empty(), "said once");
}
// ------------------------------------------------------------------------- the language settings
#[test]
fn the_language_settings_change_one_thing_at_a_time_through_the_core() {
    use astarot_ui::language_settings::LanguageSettings;

    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut languages = LanguageSettings::new();
    assert_eq!(languages.view(), None, "nothing is shown before the core's choices are in");
    assert!(!languages.swap(link), "and nothing can be changed");
    let settle = |languages: &mut LanguageSettings, what: &str| {
        eventually(what, || {
            languages.poll(link, Instant::now());
            // Busy until the values read after the change are in, so what is looked at next is
            // the core's state after it.
            languages.view().is_some_and(|view| !view.busy)
        });
        languages.view().expect("loaded")
    };
    let first = settle(&mut languages, "the core's choices are read");
    assert_eq!(first.preset, 0);
    assert!(!first.languages.is_empty(), "the languages that can be chosen are listed");
    assert!(first.engines.iter().any(|choice| choice.id == first.engine), "the translator in use is among the choices");
    let used = |view: &astarot_ui::language_settings::LanguageView| view.targets.iter().filter(|(_, used)| *used).count();
    assert_eq!(used(&first), 1);

    // One change at a time.
    assert!(languages.swap(link));
    assert!(!languages.set_preset(link, 1), "no other change while one is on its way");
    let swapped = settle(&mut languages, "the swap is answered");
    assert_eq!(languages.refusal(), None);
    assert_eq!(swapped.yours, first.targets[0].0, "your language is what the first target was");
    assert_eq!(swapped.targets[0].0, first.yours);
    assert_eq!(run.read("selected_tab_no"), json!("1"), "the preset is as it was");

    // Another preset's targets as they are before the changes, for what follows to leave alone.
    let other_before = run.read("selected_target_languages")["2"].clone();
    // A second target is added, and removed again; it keeps its language.
    assert!(languages.set_target_count(link, true));
    let added = settle(&mut languages, "the target is added");
    assert_eq!(used(&added), 2);
    assert!(languages.set_target_count(link, false));
    let removed = settle(&mut languages, "the target is removed");
    assert_eq!(used(&removed), 1);
    assert_eq!(removed.targets[1].0, added.targets[1].0);
    assert!(!languages.set_target_count(link, false), "the first target cannot be removed");
    // A change names only its own slot: the other presets' targets are not sent back.
    let others = run.read("selected_target_languages");
    assert_eq!(others["2"], other_before);
    assert!(others["1"]["2"]["language"].is_string(), "the slot that was turned off keeps its language: {others}");

    // Another preset.
    assert!(languages.set_preset(link, 2));
    let third = settle(&mut languages, "the preset is changed");
    assert_eq!(third.preset, 2);
    assert_eq!(run.read("selected_tab_no"), json!("3"));
    assert!(link.shutdown(TIMEOUT));
}
/// A saved phrase's hotkey sends the phrase as typed text, and nothing while the feature is off
/// or the slot is empty.
#[test]
fn a_saved_phrases_hotkey_sends_it_as_typed_text_only_while_the_feature_is_on() {
    let run = Run::start();
    run.ready();
    let tray = Arc::new(RecordingTray::default());
    let mut app = app_on(&run, &tray);
    let link = &run.link;
    let config = link.backend().core().config();
    let ask = |command: astarot_core::dispatch::CoreCommand| {
        let endpoint = command.endpoint();
        let id = link.request_command(command);
        let mut reply = None;
        eventually("the core answers", || {
            reply = link.take_reply(id);
            reply.is_some()
        });
        assert!(reply.expect("answered").outcome.is_ok(), "{endpoint}");
    };
    let hotkey = |action: &str| AppCommand::Hotkey(HotkeyId(action.into()));
    let sent = |run: &Run| received(run).iter().filter(|line| line.as_str() == "/run/send_message_box").count();

    // Off: not bound, and a press that arrives anyway sends nothing.
    assert!(!astarot_ui::hotkeys_page::served_actions(config).contains(&"saved_phrase_1"));
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(sent(&run), 0);

    let exp = <Option<astarot_core::protocol::input::ExperimentalFeaturesChange> as astarot_core::protocol::input::FromRequest>::from_request(&json!({ "saved_phrases": true }));
    ask(astarot_core::dispatch::CoreCommand::SetExperimentalFeatures(exp));
    let phrases = <Option<astarot_core::protocol::input::SavedPhrasesChange> as astarot_core::protocol::input::FromRequest>::from_request(&json!({ "saved_phrase_1": { "text": "よろしくお願いします" } }));
    ask(astarot_core::dispatch::CoreCommand::SetSavedPhrases(phrases));
    assert!(astarot_ui::hotkeys_page::served_actions(config).contains(&"saved_phrase_8"), "bound while on");

    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None, "no window is asked for");
    eventually("the phrase reaches the core", || sent(&run) == 1);
    let change = <Option<astarot_core::protocol::input::SavedPhrasesChange> as astarot_core::protocol::input::FromRequest>::from_request(&json!({ "saved_phrase_3": { "text": "待って", "draft": true } }));
    ask(astarot_core::dispatch::CoreCommand::SetSavedPhrases(change));
    assert_eq!(app.apply_command(hotkey("saved_phrase_3")), CommandEffect::None);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(sent(&run), 1, "draft slots never send");
    // An empty slot sends nothing.
    assert_eq!(app.apply_command(hotkey("saved_phrase_2")), CommandEffect::None);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(sent(&run), 1);
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn the_bottom_bar_says_what_the_core_refuses_and_the_bell_keeps_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let tray = Arc::new(RecordingTray::default());
    let mut app = app_on(&run, &tray);
    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = cpui::Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    let start = Instant::now();
    let mut ms = 0u64;
    let mut frame = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp| {
        ms += 16;
        ctx.input.time = Some(start + Duration::from_millis(ms));
        let _ = ctx.frame(target, app);
    };
    for _ in 0..4 {
        frame(&mut ctx, &mut target, &mut app);
    }
    // Without a route to watch, the bar itself says that the state is not known: what is new
    // stands right over it.
    let unknown = astarot_i18n::keys::node_graph::sidebar::UNKNOWN.to_string();
    // The core refuses it with a warning.
    run.link.send_command(astarot_core::dispatch::CoreCommand::SetOscPort(None));
    let deadline = Instant::now() + TIMEOUT;
    let mut told = None;
    while told.is_none() && Instant::now() < deadline {
        frame(&mut ctx, &mut target, &mut app);
        told = ctx.accessibility().nodes.iter()
            .find(|(_, n)| n.role() == cpui::accesskit::Role::Alert && n.label() != Some(&unknown))
            .and_then(|(_, n)| Some((n.label()?.to_owned(), n.bounds()?)));
        std::thread::sleep(Duration::from_millis(10));
    }
    let (words, line) = told.expect("the bar says what the core refused");
    let button = |label: String| {
        ctx.accessibility().nodes.iter()
            .find(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some(label.as_str()))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("no {label}"))
    };
    let bell = button(astarot_i18n::keys::node_graph::UNREAD_NOTIFICATIONS.to_string());
    let settings = button(astarot_i18n::keys::node_graph::sidebar::SETTINGS.to_string());
    assert!(line.y1 <= bell.y0 && line.y0 >= bell.y0 - 60., "{line:?} is not over the bar with {bell:?}");
    assert!(line.x0 >= settings.x1, "{line:?} covers the sidebar's buttons {settings:?}");
    // It goes by itself, and the bell keeps it.
    for _ in 0..700 {
        frame(&mut ctx, &mut target, &mut app);
    }
    let shows = |ctx: &cpui::Context| ctx.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value()].contains(&Some(words.as_str())));
    assert!(!shows(&ctx));
    ctx.input.pointer = Some((((bell.x0 + bell.x1) * 0.5) as f32, ((bell.y0 + bell.y1) * 0.5) as f32));
    frame(&mut ctx, &mut target, &mut app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    frame(&mut ctx, &mut target, &mut app);
    (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
    frame(&mut ctx, &mut target, &mut app);
    ctx.input.released = false;
    for _ in 0..4 {
        frame(&mut ctx, &mut target, &mut app);
    }
    assert!(shows(&ctx), "the bell lists it");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn talk_ai_stop_from_hotkey_and_tray_ends_only_the_selected_conversation() {
    use astarot_ui::core_link::talk_ai::{Consent, Phase};
    use astarot_platform::TrayAction;
    use astarot_app::tray::command_for;

    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let run = Run::start_with(|_, settings, _| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({"talk_ai_conversation": true});
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        settings["TALK_AI_LOCAL_URL"] = address.clone().into();
    });
    run.ready();
    let tray = Arc::new(RecordingTray::default());
    let mut app = app_on(&run, &tray);
    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    let mut target = cpui::Offscreen::new(900., 700., 1.).unwrap();
    let mut previous = None;
    for source in ["hotkey", "tray", "direct"] {
        assert!(run.link.start_talk_ai(Consent::Audio { provider: "vllm_omni", destination: &address }));
        app.sync_talk_band(true);
        assert_eq!(run.link.talk_ai().phase, Phase::Starting);
        let _ = ctx.frame(&mut target, &mut app);
        app.sync_talk_band(true);
        eventually("connecting", || run.link.talk_ai().phase == Phase::Connecting);
        app.sync_voice();
        let (generation, proxy) = tray.last().unwrap().talk.unwrap();
        assert!(!proxy);
        if let Some(old) = previous {
            app.apply_command(old);
            assert_eq!(run.link.talk_ai().phase, Phase::Connecting);
        }
        let stop = command_for(TrayAction::StopTalk(generation));
        let key = astarot_app::hotkeys::command_for(&HotkeyId("talk_ai_stop".into()), &run.link);
        assert_eq!(key, stop);
        use astarot_platform::TalkAction;
        for (name, action) in [
            ("talk_ai_interrupt", TalkAction::Interrupt),
            ("talk_ai_end_turn", TalkAction::EndTurn),
            ("talk_ai_resume", TalkAction::Resume),
        ] {
            let command = astarot_app::hotkeys::command_for(&HotkeyId(name.into()), &run.link);
            assert_eq!(command, AppCommand::Talk(action, generation));
        }
        previous = Some(key.clone());
        let command = match source {
            "hotkey" => key,
            "tray" => stop,
            _ => AppCommand::Hotkey(HotkeyId("talk_ai_stop".into())),
        };
        app.apply_command(command);
        eventually("conversation ended", || run.link.talk_ai().phase == Phase::Idle);
        app.sync_voice();
        assert_eq!(tray.last().unwrap().talk, None);
    }
    let requests = received(&run);
    assert_eq!(requests.iter().filter(|e| *e == "/set/disable/talk_ai").count(), 3);
    assert!(!requests.iter().any(|e| matches!(e.as_str(), "/set/enable/talk_ai_screen" | "/set/enable/talk_ai_audio")));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn held_mic_lines_wait_separately_for_an_empty_draft_and_submit() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let mut message = MessageBox::new();
    message.text = "draft".into();
    let core = link.backend().core();
    core.run(200, "/run/realtime_caption", json!({
        "source": "mic", "generation": 2, "namespace": "a", "item_id": "1", "state": "final", "text": "old"
    }));
    core.run(200, "/run/realtime_caption", json!({
        "source": "mic", "generation": 3, "namespace": "a", "item_id": "1", "state": "outcome", "outcome": "not_delivered", "reason": "held"
    }));
    core.run(200, "/run/realtime_caption", json!({
        "source": "mic", "generation": 3, "namespace": "a", "item_id": "1", "state": "final", "text": "first"
    }));
    core.run(200, "/run/realtime_caption", json!({
        "source": "mic", "generation": 3, "namespace": "a", "item_id": "1", "state": "outcome", "outcome": "not_delivered", "reason": "held"
    }));
    core.notify("transcription_mic", json!({
        "original": {"message": "second"}, "translations": [], "delivery_reason": "held"
    }));
    eventually("both held lines arrive", || link.held_count() == 2);
    message.receive_held(link);
    assert_eq!(message.text, "draft");
    message.text.clear();
    message.receive_held(link);
    message.receive_held(link);
    assert_eq!(message.text, "first");
    assert_eq!(link.held_count(), 1);
    assert!(!received(&run).iter().any(|name| name == "/run/send_message_box"));
    message.text.push('!');
    assert!(message.submit(link, SendRules::default()));
    eventually("the edited message was accepted", || message.poll(link) == Some(true));
    message.receive_held(link);
    assert_eq!(message.text, "second");
    assert_eq!(link.held_count(), 0);
    assert_eq!(received(&run).iter().filter(|name| *name == "/run/send_message_box").count(), 1);
}

#[test]
fn held_input_waits_for_the_send_reply_so_a_failed_message_can_be_restored() {
    for handled in [false, true] {
        let run = Run::start();
        run.ready();
        let link = &run.link;
        let core = link.backend().core();
        let mut message = MessageBox::new();
        message.text = "A".into();
        if !handled {
            // The link is still open, but a shutting-down core answers the send with null.
            core.shutdown();
        }
        assert!(message.submit(link, SendRules::default()));
        assert!(message.text.is_empty());
        let before = link.push_seq();
        core.notify("transcription_mic", json!({
            "original": {"message": "B"}, "translations": [], "delivery_reason": "held"
        }));
        eventually("the link has B", || link.pushes_since(before).iter().any(|p| p.result["delivery_reason"] == "held"));

        // Even if the reply has arrived, the box cannot restore A until poll takes it.
        assert!(message.is_sending());
        message.receive_held(link);
        assert!(message.text.is_empty(), "B took the place reserved for A");
        let mut reply = None;
        eventually("the box takes the send reply", || {
            reply = message.poll(link);
            reply.is_some()
        });
        assert_eq!(reply, Some(handled));
        message.receive_held(link);
        message.receive_held(link);
        assert_eq!(message.text, if handled { "B" } else { "A" });
        assert_eq!(link.held_count(), usize::from(!handled));
        assert!(link.shutdown(TIMEOUT));
    }
}

// Hold a core reply while the test exercises a saved phrase with a write in flight.
#[derive(Default)]
struct Gate {
    held: Mutex<Option<&'static str>>,
    released: Condvar,
}
impl Gate {
    fn hold(&self, endpoint: &'static str) {
        *self.held.lock().unwrap() = Some(endpoint);
    }
    fn release(&self) {
        *self.held.lock().unwrap() = None;
        self.released.notify_all();
    }
    fn pass(&self, endpoint: &str) {
        let held = self.held.lock().unwrap();
        let _ = self.released.wait_timeout_while(held, TIMEOUT, |h| *h == Some(endpoint)).unwrap();
    }
}

// CT-13 (docs/spec/contracts.md): a saved phrase hotkey never silently sends stale text while an
// edit is saving, unsaved, or failed, and sends the new text once saving succeeds.
#[test]
fn saved_phrase_hotkey_does_not_send_stale_text_while_edit_is_pending_or_failed() {
    use astarot_ui::settings_frame::PageId;
    use cpui::Key;
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = json!({
        "OSC_QUERY": false,
        "SELECTED_TRANSCRIPTION_ENGINE": null,
        "CHECK_SOFTWARE_UPDATES": false,
        "SEND_MESSAGE_TO_VRC": false,
        "EXPERIMENTAL_FEATURES": { "saved_phrases": true },
        "SAVED_PHRASES": {
            "saved_phrase_1": { "text": "Old phrase" },
            "saved_phrase_2": { "text": "Other phrase" },
        },
        "HOTKEYS": {
            "saved_phrase_1": ["Ctrl", "1"],
            "saved_phrase_2": ["Ctrl", "2"],
        },
    });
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
    options.services = services();

    let sent_messages: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let kept_messages = Arc::clone(&sent_messages);
    let gate = Arc::new(Gate::default());
    let passed = Arc::clone(&gate);
    let hooks = Hooks {
        line: Some(Arc::new(move |raw: &str| {
            let line: Value = serde_json::from_str(raw).expect("every line is JSON");
            let ep = line["endpoint"].as_str().unwrap_or_default().to_owned();
            if ep == "/run/send_message_box"
                && let Some(msg) = line["result"]["original"]["message"].as_str()
            {
                kept_messages.lock().unwrap().push(msg.to_owned());
            }
            passed.pass(&ep);
        })),
        ..Hooks::default()
    };
    let link = CoreLink::start(options, hooks);
    assert!(link.backend().wait_ready(Duration::from_secs(60)));
    eventually("link ready", || link.is_ready());
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));

    let tray = Arc::new(RecordingTray::default());
    let mut platform = Platform::noop("0.8.0-cpui-test", true);
    platform.tray = tray;
    let mut app = SettingsApp::new(Arc::clone(link.backend().core().config()), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled()
        .with_core_link(Arc::clone(&link));
    app.settings_frame_mut().open_page(PageId::SavedPhrases);

    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = cpui::Offscreen::new(900.0, 700.0, 1.0).expect("offscreen");
    let start = Instant::now();
    let mut ms = 0u64;
    let mut frames = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp, count: u32| {
        for _ in 0..count {
            ms += 16;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let _ = ctx.frame(target, app);
        }
    };
    let says = |ctx: &cpui::Context, needle: &str| {
        ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.label().is_some_and(|s| s.contains(needle))
                || n.value().is_some_and(|s| s.contains(needle))
        })
    };
    let click_input = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp, frames: &mut dyn FnMut(&mut cpui::Context, &mut cpui::Offscreen, &mut SettingsApp, u32), label: &str| {
        let (_, node) = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::TextInput && n.label() == Some(label)).unwrap_or_else(|| panic!("no TextInput named {label}"));
        let b = node.bounds().expect("bounds");
        ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
        frames(ctx, target, app, 1);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frames(ctx, target, app, 1);
        (ctx.input.released, ctx.input.down) = (true, false);
        frames(ctx, target, app, 1);
        ctx.input.pointer = None;
        frames(ctx, target, app, 3);
    };
    let hotkey = |action: &str| AppCommand::Hotkey(HotkeyId(action.into()));
    let messages = || sent_messages.lock().unwrap().clone();

    frames(&mut ctx, &mut target, &mut app, 4);

    // 1. Edit slot 1 without pressing Enter, then unfocus while /set/data/saved_phrases is held pending.
    click_input(&mut ctx, &mut target, &mut app, &mut frames, "Saved phrase 1");
    ctx.input.keys.push(Key::SelectAll);
    frames(&mut ctx, &mut target, &mut app, 2);
    ctx.input.text.push_str("New phrase");
    frames(&mut ctx, &mut target, &mut app, 2);

    // Before unfocusing, pressing the hotkey (if injected) must not send the stale text either.
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    frames(&mut ctx, &mut target, &mut app, 2);
    assert!(messages().is_empty(), "unsaved edit must not send stale text: {:?}", messages());
    assert!(says(&ctx, "Saved phrase 1 has unsaved changes."));

    // Hold the save reply so the edit stays pending after focus leaves the window.
    gate.hold("/set/data/saved_phrases");
    ctx.set_window_focused(false);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(app.saved_phrases_page_mut().waits(&link), "save is in flight while held");

    // Pressing slot 1's hotkey while pending must not send the old text and must show a notice.
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(messages().is_empty(), "pending save must not send: {:?}", messages());
    assert!(says(&ctx, "Saved phrase 1 is still saving."));

    // Unedited slot 2 is not blocked while slot 1 is saving: pressing it now queues its send
    // while slot 1 stays blocked; releasing the line gate lets both the save reply and slot 2's
    // send reply arrive immediately without blocking on Hooks::line.
    assert_eq!(app.apply_command(hotkey("saved_phrase_2")), CommandEffect::None);
    gate.release();
    eventually("slot 1 save finishes", || !app.saved_phrases_page_mut().waits(&link));
    eventually("unedited slot 2 sent while slot 1 was saving", || messages() == vec!["Other phrase"]);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(messages(), vec!["Other phrase"], "slot 1 pressed while pending never sent");

    // 2. Once saving succeeds, pressing slot 1's hotkey sends the new text.
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    eventually("slot 1 sends new phrase after save completes", || messages() == vec!["Other phrase", "New phrase"]);

    // 3. Local validation failure (>500 chars) on focus loss must not silently send the previous saved text.
    ctx.set_window_focused(true);
    frames(&mut ctx, &mut target, &mut app, 3);
    click_input(&mut ctx, &mut target, &mut app, &mut frames, "Saved phrase 1");
    ctx.input.keys.push(Key::SelectAll);
    frames(&mut ctx, &mut target, &mut app, 2);
    ctx.input.text.push_str(&"x".repeat(501));
    frames(&mut ctx, &mut target, &mut app, 2);
    ctx.set_window_focused(false);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(messages(), vec!["Other phrase", "New phrase"], "local validation failure must not send stale text");
    assert!(says(&ctx, "Saved phrase 1 was not sent because the change could not be saved."));

    // 4. Core refusal on slot 1 must also hold back sending and show the refusal reason.
    ctx.set_window_focused(true);
    frames(&mut ctx, &mut target, &mut app, 2);
    click_input(&mut ctx, &mut target, &mut app, &mut frames, "Saved phrase 1");
    ctx.input.keys.push(Key::Escape);
    frames(&mut ctx, &mut target, &mut app, 2);
    app.saved_phrases_page_mut().refuse_write_for_test("saved_phrase_1", "Core refused write.");
    ctx.set_window_focused(false);
    frames(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(messages(), vec!["Other phrase", "New phrase"], "core refusal must not send stale text");
    assert!(says(&ctx, "Core refused write."));

    // 5. Fixing and saving slot 1 restores sending with the recovered text.
    ctx.set_window_focused(true);
    frames(&mut ctx, &mut target, &mut app, 2);
    click_input(&mut ctx, &mut target, &mut app, &mut frames, "Saved phrase 1");
    ctx.input.keys.push(Key::SelectAll);
    frames(&mut ctx, &mut target, &mut app, 2);
    ctx.input.text.push_str("Recovered phrase");
    frames(&mut ctx, &mut target, &mut app, 2);
    ctx.set_window_focused(false);
    frames(&mut ctx, &mut target, &mut app, 3);
    eventually("recovered phrase saved", || !app.saved_phrases_page_mut().waits(&link));
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    eventually("recovered phrase is sent", || messages() == vec!["Other phrase", "New phrase", "Recovered phrase"]);

    assert!(link.shutdown(TIMEOUT));
}

// CT-13 (docs/spec/contracts.md): a saved phrase whose audio change was refused is held back with
// a notice instead of sending its previous audio, while other slots keep sending.
#[test]
fn saved_phrase_hotkey_holds_sending_when_audio_change_is_refused() {
    use astarot_platform::QueuedDialogs;
    use astarot_ui::settings_frame::PageId;
    use cpui::accesskit::Role;

    fn silent_wav(path: &std::path::Path, ms: u32) {
        let samples = 16 * ms;
        let data = samples * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&32_000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        bytes.resize(bytes.len() + data as usize, 0);
        std::fs::write(path, bytes).expect("write wav");
    }

    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let old_wav = dir.path().join("old.wav");
    let bad_wav = dir.path().join("bad.wav");
    let new_wav = dir.path().join("new.wav");
    silent_wav(&old_wav, 300);
    std::fs::write(&bad_wav, b"not a wav file").expect("write invalid wav");
    silent_wav(&new_wav, 400);

    let settings = json!({
        "OSC_QUERY": false,
        "SELECTED_TRANSCRIPTION_ENGINE": null,
        "CHECK_SOFTWARE_UPDATES": false,
        "SEND_MESSAGE_TO_VRC": false,
        "EXPERIMENTAL_FEATURES": { "saved_phrases": true },
        "SAVED_PHRASES": {
            "saved_phrase_1": { "text": "Slot 1" },
            "saved_phrase_2": { "text": "Other phrase" },
        },
        "HOTKEYS": {
            "saved_phrase_1": ["Ctrl", "1"],
            "saved_phrase_2": ["Ctrl", "2"],
        },
    });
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
    options.services = services();

    let sent_messages: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let kept_messages = Arc::clone(&sent_messages);
    let gate = Arc::new(Gate::default());
    let passed = Arc::clone(&gate);
    let hooks = Hooks {
        line: Some(Arc::new(move |raw: &str| {
            let line: Value = serde_json::from_str(raw).expect("every line is JSON");
            let endpoint = line["endpoint"].as_str().unwrap_or_default();
            passed.pass(endpoint);
            if endpoint == "/run/send_message_box"
                && let Some(msg) = line["result"]["original"]["message"].as_str()
            {
                kept_messages.lock().unwrap().push(msg.to_owned());
            }
        })),
        ..Hooks::default()
    };
    let link = CoreLink::start(options, hooks);
    assert!(link.backend().wait_ready(Duration::from_secs(60)));
    eventually("link ready", || link.is_ready());

    // Give slot 1 an existing saved WAV file before triggering a failed replacement.
    let import_req = <Option<astarot_core::protocol::input::ImportSavedPhraseAudioRequest> as astarot_core::protocol::input::FromRequest>::from_request(
        &json!({ "slot": "saved_phrase_1", "path": old_wav.to_string_lossy() }),
    );
    let import_id = link.request_command(astarot_core::dispatch::CoreCommand::ImportSavedPhrasesAudio(import_req));
    eventually("old wav imported", || link.take_reply(import_id).is_some_and(|r| r.outcome.is_ok()));

    let dialogs = Arc::new(QueuedDialogs::new());
    let tray = Arc::new(RecordingTray::default());
    let mut platform = Platform::noop("0.8.0-cpui-test", true);
    platform.tray = tray;
    platform.dialogs = dialogs;
    let mut app = SettingsApp::new(Arc::clone(link.backend().core().config()), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled()
        .with_core_link(Arc::clone(&link));
    app.settings_frame_mut().open_page(PageId::SavedPhrases);

    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = cpui::Offscreen::new(900.0, 700.0, 1.0).expect("offscreen");
    let start = Instant::now();
    let mut ms = 0u64;
    let opened_dialog = std::cell::Cell::new(None);
    let mut frames = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp, count: u32| {
        for _ in 0..count {
            ms += 16;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let output = ctx.frame(target, app);
            if let Some((id, _)) = output.file_dialog {
                opened_dialog.set(Some(id));
            }
        }
    };
    let says = |ctx: &cpui::Context, needle: &str| {
        ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.label().is_some_and(|s| s.contains(needle))
                || n.value().is_some_and(|s| s.contains(needle))
        })
    };
    let click_button = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp, frames: &mut dyn FnMut(&mut cpui::Context, &mut cpui::Offscreen, &mut SettingsApp, u32), label: &str| {
        let (_, node) = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(label)).unwrap_or_else(|| panic!("no Button named {label}"));
        let b = node.bounds().expect("bounds");
        ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
        frames(ctx, target, app, 1);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frames(ctx, target, app, 1);
        (ctx.input.released, ctx.input.down) = (true, false);
        frames(ctx, target, app, 1);
        ctx.input.pointer = None;
        frames(ctx, target, app, 2);
    };
    let hotkey = |action: &str| AppCommand::Hotkey(HotkeyId(action.into()));
    let messages = || sent_messages.lock().unwrap().clone();

    frames(&mut ctx, &mut target, &mut app, 4);

    // 1. Choose an unreadable WAV file for slot 1; the real core refuses it and sets audio_problem.
    click_button(&mut ctx, &mut target, &mut app, &mut frames, "Audio settings for saved phrase 1");
    click_button(&mut ctx, &mut target, &mut app, &mut frames, "Audio for saved phrase 1: Choose file");
    let dialog_id = opened_dialog.take().expect("file picker opened for bad wav");
    ctx.input.file_dialog = Some((dialog_id, vec![bad_wav.clone()]));
    let deadline = Instant::now() + TIMEOUT;
    while !says(&ctx, "could not be read as a WAV file") {
        assert!(Instant::now() < deadline, "audio refusal did not appear");
        frames(&mut ctx, &mut target, &mut app, 1);
        std::thread::sleep(Duration::from_millis(10));
    }

    // Auditioning the previous audio cannot authorize sending a rejected edit.
    click_button(&mut ctx, &mut target, &mut app, &mut frames, "Play the audio of saved phrase 1");
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(says(&ctx, "could not be read as a WAV file"));

    // 2. Unfocus and trigger slot 1: must hold back sending the old audio and show the refusal notice.
    ctx.set_window_focused(false);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(messages().is_empty(), "refused audio change must not silently send old slot 1: {:?}", messages());
    assert!(says(&ctx, "Saved phrase 1 was not sent because the change could not be saved."));

    // 3. Other slots are unaffected and keep sending immediately.
    assert_eq!(app.apply_command(hotkey("saved_phrase_2")), CommandEffect::None);
    eventually("slot 2 sends while slot 1 audio is refused", || messages() == vec!["Other phrase"]);

    // 4. Choosing a valid WAV file clears audio_problem and restores sending slot 1.
    ctx.set_window_focused(true);
    frames(&mut ctx, &mut target, &mut app, 3);
    click_button(&mut ctx, &mut target, &mut app, &mut frames, "Audio for saved phrase 1: Choose file");
    let dialog_id = opened_dialog.take().expect("file picker opened for new wav");
    gate.hold("/run/import_saved_phrases_audio");
    ctx.input.file_dialog = Some((dialog_id, vec![new_wav.clone()]));
    let config = link.backend().core().config();
    let deadline = Instant::now() + TIMEOUT;
    while config.read_json(astarot_core::config::keys::SAVED_PHRASES)["saved_phrase_1"]["audio"]["name"] != "new.wav" {
        assert!(Instant::now() < deadline, "new.wav was not saved");
        frames(&mut ctx, &mut target, &mut app, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    // The core updates the file name before its reply reaches the page. A hotkey
    // during that gap is correctly held back and will not be replayed.
    ctx.set_window_focused(false);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(app.saved_phrases_page_mut().waits(&link), "the import reply is still held");
    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    frames(&mut ctx, &mut target, &mut app, 3);
    assert!(says(&ctx, "Saved phrase 1 is still saving."));
    gate.release();
    eventually("slot 1 audio import reply reaches the page", || !app.saved_phrases_page_mut().waits(&link));
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(messages(), vec!["Other phrase"], "the pending import must not send slot 1");

    assert_eq!(app.apply_command(hotkey("saved_phrase_1")), CommandEffect::None);
    eventually("slot 1 sends after valid audio import", || messages() == vec!["Other phrase", "Slot 1"]);

    assert!(link.shutdown(TIMEOUT));
}

// CT-13 (docs/spec/contracts.md): losing focus cancels a recording queued behind a phrase save
// before `poll` runs on the unfocused frame.
#[test]
fn losing_focus_before_poll_cancels_record_after_save() {
    use astarot_ui::settings_frame::PageId;
    use cpui::Key;
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = json!({
        "OSC_QUERY": false,
        "SELECTED_TRANSCRIPTION_ENGINE": null,
        "CHECK_SOFTWARE_UPDATES": false,
        "SEND_MESSAGE_TO_VRC": false,
        "EXPERIMENTAL_FEATURES": { "saved_phrases": true },
        "SAVED_PHRASES": {
            "saved_phrase_2": { "text": "Old words" },
        },
    });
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
    options.services = services();

    let record_requests: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let kept_records = Arc::clone(&record_requests);
    let gate = Arc::new(Gate::default());
    let passed = Arc::clone(&gate);
    let hooks = Hooks {
        line: Some(Arc::new(move |raw: &str| {
            let line: Value = serde_json::from_str(raw).expect("every line is JSON");
            let ep = line["endpoint"].as_str().unwrap_or_default().to_owned();
            if ep == "/run/record_saved_phrases_audio" {
                kept_records.lock().unwrap().push(line);
            }
            passed.pass(&ep);
        })),
        ..Hooks::default()
    };
    let link = CoreLink::start(options, hooks);
    assert!(link.backend().wait_ready(Duration::from_secs(60)));
    eventually("link ready", || link.is_ready());

    let tray = Arc::new(RecordingTray::default());
    let mut platform = Platform::noop("0.8.0-cpui-test", true);
    platform.tray = tray;
    let mut app = SettingsApp::new(Arc::clone(link.backend().core().config()), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled()
        .with_core_link(Arc::clone(&link));
    app.settings_frame_mut().open_page(PageId::SavedPhrases);

    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = cpui::Offscreen::new(900.0, 700.0, 1.0).expect("offscreen");
    let start = Instant::now();
    let mut ms = 0u64;
    let mut frames = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp, count: u32| {
        for _ in 0..count {
            ms += 16;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let _ = ctx.frame(target, app);
        }
    };
    let click = |ctx: &mut cpui::Context, target: &mut cpui::Offscreen, app: &mut SettingsApp, frames: &mut dyn FnMut(&mut cpui::Context, &mut cpui::Offscreen, &mut SettingsApp, u32), role: Role, label: &str| {
        let (_, node) = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).unwrap_or_else(|| panic!("no {role:?} named {label}"));
        let b = node.bounds().expect("bounds");
        ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
        frames(ctx, target, app, 1);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frames(ctx, target, app, 1);
        (ctx.input.released, ctx.input.down) = (true, false);
        frames(ctx, target, app, 1);
        ctx.input.pointer = None;
        frames(ctx, target, app, 2);
    };

    frames(&mut ctx, &mut target, &mut app, 4);

    // Edit slot 2 and press Record while holding /set/data/saved_phrases so record_after_save arms.
    click(&mut ctx, &mut target, &mut app, &mut frames, Role::Button, "Audio settings for saved phrase 2");
    click(&mut ctx, &mut target, &mut app, &mut frames, Role::TextInput, "Saved phrase 2");
    ctx.input.keys.push(Key::SelectAll);
    frames(&mut ctx, &mut target, &mut app, 2);
    ctx.input.text.push_str("New words");
    frames(&mut ctx, &mut target, &mut app, 2);

    gate.hold("/set/data/saved_phrases");
    let (_, rec_btn) = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("Record the voice of saved phrase 2")).expect("record button");
    let b = rec_btn.bounds().expect("bounds");
    ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
    frames(&mut ctx, &mut target, &mut app, 1);
    (ctx.input.pressed, ctx.input.released, ctx.input.down) = (true, true, false);
    frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.pointer = None;
    assert!(app.saved_phrases_page_mut().waits(&link), "phrase save is pending while held");

    // Release the save reply and wait for the core to finish writing it, then draw ONE focused
    // frame: `poll` takes the save reply while `texts.is_changed` is still true (so recording does
    // not start yet), and `show` absorbs the saved text so `texts.is_changed` becomes false.
    gate.release();
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    frames(&mut ctx, &mut target, &mut app, 1);
    assert!(record_requests.lock().unwrap().is_empty(), "recording has not started yet on the save-absorption frame");

    // Lose focus before the next frame: `left` must cancel `record_after_save` before `poll` runs.
    ctx.set_window_focused(false);
    frames(&mut ctx, &mut target, &mut app, 5);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(record_requests.lock().unwrap().is_empty(), "focus loss must cancel queued recording before poll: {:?}", record_requests.lock().unwrap());
    let rec = app.saved_phrases_page_mut().recording();
    assert_eq!((rec.slot, rec.failed.clone()), (None, None));

    // Refocusing afterwards must not start the cancelled recording either.
    ctx.set_window_focused(true);
    frames(&mut ctx, &mut target, &mut app, 5);
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(record_requests.lock().unwrap().is_empty(), "cancelled recording must stay cancelled after refocus");
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn language_hotkeys_work_without_a_panel_and_ignore_a_second_pending_press() {
    use astarot_core::config::keys;
    let run = Run::start();
    run.ready();
    let config = run.link.backend().core().config();
    let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
    engines.set("2", "DeepL_API");
    config.write(keys::SELECTED_TRANSLATION_ENGINES, engines).unwrap();
    config.store_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS, json!({"DeepL_API": true}));
    let mut app = app_on(&run, &Arc::new(RecordingTray::default()));
    let press = |app: &mut SettingsApp, id: &str| {
        assert_eq!(app.apply_command(AppCommand::Hotkey(HotkeyId(id.into()))), CommandEffect::None);
    };
    press(&mut app, "next_language_preset");
    press(&mut app, "next_language_preset");
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    app.sync_voice();
    assert_eq!(config.read(keys::SELECTED_TAB_NO), "2");
    press(&mut app, "swap_translation_languages");
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    app.sync_voice();
    let own = config.read(keys::SELECTED_YOUR_LANGUAGES);
    assert_eq!(own.tab("2").first().unwrap().language, "English");
    assert_eq!(own.tab("1").first().unwrap().language, "Japanese");

    let core = run.link.backend().core();
    let mut project = core.default_project();
    project.name = "Meeting".into();
    project.tab = "1".into();
    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved.clone(), core.delivery_epoch()));
    let before = config.read(keys::SELECTED_TAB_NO);
    press(&mut app, "next_language_preset");
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    app.sync_voice();
    assert_eq!(core.language_project().unwrap().tab, "2");
    assert_eq!(core.active_project(), Some(saved));
    assert_eq!(config.read(keys::SELECTED_TAB_NO), before);
}
