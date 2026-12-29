//! Integration tests for OS-native live CLI IPC transport and discovery (ADR-029, PR 4).

mod common;

use astarot_core::config::{Platform, keys};
use astarot_core::controller::live::{
    LIVE_PROTOCOL_VERSION, LiveRequest,
    transport::{
        ClientFrame, ENDPOINT_FILE_NAME, EndpointRecord, LiveClient, LiveIpcHost, ServerFrame,
        read_endpoint_record, remove_endpoint_record_if_matching,
    },
};
use astarot_core::controller::messages::plan::graph::PlanError;
use common::fake_audio::FakeAudio;
use common::fake_voice::FakeVoice;
use common::{Setup, Ui};
use serde_json::json;
#[cfg(unix)]
use std::path::Path;
use std::{fs, sync::Arc, time::Duration};

fn start_ui() -> Ui {
    let voice = FakeVoice::new();
    let audio = FakeAudio::new();
    let mut setup = Setup {
        platform: Platform::current(),
        ..Setup::default()
    };
    setup.services.voice = voice.platform();
    setup.services.audio = audio.platform();
    let ui = Ui::with(setup);
    ui.ready();
    ui
}

#[test]
fn default_off_creates_no_socket_or_discovery_file() {
    let ui = start_ui();
    let core = Arc::clone(ui.backend.core());
    let state_dir = core.config().environment().state_dir.clone();
    let host = LiveIpcHost::new(core, "0.11.0-test");

    assert!(!host.sync().unwrap());
    assert!(!host.is_running());
    assert!(!state_dir.join(ENDPOINT_FILE_NAME).exists());
    assert_eq!(
        LiveClient::connect(&state_dir).err(),
        Some(PlanError::LiveUnavailable)
    );
}

#[test]
fn round_trip_handshake_requests_watch_and_permissions() {
    let ui = start_ui();
    let core = Arc::clone(ui.backend.core());
    let state_dir = core.config().environment().state_dir.clone();
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_VOICE_MUTE, true)
        .unwrap();

    let host = LiveIpcHost::new(Arc::clone(&core), "0.11.0-test");
    assert!(host.sync().unwrap());
    assert!(host.is_running());

    let record = read_endpoint_record(&state_dir).unwrap();
    assert_eq!(record.protocol, LIVE_PROTOCOL_VERSION);
    assert_eq!(record.pid, std::process::id());
    assert_eq!(record.instance.len(), 32);
    assert_eq!(record.app_version, "0.11.0-test");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = fs::metadata(state_dir.join(ENDPOINT_FILE_NAME))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        let sock_mode = fs::metadata(&record.endpoint)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(sock_mode, 0o600);
    }

    let mut client = LiveClient::connect(&state_dir).unwrap();
    assert!(client.handshake().ok);
    assert_eq!(
        client.handshake().app_version.as_deref(),
        Some("0.11.0-test")
    );
    assert!(client.handshake().capabilities.unwrap().workflow_write);
    assert!(!client.handshake().capabilities.unwrap().workflow_switch);

    let status = client.status().unwrap();
    assert_eq!(status.protocol, LIVE_PROTOCOL_VERSION);

    let plans = client.list_plans().unwrap();
    assert!(!plans.is_empty());

    // Start a watch subscriber on a second connection.
    let watcher = LiveClient::connect(&state_dir).unwrap();
    let mut watch_stream = watcher.start_watch().unwrap();

    // Perform a Stage 3 mute via the first client; watcher receives an event.
    let muted = client.request(LiveRequest::MuteVoice).unwrap();
    assert_eq!(muted.to_value()["muted"], json!(true));

    let event = watch_stream
        .next_event(Duration::from_secs(3))
        .unwrap()
        .expect("watch should receive voice_muted event");
    assert_eq!(event.kind(), "voice_muted");
    assert_eq!(event.boot_generation, core.live().boot_generation());
    assert!(event.seq >= 1);

    // Unpermitted switch is still refused over IPC.
    assert_eq!(
        client.request(LiveRequest::ApplyWorkflow {
            id: 0,
            expected_rev: None,
        }),
        Err(PlanError::CapabilityDenied("workflowSwitch".into()))
    );

    #[cfg(unix)]
    let endpoint_path = record.endpoint.clone();
    host.stop();
    assert!(!state_dir.join(ENDPOINT_FILE_NAME).exists());
    #[cfg(unix)]
    assert!(!Path::new(&endpoint_path).exists());
}

#[test]
fn rejects_protocol_mismatch_wrong_instance_and_stale_endpoint() {
    let ui = start_ui();
    let core = Arc::clone(ui.backend.core());
    let state_dir = core.config().environment().state_dir.clone();
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();

    let host = LiveIpcHost::new(Arc::clone(&core), "0.11.0-test");
    assert!(host.sync().unwrap());
    let record = read_endpoint_record(&state_dir).unwrap();

    // Wrong protocol version (including legacy `protocol: 1` under `astarot-cli-2`, D6).
    for legacy_proto in [1u32, 99u32] {
        let bad_proto = EndpointRecord {
            protocol: legacy_proto,
            ..record.clone()
        };
        assert_eq!(
            LiveClient::connect_record(&bad_proto).err(),
            Some(PlanError::ProtocolMismatch)
        );
    }

    // Server also rejects a raw `protocol: 1` handshake sent directly over the socket.
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        let mut raw = UnixStream::connect(&record.endpoint).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let req = json!({"protocol": 1, "instance": record.instance});
        writeln!(raw, "{req}").unwrap();
        raw.flush().unwrap();
        let mut line = String::new();
        BufReader::new(raw).read_line(&mut line).unwrap();
        let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["ok"], json!(false));
        assert_eq!(reply["protocol"], json!(LIVE_PROTOCOL_VERSION));
        assert_eq!(reply["error"], json!("ProtocolMismatch"));
    }

    // Wrong 128-bit instance nonce.
    let bad_instance = EndpointRecord {
        instance: "0".repeat(32),
        ..record.clone()
    };
    assert_eq!(
        LiveClient::connect_record(&bad_instance).err(),
        Some(PlanError::ProtocolMismatch)
    );

    // Stale discovery file pointing to a dead endpoint.
    let stale = EndpointRecord {
        endpoint: state_dir
            .join("does-not-exist.sock")
            .to_string_lossy()
            .into_owned(),
        ..record
    };
    assert_eq!(
        LiveClient::connect_record(&stale).err(),
        Some(PlanError::LiveUnavailable)
    );

    host.stop();
}

#[test]
fn enforces_256_kib_frame_limit_and_max_8_connections() {
    let ui = start_ui();
    let core = Arc::clone(ui.backend.core());
    let state_dir = core.config().environment().state_dir.clone();
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();

    let host = LiveIpcHost::new(Arc::clone(&core), "0.11.0-test");
    assert!(host.sync().unwrap());

    // ADR-029 limits the payload, excluding the newline. Keep the test independent
    // of the server's constants. Whitespace makes both inputs valid status requests.
    let mut raw = serde_json::to_vec(&ClientFrame::Request { id: 7, request: LiveRequest::Status }).unwrap();
    raw.resize(256 * 1024, b' ');
    raw.push(b'\n');
    let mut client = LiveClient::connect(&state_dir).unwrap();
    let reply = client.send_raw_line_for_test(&raw).unwrap();
    assert!(matches!(reply, ServerFrame::Response { id: 7, ok: true, .. }), "{reply:?}");
    raw.insert(0, b' ');
    let reply = client.send_raw_line_for_test(&raw).unwrap();
    assert!(matches!(reply, ServerFrame::Response {
        ok: false, error: Some(PlanError::SizeLimitExceeded), ..
    }), "{reply:?}");
    drop(client);

    // The server releases a slot asynchronously, including the oversized sender's.
    let connect_when_free = || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match LiveClient::connect(&state_dir) {
                Ok(client) => return client,
                Err(PlanError::LiveUnavailable) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("connection slot not released: {error:?}"),
            }
        }
    };
    let mut held = Vec::new();
    for _ in 0..8 {
        let mut c = connect_when_free();
        assert!(c.request(LiveRequest::Status).is_ok());
        held.push(c);
    }
    assert_eq!(
        LiveClient::connect(&state_dir).err(),
        Some(PlanError::LiveUnavailable)
    );

    // Dropping one connection frees a slot so a new client can connect.
    held.pop();
    let mut ninth = connect_when_free();
    assert!(ninth.request(LiveRequest::Status).is_ok());

    drop(held);
    drop(ninth);
    host.stop();
}

#[test]
fn disable_while_connected_rejects_requests_and_cleans_only_own_discovery_file() {
    let ui = start_ui();
    let core = Arc::clone(ui.backend.core());
    let state_dir = core.config().environment().state_dir.clone();
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();

    let host = LiveIpcHost::new(Arc::clone(&core), "0.11.0-test");
    assert!(host.sync().unwrap());
    let original_record = read_endpoint_record(&state_dir).unwrap();

    let mut client = LiveClient::connect(&state_dir).unwrap();
    assert!(client.request(LiveRequest::Status).is_ok());

    let mut watcher = LiveClient::connect(&state_dir)
        .unwrap()
        .start_watch()
        .unwrap();

    // Disable from UI and sync host.
    core.live().disable_from_ui(core.config());
    assert!(!host.sync().unwrap());
    assert!(!state_dir.join(ENDPOINT_FILE_NAME).exists());

    // Connected client is rejected on next request.
    let err = client.request(LiveRequest::Status).unwrap_err();
    assert!(
        matches!(err, PlanError::LiveDisabled | PlanError::LiveUnavailable),
        "unexpected error after disable: {err:?}"
    );

    // Watch stream either receives live_disabled and closes or closes immediately (EOF).
    let mut closed = false;
    for _ in 0..4 {
        match watcher.next_event(Duration::from_secs(2)) {
            Ok(None) | Err(PlanError::LiveDisabled | PlanError::LiveUnavailable) => {
                closed = true;
                break;
            }
            Ok(Some(_)) => continue,
            Err(other) => panic!("unexpected watch error after disable: {other:?}"),
        }
    }
    assert!(
        closed,
        "watch stream should terminate when live CLI is disabled"
    );

    // Generation-matched cleanup never deletes a newer server's discovery file.
    let newer = EndpointRecord {
        instance: "f".repeat(32),
        ..original_record.clone()
    };
    fs::write(
        state_dir.join(ENDPOINT_FILE_NAME),
        serde_json::to_vec_pretty(&newer).unwrap(),
    )
    .unwrap();
    remove_endpoint_record_if_matching(&state_dir, &original_record.instance);
    assert!(state_dir.join(ENDPOINT_FILE_NAME).exists());
    remove_endpoint_record_if_matching(&state_dir, &newer.instance);
    assert!(!state_dir.join(ENDPOINT_FILE_NAME).exists());
}
