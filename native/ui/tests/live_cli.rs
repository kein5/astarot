//! Integration tests for desktop UI + Live CLI control wiring (ADR-029, PR 5).

use astarot_core::Options;
use astarot_core::config::{Environment, Platform as CorePlatform, keys, secrets::MemoryStore};
use astarot_core::controller::live::{
    LiveRequest, LiveUiSink,
    transport::{ENDPOINT_FILE_NAME, LiveClient, LiveIpcHost},
};
use astarot_core::controller::messages::plan::graph::PlanError;
use astarot_overlay::NoopOverlayBackend;
use astarot_platform::{AppCommand, LiveCliUiCommand, Platform};
use astarot_ui::live_cli::{LiveUiBridge, apply_live_cli_toggle};
use astarot_ui::{RealtimeController, SettingsApp};
use segal_cpui::FontConfig;
use serde_json::json;
use std::sync::Arc;

fn start_controller(dir: &std::path::Path) -> Arc<RealtimeController> {
    let env = Environment {
        version: "0.11.0-test".into(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform: CorePlatform::current(),
        compute_devices: vec![json!({"device": "cpu", "device_index": 0, "device_name": "CPU"})],
        devices: None,
        websocket_token: Some("test-ws-token".into()),
    };
    let mut options = Options::new(env);
    options.services.secret_store = Arc::new(|_| MemoryStore::new());
    let controller = RealtimeController::start(
        options,
        Ok(Box::new(NoopOverlayBackend::default())),
    );
    // Wait briefly until backend core is ready.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !controller.link().is_ready() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    controller
}

#[test]
fn startup_flag_temporarily_enables_live_ipc_within_preapproved_cap_and_ui_disable_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let controller = start_controller(dir.path());
    let core = Arc::clone(controller.backend().core());

    // Pre-approve only workflow_write in settings; master switch remains off.
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE, true)
        .unwrap();
    assert!(!core.config().read(keys::LIVE_CLI_ENABLED));

    // Simulate `--enable-live-cli` at launch.
    core.live().enable_for_launch(core.config());
    assert!(
        !core.config().read(keys::LIVE_CLI_ENABLED),
        "--enable-live-cli must never write back to config.json"
    );

    let host = Arc::new(LiveIpcHost::new(Arc::clone(&core), "0.11.0-test"));
    assert!(host.sync().unwrap());
    assert!(dir.path().join(ENDPOINT_FILE_NAME).exists());

    let mut client = LiveClient::connect(dir.path()).unwrap();
    let caps = client.handshake().capabilities.unwrap();
    assert!(caps.workflow_write);
    assert!(!caps.workflow_switch);
    assert!(!caps.voice_unmute);
    assert!(client.request(LiveRequest::Status).is_ok());

    // Disabling live CLI from UI immediately overrides `--enable-live-cli` and stops IPC.
    apply_live_cli_toggle(&core, Some(&host), "LIVE_CLI_ENABLED", false).unwrap();
    assert!(!host.is_running());
    assert!(!dir.path().join(ENDPOINT_FILE_NAME).exists());
    let err = client.request(LiveRequest::Status).unwrap_err();
    assert!(matches!(
        err,
        PlanError::LiveDisabled | PlanError::LiveUnavailable
    ));

    // Second-launch single-instance wake forwarding never re-enables live CLI.
    let platform = Platform::noop("0.11.0-test", false);
    platform.commands.send(AppCommand::ShowMainWindow);
    assert!(!core.live().effective_policy(core.config()).0);
    assert!(!host.sync().unwrap());

    host.stop();
    controller.shutdown();
}

#[test]
fn editor_sync_and_live_unmute_banner_persist_and_quick_remute_works() {
    let dir = tempfile::tempdir().unwrap();
    let controller = start_controller(dir.path());
    let core = Arc::clone(controller.backend().core());
    let platform = Platform::noop("0.11.0-test", false);

    core.live().require_editor_sync();
    let bridge = Arc::new(LiveUiBridge::new(Arc::clone(&platform.commands)));
    core.live()
        .set_ui_sink(Arc::clone(&bridge) as Arc<dyn LiveUiSink>);
    let host = Arc::new(LiveIpcHost::new(Arc::clone(&core), "0.11.0-test"));

    let mut app = SettingsApp::new(
        Arc::clone(core.config()),
        platform.clone(),
        FontConfig::default(),
    )
    .with_realtime(Arc::clone(&controller))
    .with_live_cli(Arc::clone(&host), Arc::clone(&bridge));

    // Editor state is now synced and clean.
    let ed = core.live().editor_snapshot();
    assert!(ed.synced);
    assert!(!ed.dirty);

    // Enable live CLI + voice unmute from UI toggle helper.
    apply_live_cli_toggle(&core, Some(&host), "LIVE_CLI_ENABLED", true).unwrap();
    apply_live_cli_toggle(&core, Some(&host), "LIVE_CLI_ALLOW_VOICE_UNMUTE", true).unwrap();
    assert!(host.is_running());

    // User mutes voice output themselves.
    assert!(core.live_remute_output_as_user());
    assert!(core.live_voice_muted());

    // External CLI reads status observation token (waiting for VoiceRoute worker to settle)
    // and unmutes via real IPC.
    let mut client = LiveClient::connect(dir.path()).unwrap();
    let wait_route_settled = |client: &mut LiveClient| -> serde_json::Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let status = client.request(LiveRequest::Status).unwrap();
            let route = &status["voice"]["route"];
            if route["closed"].as_bool() != Some(true)
                && route["preparing"].as_bool() != Some(true)
                && route["pending"].as_bool() != Some(true)
                && route["error"].is_null()
            {
                return status;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "voice route stayed transitioning: {route}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let status = wait_route_settled(&mut client);
    let obs = status["voice"]["observationToken"]
        .as_str()
        .unwrap()
        .to_owned();
    let unmuted = client
        .request(LiveRequest::UnmuteVoice {
            expected_observation: obs,
        })
        .unwrap();
    assert_eq!(unmuted["committed"], json!(true));
    let _ = wait_route_settled(&mut client);
    assert!(!core.live_voice_muted());

    // Persistent unmute banner is retained (even without rendering a frame / while minimized).
    let banner = bridge
        .active_unmute_banner()
        .expect("persistent unmute banner should be set");
    assert!(banner.user_muted_before);

    // AppCommands received the VoiceUnmuted command for UI wakeup.
    let drained = platform.commands.drain();
    assert!(drained.iter().any(|cmd| matches!(
        cmd,
        AppCommand::LiveCli(LiveCliUiCommand::VoiceUnmuted {
            user_muted_before: true,
            ..
        })
    )));

    // One-click Re-mute immediately mutes output again and clears the banner.
    assert!(app.trigger_live_banner_remute());
    assert!(core.live_voice_muted());
    assert!(bridge.active_unmute_banner().is_none());

    host.stop();
    controller.shutdown();
}

#[test]
fn unmute_warning_copy_is_localized_in_en_and_ja() {
    {
        let _guard = astarot_i18n::testing::use_language("en");
        let warning =
            astarot_i18n::keys::config_page::advanced_settings::live_cli_allow_voice_unmute::WARNING
                .to_string();
        assert!(warning.contains("mute"), "EN warning: {warning}");
        assert!(warning.contains("unmute"), "EN warning: {warning}");
    }
    {
        let _guard = astarot_i18n::testing::use_language("ja");
        let warning =
            astarot_i18n::keys::config_page::advanced_settings::live_cli_allow_voice_unmute::WARNING
                .to_string();
        assert!(warning.contains("ミュート"), "JA warning: {warning}");
        assert!(warning.contains("外部ツール"), "JA warning: {warning}");
    }
}
