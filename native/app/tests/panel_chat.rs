//! Sending to VRChat on the control panel, over a running core: its icon turns the setting on only
//! after the user has turned it on once where the app asks for it. Nothing is sent here.

mod support;

use std::sync::Arc;

use astarot_app::start_realtime_controller;
use astarot_core::config::{Environment, Platform as CorePlatform, keys};
use astarot_i18n::keys::node_graph::stage2::KIND_VRCHAT_CHAT;
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::settings::control_panel_window;
use astarot_ui::SettingsApp;
use cpui::Window;
use cpui::accesskit::{Role, Toggled};
use segal_cpui::FontConfig;
use serde_json::json;
use support::{Stage, eventually};

#[test]
fn the_panel_turns_sending_to_vrchat_on_only_after_the_user_did_in_the_settings() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().unwrap();
    let settings = json!({
        "OSC_QUERY": false,
        "CHECK_SOFTWARE_UPDATES": false,
        "SEND_MESSAGE_TO_VRC": false,
        "SEND_MESSAGE_TO_VRC_CONFIRMED": false,
        "SELECTED_TRANSCRIPTION_ENGINE": null,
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
    let realtime = start_realtime_controller(env, true, Some(support::services()), Err(OverlayError::Unsupported("test")));
    assert!(realtime.wait_ready(support::TIMEOUT));
    eventually("the link hears that the core is ready", || realtime.link().is_ready());
    let config = realtime.config();
    let app = SettingsApp::new(Arc::clone(&config), Platform::noop("test", true), FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let theme = app.theme().to_cpui_theme();
    let mut stage = Stage::new(app, theme, 340., 520.);
    stage.ctx.set_windows(control_panel_window(), &[Window::MAIN, control_panel_window()]);
    let chat = KIND_VRCHAT_CHAT.to_string();
    let sends = |stage: &Stage<SettingsApp>| stage.find(Role::Button, &chat).and_then(|icon| icon.toggled()) == Some(Toggled::True);
    stage.frames_until("the icon", |stage| stage.find(Role::Button, &chat).is_some());

    // Never agreed to: the press leads to the settings, and the core is asked for nothing.
    stage.click(Role::Button, &chat);
    stage.frames(20);
    assert!(!config.read(keys::SEND_MESSAGE_TO_VRC) && !config.read(keys::SEND_MESSAGE_TO_VRC_CONFIRMED) && !sends(&stage));
    let page = astarot_i18n::tr!(astarot_i18n::keys::main_page::feature_settings::OPEN_PAGE, page = astarot_ui::PageId::Vrchat.label().to_string());
    assert!(stage.find(Role::Button, &page.to_string()).is_some(), "{:?}", stage.labels(Role::Button));

    // Agreed to once: the icon turns it on and off.
    config.write(keys::SEND_MESSAGE_TO_VRC_CONFIRMED, true).unwrap();
    stage.frames(5);
    for on in [true, false] {
        stage.click(Role::Button, &chat);
        stage.frames_until("the core has it", |_| config.read(keys::SEND_MESSAGE_TO_VRC) == on);
        stage.frames_until("the icon shows it", |stage| sends(stage) == on && !stage.node(Role::Button, &chat).is_disabled());
    }
    realtime.shutdown();
}
