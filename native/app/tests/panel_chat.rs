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

#[test]
fn the_bottom_bar_toggles_io_and_respects_consent_in_graph_and_settings() {
    use astarot_i18n::keys::node_graph as ng;
    use astarot_ui::{Feature, PageId};
    use cpui::Key;

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().unwrap();
    let fake_translation = astarot_translation::fake::FakeProviders::start();
    fake_translation.key("/deepl", "fake-deepl-key");
    let mut services = support::services();
    services.translation.endpoints = astarot_translation::providers::Endpoints::all_at(&fake_translation.url());

    let settings = json!({
        "OSC_QUERY": false,
        "CHECK_SOFTWARE_UPDATES": false,
        "ENABLE_TRANSLATION": false,
        "SELECTED_TRANSLATION_ENGINES": { "1": "DeepL_API", "2": "DeepL_API", "3": "DeepL_API" },
        "AUTH_KEYS": { "DeepL_API": "fake-deepl-key" },
        "SEND_MESSAGE_TO_VRC": false,
        "SEND_MESSAGE_TO_VRC_CONFIRMED": false,
        "SELECTED_TRANSCRIPTION_ENGINE": null,
        "FIRST_RUN_COMPLETED": true,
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
    let realtime = start_realtime_controller(env, true, Some(services), Err(OverlayError::Unsupported("test")));
    assert!(realtime.wait_ready(support::TIMEOUT));
    eventually("the link hears that the core is ready", || realtime.link().is_ready());
    let config = realtime.config();
    let app = SettingsApp::new(Arc::clone(&config), Platform::noop("test", true), FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let theme = app.theme().to_cpui_theme();
    let mut stage = Stage::new(app, theme, 1280., 720.);

    // Dismiss telemetry notice if it opened on first frame.
    let decide_later = astarot_i18n::keys::telemetry_notice::LATER.to_string();
    stage.frames(6);
    if stage.find(Role::Button, &decide_later).is_some() {
        stage.click(Role::Button, &decide_later);
    }

    let chat = KIND_VRCHAT_CHAT.to_string();
    let translation = Feature::Translation.label().to_string();
    let rvc = Feature::Rvc.label().to_string();
    let open_page = |page: PageId| {
        astarot_i18n::tr!(astarot_i18n::keys::main_page::feature_settings::OPEN_PAGE, page = page.label().to_string()).to_string()
    };
    let toggled_on = |stage: &Stage<SettingsApp>, name: &str| {
        stage.find(Role::Button, name).and_then(|icon| icon.toggled()) == Some(Toggled::True)
    };

    stage.frames_until("bottom bar IO icons appear", |stage| {
        stage.find(Role::Button, &chat).is_some() && stage.find(Role::Button, &translation).is_some()
    });
    // Wait until core readiness has reported RVC as blocked (no model in this empty profile).
    stage.frames_until("readiness is known", |stage| {
        stage.find(Role::Button, &rvc).and_then(|n| n.description().map(str::to_owned))
            .is_some_and(|desc| desc != astarot_i18n::keys::vr_pages::STATE_OFF.to_string())
    });

    // 1. Translation toggles on and off directly from the main window's bottom bar.
    assert!(!toggled_on(&stage, &translation));
    stage.click(Role::Button, &translation);
    stage.frames_until("translation turns on", |stage| toggled_on(stage, &translation) && config.read(keys::ENABLE_TRANSLATION));
    stage.click(Role::Button, &translation);
    stage.frames_until("translation turns off", |stage| !toggled_on(stage, &translation) && !config.read(keys::ENABLE_TRANSLATION));

    // 2. Blocked feature (RVC without a model) sends nothing and shows reason + settings link.
    let rvc_link = open_page(PageId::Rvc);
    stage.click(Role::Button, &rvc);
    stage.frames_until("blocked reason shows with link", |stage| stage.find(Role::Button, &rvc_link).is_some());
    assert!(!toggled_on(&stage, &rvc));
    // Pressing the same blocked icon again hides the reason.
    stage.click(Role::Button, &rvc);
    stage.frames_until("blocked reason hides", |stage| stage.find(Role::Button, &rvc_link).is_none());

    // 3. VRChat chatbox before consent: never turns on, shows link to VRChat settings, link opens it.
    let vrc_link = open_page(PageId::Vrchat);
    stage.click(Role::Button, &chat);
    stage.frames_until("chat consent link appears", |stage| stage.find(Role::Button, &vrc_link).is_some());
    assert!(!config.read(keys::SEND_MESSAGE_TO_VRC) && !config.read(keys::SEND_MESSAGE_TO_VRC_CONFIRMED) && !toggled_on(&stage, &chat));
    stage.click(Role::Button, &vrc_link);
    stage.frames_until("settings opens on VRChat page", |stage| {
        !stage.app.is_graph_workspace() && stage.app.settings_frame_mut().page() == PageId::Vrchat
    });

    // 4. On Settings screen, VRChat chatbox omits self-links while blocked and toggles once confirmed.
    stage.click(Role::Button, &chat);
    stage.frames(5);
    assert!(stage.find(Role::Button, &vrc_link).is_none(), "no link to the page already open");
    config.write(keys::SEND_MESSAGE_TO_VRC_CONFIRMED, true).unwrap();
    stage.frames(5);
    for on in [true, false] {
        stage.click(Role::Button, &chat);
        stage.frames_until("core updates send_message_to_vrc", |_| config.read(keys::SEND_MESSAGE_TO_VRC) == on);
        stage.frames_until("bottom bar chat icon reflects it", |stage| {
            toggled_on(stage, &chat) == on && !stage.node(Role::Button, &chat).is_disabled()
        });
    }

    // 5. Narrow window: "+N" overflow button opens a popover with the hidden icons, which also toggle.
    stage.target = cpui::Offscreen::new(150., 600., 1.0).expect("offscreen");
    stage.frames(6);
    let more = ng::lights::MORE.to_string();
    assert!(stage.find(Role::Button, &more).is_some(), "overflow button appears in narrow bar");
    assert!(stage.find(Role::Button, &chat).is_none(), "chat is hidden behind overflow");
    stage.click(Role::Button, &more);
    stage.frames(4);
    assert!(stage.find(Role::Button, &chat).is_some(), "hidden icon reachable inside popover");
    stage.click(Role::Button, &chat);
    stage.frames_until("toggled from overflow popover", |_| config.read(keys::SEND_MESSAGE_TO_VRC));
    stage.frames_until("popover icon shows on", |stage| toggled_on(stage, &chat));
    stage.key(Key::Escape);
    stage.frames(4);
    assert_eq!(stage.node(Role::Button, &more).toggled(), Some(Toggled::False));

    realtime.shutdown();
}
