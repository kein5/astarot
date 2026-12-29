//! What the app says when messages are not read aloud, over a running core: the notice on the main
//! window that a message was not read (#2607), and why text to speech did not turn on, on the
//! control panel. The speech server is a stand-in. No audio is made, and no output device is opened.

#[path = "../../core/tests/common/fake_tts.rs"]
#[allow(dead_code)]
mod fake_tts;
mod support;

use std::sync::Arc;

use astarot_app::start_realtime_controller;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_i18n::keys::main_page::feature_settings::OPEN_PAGE;
use astarot_i18n::keys::voice_ui::{errors, unread};
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::feature_switches::Feature;
use astarot_ui::settings::control_panel_window;
use astarot_ui::{PageId, SettingsApp};
use cpui::Window;
use cpui::accesskit::Role;
use fake_tts::FakeTts;
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Run, Stage, eventually};

#[test]
fn a_message_the_speech_server_did_not_read_is_told() {
    let server = FakeTts::speechcpp(0.1);
    let run = Run::start_with(|settings, _| {
        settings["VOICE_SETTINGS"] = json!({
            "mode": "original",
            "output_device": "Windows WASAPI: CABLE Input",
            "japanese_server": "external",
            "japanese_url": server.url,
        });
    });
    run.ready();
    let app = SettingsApp::new(Arc::clone(run.link.backend().core().config()), Platform::noop("test", true), FontConfig::default())
        .with_core_link(Arc::clone(&run.link))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let theme = app.theme().to_cpui_theme();
    let mut stage = Stage::new(app, theme, 1200., 800.);
    eventually("text to speech turns on", || {
        let generation = run.read("voice_status")["tts_generation"].as_u64().unwrap_or_default();
        run.link.request_command(astarot_core::dispatch::CoreCommand::EnableTts(
            astarot_core::protocol::input::TtsOn { generation },
        ));
        run.link.backend().dispatcher().wait_idle(support::TIMEOUT);
        run.read("voice_status")["tts_enabled"] == true
    });

    server.kill();
    run.link.request_command(astarot_core::dispatch::CoreCommand::SendMessageBox(
        astarot_core::protocol::input::SendMessageBoxRequest::Text {
            id: json!("m-1"),
            message: "こんにちは".into(),
            voice_generation: None,
            saved_phrase: None,
        },
    ));
    eventually("the core reports the failure", || run.read("voice_status")["last_error"] == "transport_error");
    let words = unread::CONNECTION.to_string();
    stage.frames_until("the notice", |stage| stage.says(&words));
}

#[test]
fn text_to_speech_that_a_mute_holds_back_leads_to_the_page_that_unmutes() {
    let _language = astarot_i18n::testing::use_language("en");
    let server = FakeTts::speechcpp(0.1);
    let dir = tempfile::tempdir().unwrap();
    let settings = json!({
        "OSC_QUERY": false,
        "CHECK_SOFTWARE_UPDATES": false,
        "SEND_MESSAGE_TO_VRC": false,
        "SELECTED_TRANSCRIPTION_ENGINE": null,
        "VOICE_SETTINGS": {
            "mode": "original",
            "output_device": "Windows WASAPI: CABLE Input",
            "japanese_server": "external",
            "japanese_url": server.url,
        },
    });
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
    let no_window = Err(OverlayError::Unsupported("test"));
    let realtime = start_realtime_controller(env, true, Some(support::services()), no_window);
    assert!(realtime.wait_ready(support::TIMEOUT));
    eventually("the link hears that the core is ready", || realtime.link().is_ready());
    let app = SettingsApp::new(realtime.config(), Platform::noop("test", true), FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let theme = app.theme().to_cpui_theme();
    let mut stage = Stage::new(app, theme, 480., 900.);
    stage.ctx.set_windows(control_panel_window(), &[Window::MAIN, control_panel_window()]);

    let before = realtime.snapshot().tts_generation;
    realtime.link().request_command(astarot_core::dispatch::CoreCommand::MuteVoice);
    stage.frames_until("the panel hears of the mute", |_| realtime.snapshot().tts_generation > before);
    let switch = Feature::Tts.label().to_string();
    stage.click(Role::Button, &switch);
    let words = errors::VOICE_ROUTE_MUTED.to_string();
    stage.frames_until("why text to speech is off", |stage| stage.says(&words));
    let devices = astarot_i18n::tr!(OPEN_PAGE, page = PageId::Device.label().to_string()).to_string();
    assert!(stage.find(Role::Button, &devices).is_some(), "{:?}", stage.labels(Role::Button));
    realtime.shutdown();
}
