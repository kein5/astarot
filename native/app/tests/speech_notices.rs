//! The notice that a message was not read aloud (#2607), on the main window over a running core.
//! The speech server is a stand-in that stops answering after text to speech was turned on. No
//! audio is made, and no output device is opened.

#[path = "../../core/tests/common/fake_tts.rs"]
#[allow(dead_code)]
mod fake_tts;
mod support;

use std::sync::Arc;

use astarot_i18n::keys::voice_ui::unread;
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use astarot_ui::core_link::endpoint;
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
        let generation = run.read("voice_status")["tts_generation"].clone();
        run.link.request(&endpoint::run("enable_tts"), Some(&json!({ "generation": generation })));
        run.link.backend().dispatcher().wait_idle(support::TIMEOUT);
        run.read("voice_status")["tts_enabled"] == true
    });

    server.kill();
    run.link.request(&endpoint::run("send_message_box"), Some(&json!({ "id": "m-1", "message": "こんにちは" })));
    eventually("the core reports the failure", || run.read("voice_status")["last_error"] == "transport_error");
    let words = unread::CONNECTION.to_string();
    stage.frames_until("the notice", |stage| stage.says(&words));
}
