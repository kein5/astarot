//! End-to-end subprocess tests for `astarot-cli --mode live` (ADR-029, PR 6).

use astarot_core::backend::{Backend, Options, Sink};
use astarot_core::config::{Environment, Platform, keys, secrets::MemoryStore};
use astarot_core::controller::Core;
use astarot_core::controller::live::{
    LiveFeature, LiveFeatureStarter, LiveUiEvent, LiveUiSink, MuteOrigin,
    transport::LiveIpcHost,
};
use astarot_core::controller::messages::plan::graph::PlanError;
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct OkUiSink;
impl LiveUiSink for OkUiSink {
    fn notify(&self, _event: LiveUiEvent) {}
    fn register_unmute_notice(&self, _request_id: u64, _previous_origin: MuteOrigin) -> Result<(), String> {
        Ok(())
    }
    fn commit_unmute_notice(&self, _request_id: u64, _previous_origin: MuteOrigin) -> Result<(), String> {
        Ok(())
    }
    fn cancel_unmute_notice(&self, _request_id: u64, _reason: &str) {}
}

struct OkFeatureStarter;
impl LiveFeatureStarter for OkFeatureStarter {
    fn start(&self, core: &Core, feature: LiveFeature) -> Result<(), PlanError> {
        if feature == LiveFeature::Translation {
            let _ = core.config().write(keys::ENABLE_TRANSLATION, true);
        }
        Ok(())
    }
}

fn start_live_backend(dir: &Path) -> Backend {
    let env = Environment {
        version: "0.11.0-test".into(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform: Platform::current(),
        compute_devices: vec![json!({"device": "cpu", "device_index": 0, "device_name": "CPU"})],
        devices: None,
        websocket_token: Some("test-ws-token".into()),
    };
    let mut options = Options::new(env);
    options.services.secret_store = Arc::new(|_| MemoryStore::new());
    let backend = Backend::start(
        options,
        Sink {
            line: Arc::new(|_| {}),
            exit: Arc::new(|_| {}),
        },
    );
    // Wait until backend is ready.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !backend.is_ready() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    backend.core().live().set_ui_sink(Arc::new(OkUiSink));
    backend
}

fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .arg("--config-dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("run astarot-cli")
}

fn cli_stdin(dir: &Path, args: &[&str], stdin_bytes: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .arg("--config-dir")
        .arg(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn astarot-cli");
    child.stdin.as_mut().unwrap().write_all(stdin_bytes).unwrap();
    child.wait_with_output().unwrap()
}

fn parse_json(out: &Output) -> Value {
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("invalid JSON stdout ({e}):\nstdout: {text}\nstderr: {}", String::from_utf8_lossy(&out.stderr)))
}

fn wait_route_settled(dir: &Path) -> Value {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let status = parse_json(&cli(dir, &["--mode", "live", "--json", "live", "status"]));
        let route = &status["data"]["voice"]["route"];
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
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn live_mode_never_falls_back_to_file_mode_when_app_is_offline() {
    let dir = tempfile::tempdir().unwrap();
    let out = cli(dir.path(), &["--mode", "live", "--json", "plan", "list"]);
    assert_eq!(out.status.code(), Some(5));
    let body = parse_json(&out);
    assert_eq!(body["ok"], json!(false));
    assert_eq!(body["schema"], json!("astarot-cli-2"));
    assert_eq!(body["error"]["code"], json!("LiveUnavailable"));
}

#[test]
fn startup_flag_preapproved_cap_comparison_across_three_profiles() {
    // 1. No pre-approved caps: read-only status succeeds, writes/switches/unmute denied.
    {
        let dir = tempfile::tempdir().unwrap();
        let backend = start_live_backend(dir.path());
        let core = backend.core();
        core.live().enable_for_launch(core.config());
        let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
        assert!(host.sync().unwrap());

        let status = cli(dir.path(), &["--mode", "live", "--json", "live", "status"]);
        assert_eq!(status.status.code(), Some(0));
        let save = cli(
            dir.path(),
            &["--mode", "live", "--json", "plan", "save", "default", "--name", "Blocked"],
        );
        assert_eq!(save.status.code(), Some(5));
        assert_eq!(parse_json(&save)["error"]["code"], json!("CapabilityDenied"));
        host.stop();
        backend.kill_and_wait(Duration::from_secs(3));
    }

    // 2. Write-only pre-approved cap: save works, apply & unmute denied.
    {
        let dir = tempfile::tempdir().unwrap();
        let backend = start_live_backend(dir.path());
        let core = backend.core();
        core.config()
            .write(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE, true)
            .unwrap();
        core.live().enable_for_launch(core.config());
        let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
        assert!(host.sync().unwrap());

        let save = cli(
            dir.path(),
            &["--mode", "live", "--json", "plan", "save", "default", "--name", "Allowed"],
        );
        assert_eq!(save.status.code(), Some(0));
        let apply = cli(
            dir.path(),
            &["--mode", "live", "--json", "plan", "apply", "Allowed"],
        );
        assert_eq!(apply.status.code(), Some(5));
        assert_eq!(parse_json(&apply)["error"]["code"], json!("CapabilityDenied"));
        host.stop();
        backend.kill_and_wait(Duration::from_secs(3));
    }

    // 3. Unmute-only pre-approved cap: unmute succeeds, write & mute denied.
    {
        let dir = tempfile::tempdir().unwrap();
        let backend = start_live_backend(dir.path());
        let core = backend.core();
        core.config()
            .write(keys::LIVE_CLI_ALLOW_VOICE_UNMUTE, true)
            .unwrap();
        core.live().enable_for_launch(core.config());
        assert!(core.live_remute_output_as_user());
        let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
        assert!(host.sync().unwrap());

        let mute = cli(dir.path(), &["--mode", "live", "--json", "live", "voice", "mute"]);
        assert_eq!(mute.status.code(), Some(5));
        assert_eq!(parse_json(&mute)["error"]["code"], json!("CapabilityDenied"));

        let status = wait_route_settled(dir.path());
        let obs = status["data"]["voice"]["observationToken"]
            .as_str()
            .unwrap()
            .to_owned();
        let unmute = cli(
            dir.path(),
            &[
                "--mode",
                "live",
                "--json",
                "live",
                "voice",
                "unmute",
                "--expected-observation",
                &obs,
            ],
        );
        assert_eq!(unmute.status.code(), Some(0));
        assert_eq!(parse_json(&unmute)["data"]["committed"], json!(true));
        host.stop();
        backend.kill_and_wait(Duration::from_secs(3));
    }
}

#[test]
fn stage2_live_edit_apply_dirty_busy_delete_undo_and_reorder() {
    let dir = tempfile::tempdir().unwrap();
    let backend = start_live_backend(dir.path());
    let core = backend.core();
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH, true)
        .unwrap();
    let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
    assert!(host.sync().unwrap());

    // Save two workflows.
    let s1 = cli(dir.path(), &["--mode", "live", "--json", "plan", "save", "default", "--name", "Alpha"]);
    assert_eq!(s1.status.code(), Some(0));
    let s1_body = parse_json(&s1);
    assert_eq!(s1_body["schema"], json!("astarot-cli-2"));
    assert_eq!(s1_body["warnings"], json!([]));
    assert_eq!(s1_body["data"]["action"], json!("saved"));
    let id1 = s1_body["data"]["document"]["projectId"].as_u64().unwrap();

    let s2 = cli(dir.path(), &["--mode", "live", "--json", "plan", "save", "default", "--name", "Beta"]);
    assert_eq!(s2.status.code(), Some(0));
    let id2 = parse_json(&s2)["data"]["document"]["projectId"].as_u64().unwrap();

    // Live Schema 3 graph batch edit on Alpha.
    let batch = json!([
        {"op": "setPlanField", "key": "plan.name", "value": "AlphaEdited"}
    ]);
    let b_out = cli_stdin(
        dir.path(),
        &["--mode", "live", "--json", "graph", "batch", &format!("id:{id1}"), "-"],
        batch.to_string().as_bytes(),
    );
    assert_eq!(b_out.status.code(), Some(0));
    assert_eq!(parse_json(&b_out)["data"]["document"]["name"], json!("AlphaEdited"));

    // Dirty UI editor rejects apply with exit 4 (EditorDirty).
    core.live().update_editor_state(Some(id1), true);
    let dirty_apply = cli(dir.path(), &["--mode", "live", "--json", "plan", "apply", &format!("id:{id1}")]);
    assert_eq!(dirty_apply.status.code(), Some(4));
    assert_eq!(parse_json(&dirty_apply)["error"]["code"], json!("EditorDirty"));

    // Busy app takes precedence over EditorDirty -> exit 5 (WorkflowBusy).
    core.config().write(keys::ENABLE_TRANSLATION, true).unwrap();
    let busy_apply = cli(dir.path(), &["--mode", "live", "--json", "plan", "apply", &format!("id:{id1}")]);
    assert_eq!(busy_apply.status.code(), Some(5));
    assert_eq!(parse_json(&busy_apply)["error"]["code"], json!("WorkflowBusy"));

    // Idle and clean editor -> apply succeeds.
    core.config().write(keys::ENABLE_TRANSLATION, false).unwrap();
    core.live().update_editor_state(Some(id1), false);
    let ok_apply = cli(dir.path(), &["--mode", "live", "--json", "plan", "apply", &format!("id:{id1}")]);
    assert_eq!(ok_apply.status.code(), Some(0));

    // Reorder workflows with matching --expected-order, and reject stale order.
    let expected = format!("{id1},{id2}");
    let reord = cli(
        dir.path(),
        &[
            "--mode",
            "live",
            "--json",
            "plan",
            "reorder",
            &id2.to_string(),
            &id1.to_string(),
            "--expected-order",
            &expected,
        ],
    );
    assert_eq!(reord.status.code(), Some(0));
    let stale_reord = cli(
        dir.path(),
        &[
            "--mode",
            "live",
            "--json",
            "plan",
            "reorder",
            &id1.to_string(),
            &id2.to_string(),
            "--expected-order",
            &expected,
        ],
    );
    assert_eq!(stale_reord.status.code(), Some(4));
    assert_eq!(parse_json(&stale_reord)["error"]["code"], json!("RevisionConflict"));

    // 3-field delete: wrong name fails (4), dry-run previews (0), exact match deletes, undo restores.
    let bad_rm = cli(
        dir.path(),
        &[
            "--mode",
            "live",
            "--json",
            "plan",
            "rm",
            &format!("id:{id2}"),
            "--expected-rev",
            "1",
            "--confirm-name",
            "beta",
        ],
    );
    assert_eq!(bad_rm.status.code(), Some(4));
    assert_eq!(parse_json(&bad_rm)["error"]["code"], json!("RevisionConflict"));

    let dry_rm = cli(
        dir.path(),
        &[
            "--mode",
            "live",
            "--json",
            "--dry-run",
            "plan",
            "rm",
            &format!("id:{id2}"),
            "--expected-rev",
            "1",
            "--confirm-name",
            "Beta",
        ],
    );
    assert_eq!(dry_rm.status.code(), Some(0));
    assert_eq!(parse_json(&dry_rm)["data"]["dryRun"], json!(true));

    let rm = cli(
        dir.path(),
        &[
            "--mode",
            "live",
            "--json",
            "plan",
            "rm",
            &format!("id:{id2}"),
            "--expected-rev",
            "1",
            "--confirm-name",
            "Beta",
        ],
    );
    assert_eq!(rm.status.code(), Some(0));
    let undo_token = parse_json(&rm)["data"]["undoToken"]
        .as_str()
        .unwrap()
        .to_owned();

    let undo = cli(
        dir.path(),
        &["--mode", "live", "--json", "plan", "undo-delete", "--token", &undo_token],
    );
    assert_eq!(undo.status.code(), Some(0));
    let undo_body = parse_json(&undo);
    assert_eq!(undo_body["data"]["restored"], json!(true));
    assert_eq!(undo_body["data"]["id"], json!(id2));

    host.stop();
    backend.kill_and_wait(Duration::from_secs(3));
}

#[test]
fn stage3_start_mute_unmute_and_watch_streaming() {
    let dir = tempfile::tempdir().unwrap();
    let backend = start_live_backend(dir.path());
    let core = backend.core();
    core.live().set_feature_starter(Arc::new(OkFeatureStarter));
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_START_PASSIVE, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_VOICE_MUTE, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_VOICE_UNMUTE, true)
        .unwrap();

    let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
    assert!(host.sync().unwrap());

    // Start `live watch` subprocess.
    let watch_child = Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .arg("--config-dir")
        .arg(dir.path())
        .args(["--mode", "live", "--json", "live", "watch"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn watch");
    std::thread::sleep(Duration::from_millis(150));

    // Stage 3 start (D2 uniform minimal object `{feature, active, changed}`).
    let start_out = cli(dir.path(), &["--mode", "live", "--json", "live", "start", "translation"]);
    assert_eq!(start_out.status.code(), Some(0));
    let start_body = parse_json(&start_out);
    assert_eq!(start_body["warnings"], json!([]));
    assert_eq!(
        start_body["data"],
        json!({"feature": "translation", "active": true, "changed": true})
    );
    let start_again = cli(dir.path(), &["--mode", "live", "--json", "live", "start", "translation"]);
    assert_eq!(start_again.status.code(), Some(0));
    assert_eq!(
        parse_json(&start_again)["data"],
        json!({"feature": "translation", "active": true, "changed": false})
    );

    // Stage 3 output mute.
    let mute_out = cli(dir.path(), &["--mode", "live", "--json", "live", "voice", "mute"]);
    assert_eq!(mute_out.status.code(), Some(0));
    assert_eq!(parse_json(&mute_out)["data"]["muted"], json!(true));
    let settled = wait_route_settled(dir.path());

    // Stale observation token fails with exit 4 (RevisionConflict).
    let stale_unmute = cli(
        dir.path(),
        &[
            "--mode",
            "live",
            "--json",
            "live",
            "voice",
            "unmute",
            "--expected-observation",
            "0:stale:0",
        ],
    );
    assert_eq!(stale_unmute.status.code(), Some(4));
    assert_eq!(parse_json(&stale_unmute)["error"]["code"], json!("RevisionConflict"));

    // Fresh observation token succeeds.
    let obs = settled["data"]["voice"]["observationToken"]
        .as_str()
        .unwrap()
        .to_owned();
    let unmute_out = cli(
        dir.path(),
        &[
            "--mode",
            "live",
            "--json",
            "live",
            "voice",
            "unmute",
            "--expected-observation",
            &obs,
        ],
    );
    assert_eq!(unmute_out.status.code(), Some(0));
    assert_eq!(parse_json(&unmute_out)["data"]["committed"], json!(true));

    // Stop server -> watch child exits cleanly and printed enveloped NDJSON events with monotonic seq (D5).
    host.stop();
    let watch_out = watch_child.wait_with_output().unwrap();
    assert_eq!(watch_out.status.code(), Some(0));
    let lines: Vec<Value> = String::from_utf8_lossy(&watch_out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(lines.len() >= 2, "expected watch events, got {lines:?}");
    let mut prev_seq = 0u64;
    for env in &lines {
        assert_eq!(env["ok"], json!(true));
        assert_eq!(env["schema"], json!("astarot-cli-2"));
        assert_eq!(env["warnings"], json!([]));
        let ev = &env["data"];
        let seq = ev["seq"].as_u64().unwrap();
        assert!(seq > prev_seq, "watch seq must be monotonic: {lines:?}");
        assert_eq!(ev["bootGeneration"], json!(core.live().boot_generation()));
        prev_seq = seq;
    }

    backend.kill_and_wait(Duration::from_secs(3));
}

fn mcp_session(dir: &Path, calls: &str) -> Vec<Value> {
    let input = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-11-25","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}
{{"jsonrpc":"2.0","method":"notifications/initialized"}}
{calls}
"#
    );
    let out = cli_stdin(dir, &["--mode", "live", "live", "mcp"], input.as_bytes());
    assert!(out.status.success(), "{out:?}");
    let replies: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(replies[0]["result"]["capabilities"], json!({"tools":{}}));
    replies
}

#[test]
fn mcp_only_returns_pipeline_flags_over_live_ipc() {
    let dir = tempfile::tempdir().unwrap();
    let backend = start_live_backend(dir.path());
    let core = backend.core();
    core.live().enable_for_launch(core.config());
    let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
    assert!(host.sync().unwrap());
    let status = parse_json(&cli(
        dir.path(),
        &["--mode", "live", "--json", "live", "status"],
    ));
    let replies = mcp_session(
        dir.path(),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"astarot_pipeline_activity","arguments":{}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"astarot_pipeline_readiness"}}"#,
    );
    assert_eq!(replies.len(), 4);
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["name"], "astarot_pipeline_activity");
    assert_eq!(tools[1]["name"], "astarot_pipeline_readiness");
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );
    assert_eq!(replies[2]["id"], "a");
    let data = &status["data"];
    for (reply, ready) in [(&replies[2], false), (&replies[3], true)] {
        let flags = &reply["result"]["structuredContent"];
        assert_eq!(flags.as_object().unwrap().len(), 5);
        for (key, active) in [
            ("tts", "tts"),
            ("rvc", "rvc"),
            ("translation", "translation"),
            ("asrMic", "mic"),
            ("asrListening", "listening"),
        ] {
            assert!(flags[key].is_boolean());
            assert_eq!(
                &flags[key],
                if ready {
                    &data["featureReadiness"][active]["ready"]
                } else {
                    &data["features"][active]
                }
            );
        }
        assert_eq!(
            reply["result"],
            json!({"structuredContent":flags,"content":[{"type":"text","text":flags.to_string()}]})
        );
    }
    host.stop();
    backend.kill_and_wait(Duration::from_secs(3));
}

#[test]
fn mcp_rejects_other_operations_and_reports_offline_without_file_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let replies = mcp_session(
        dir.path(),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"start_mic"}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"astarot_pipeline_activity","arguments":{"request":"send"}}}
{"jsonrpc":"2.0","id":4,"method":"live/start"}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"astarot_pipeline_activity"}}"#,
    );
    assert_eq!(replies.len(), 5);
    assert_eq!(replies[1]["error"]["code"], -32602);
    assert_eq!(replies[2]["error"]["code"], -32602);
    assert_eq!(replies[3]["error"]["code"], -32601);
    assert_eq!(
        replies[4]["result"],
        json!({"isError":true,"content":[{"type":"text","text":"ASTAROT status unavailable"}]})
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[test]
fn mcp_keeps_session_alive_after_near_limit_request_id() {
    let dir = tempfile::tempdir().unwrap();
    let long_id = "x".repeat(262_080);
    let calls = format!(
        r#"{{"jsonrpc":"2.0","id":"{long_id}","method":"unknown/method"}}
{{"jsonrpc":"2.0","id":2,"method":"ping"}}"#
    );
    assert!(calls.lines().next().unwrap().len() < 256 * 1024);
    let replies = mcp_session(dir.path(), &calls);
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[1]["id"], Value::Null);
    assert_eq!(replies[1]["error"]["code"], -32600);
    assert_eq!(replies[2]["id"], 2);
    assert_eq!(replies[2]["result"], json!({}));
}
