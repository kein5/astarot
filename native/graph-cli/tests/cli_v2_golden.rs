//! End-to-end subprocess golden tests for `astarot-cli` (`astarot-cli-2`, Issue #3033, Decisions D1-D6).
//!
//! Runs the real `astarot-cli` binary across live mode, offline file mode, `live watch --json`,
//! `live mcp`, `plugin validate`, `plugin pack`, and all `--json` error envelope shapes.
//! Every emitted JSON payload is both validated against the typed `astarot-cli-2` Rust DTOs
//! and compared structurally against `native/graph-cli/tests/data/cli_v2_envelope_golden.json`.

use astarot_core::backend::{Backend, Options, Sink};
use astarot_core::config::{Environment, Platform, keys, secrets::MemoryStore};
use astarot_core::controller::Core;
use astarot_core::controller::live::{
    CliErrorEnvelope, CliSuccessEnvelope, LiveEvent, LiveFeature, LiveFeatureStarter, LiveResponse,
    LiveUiEvent, LiveUiSink, McpPipelineFlags, MuteOrigin, PluginPackResponse,
    PluginValidateResponse, transport::LiveIpcHost,
};
use astarot_core::controller::messages::plan::graph::{PlanError, Response as FileResponse};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const GOLDEN_PATH: &str = "tests/data/cli_v2_envelope_golden.json";

const LITERAL_KEYS: &[&str] = &[
    "ok",
    "schema",
    "kind",
    "op",
    "format",
    "code",
    "protocol",
    "valid",
    "unresolved",
    "applied",
    "deleted",
    "dryRun",
    "restored",
    "muted",
    "unmuted",
    "committed",
    "active",
    "changed",
    "feature",
    "muteOrigin",
    "previousMuteOrigin",
    "outcome",
    "action",
];

fn shape_of(value: &Value, key_hint: Option<&str>) -> Value {
    shape_of_ctx(value, key_hint, false)
}

fn shape_of_ctx(value: &Value, key_hint: Option<&str>, in_graph_node: bool) -> Value {
    match value {
        Value::Null => Value::String("null".into()),
        Value::Bool(b) => {
            if key_hint.is_some_and(|k| LITERAL_KEYS.contains(&k)) {
                Value::Bool(*b)
            } else {
                Value::String("bool".into())
            }
        }
        Value::Number(n) => {
            if key_hint == Some("schema") || key_hint == Some("protocol") {
                Value::Number(n.clone())
            } else {
                Value::String("number".into())
            }
        }
        Value::String(s) => {
            if !(in_graph_node && key_hint == Some("kind"))
                && key_hint.is_some_and(|k| LITERAL_KEYS.contains(&k))
            {
                Value::String(format!("={s}"))
            } else {
                Value::String("string".into())
            }
        }
        Value::Array(items) => {
            let child_is_node = in_graph_node || key_hint == Some("nodes");
            let mut shapes = Vec::new();
            for item in items {
                let s = shape_of_ctx(item, None, child_is_node);
                if !shapes.contains(&s) {
                    shapes.push(s);
                }
            }
            Value::Array(shapes)
        }
        Value::Object(map) => {
            if key_hint == Some("settings") {
                return Value::String("object<settings>".into());
            }
            if matches!(key_hint, Some("own" | "targets")) {
                let first_tab = map.values().next().and_then(Value::as_object);
                let first_slot = first_tab
                    .and_then(|slots| slots.values().next())
                    .map(|slot| shape_of_ctx(slot, None, false))
                    .unwrap_or_else(|| Value::String("empty".into()));
                return json!({ "<tab>": { "<slot>": first_slot } });
            }
            if key_hint == Some("engines") {
                return json!({ "<tab>": "string" });
            }
            // In subprocess tests on arbitrary hosts (Linux/Windows), readiness depends on local
            // audio/model setup; keep exact 6 canonical feature keys and verify each uniform entry.
            if key_hint == Some("featureReadiness") {
                let mut out = Map::new();
                let mut sorted_keys: Vec<&str> = map.keys().map(String::as_str).collect();
                sorted_keys.sort_unstable();
                for k in sorted_keys {
                    let entry = map[k].as_object().expect("FeatureReadinessEntry object");
                    let mut entry_keys: Vec<&str> = entry.keys().map(String::as_str).collect();
                    entry_keys.sort_unstable();
                    assert_eq!(
                        entry_keys,
                        vec!["action", "budget", "missing", "ready", "reason"],
                        "FeatureReadinessEntry must have uniform v2 keys for {k}"
                    );
                    out.insert(k.to_owned(), Value::String("FeatureReadinessEntry".into()));
                }
                return Value::Object(out);
            }
            // Route fields like `notice`, `observedMuted`, and `error` vary by OS/driver; keep
            // the exact canonical camelCase key set with normalized optionality.
            if key_hint == Some("route") {
                let mut out = Map::new();
                let mut sorted_keys: Vec<&str> = map.keys().map(String::as_str).collect();
                sorted_keys.sort_unstable();
                for k in sorted_keys {
                    let v = &map[k];
                    let tag = match k {
                        "observedMuted" | "observedDirectSuppressed" => "bool|null",
                        "error" | "notice" => "string|null",
                        "phase" => "string",
                        _ => match v {
                            Value::Bool(_) => "bool",
                            Value::Number(_) => "number",
                            Value::String(_) => "string",
                            Value::Null => "null",
                            _ => "other",
                        },
                    };
                    out.insert(k.to_owned(), Value::String(tag.into()));
                }
                return Value::Object(out);
            }
            let sorted: BTreeMap<&str, Value> = map
                .iter()
                .map(|(k, v)| (k.as_str(), shape_of_ctx(v, Some(k.as_str()), in_graph_node)))
                .collect();
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k.to_owned(), v);
            }
            Value::Object(out)
        }
    }
}

fn golden_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_PATH)
}

fn assert_matches_golden(actual: &Value) {
    let path = golden_file();
    if std::env::var_os("ASTAROT_UPDATE_CLI_V2_GOLDEN").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let pretty = format!("{}\n", serde_json::to_string_pretty(actual).unwrap());
        fs::write(&path, pretty).unwrap();
        return;
    }
    let expected_text = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("missing golden file {}: {e}", path.display());
    });
    let expected: Value = serde_json::from_str(&expected_text)
        .unwrap_or_else(|e| panic!("invalid JSON in {}: {e}", path.display()));
    assert_eq!(
        actual, &expected,
        "astarot-cli-2 envelope golden mismatch against {}",
        path.display()
    );
}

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
    let deadline = Instant::now() + Duration::from_secs(5);
    while !backend.is_ready() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    backend.core().live().set_ui_sink(Arc::new(OkUiSink));
    backend
}

fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .arg("--config-dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("run astarot-cli")
}

fn cli_no_dir(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args(args)
        .output()
        .expect("run astarot-cli")
}

fn cli_stdin(dir: &Path, args: &[&str], stdin_bytes: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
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
    serde_json::from_str(&text).unwrap_or_else(|e| {
        panic!(
            "invalid JSON stdout ({e}):\nstdout: {text}\nstderr: {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

fn wait_route_settled(dir: &Path) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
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
        assert!(Instant::now() < deadline, "voice route stayed transitioning: {route}");
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn cli_v2_end_to_end_envelopes_match_golden_shapes() {
    let live_dir = tempfile::tempdir().unwrap();
    let backend = start_live_backend(live_dir.path());
    let core = backend.core();
    core.live().set_feature_starter(Arc::new(OkFeatureStarter));
    core.config().write(keys::LIVE_CLI_ENABLED, true).unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_START_PASSIVE, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_START_VOICE_OUT, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_VOICE_MUTE, true)
        .unwrap();
    core.config()
        .write(keys::LIVE_CLI_ALLOW_VOICE_UNMUTE, true)
        .unwrap();
    let host = LiveIpcHost::new(Arc::clone(core), "0.11.0-test");
    assert!(host.sync().unwrap());

    let mut live_envelopes = BTreeMap::<String, Value>::new();
    let mut record_live = |name: &str, out: Output| -> Value {
        assert_eq!(
            out.status.code(),
            Some(0),
            "{name} failed: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let val = parse_json(&out);
        let typed: CliSuccessEnvelope<LiveResponse> = serde_json::from_value(val.clone())
            .unwrap_or_else(|e| {
                panic!("typed CliSuccessEnvelope<LiveResponse> failed for {name}: {e}\n{val}")
            });
        assert!(typed.ok);
        assert_eq!(typed.schema, "astarot-cli-2");
        assert!(val.get("warnings").is_some_and(Value::is_array), "D3 requires warnings array: {val}");
        live_envelopes.insert(name.to_owned(), shape_of(&val, None));
        val
    };

    // Start live watch --json briefly to capture enveloped streaming NDJSON events (D5).
    let watch_child = Command::new(env!("CARGO_BIN_EXE_astarot-cli"))
        .arg("--config-dir")
        .arg(live_dir.path())
        .args(["--mode", "live", "--json", "live", "watch"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn live watch");
    std::thread::sleep(Duration::from_millis(150));

    record_live(
        "live_status",
        cli(live_dir.path(), &["--mode", "live", "--json", "live", "status"]),
    );
    record_live(
        "plan_save_dry_run",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "--dry-run", "plan", "save", "default", "--name", "Preview"],
        ),
    );
    let saved1 = record_live(
        "plan_save",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "save", "default", "--name", "Alpha"],
        ),
    );
    let id1 = saved1["data"]["document"]["projectId"].as_u64().unwrap();
    let saved2 = parse_json(&cli(
        live_dir.path(),
        &["--mode", "live", "--json", "plan", "save", "default", "--name", "Beta"],
    ));
    let id2 = saved2["data"]["document"]["projectId"].as_u64().unwrap();

    record_live(
        "plan_list",
        cli(live_dir.path(), &["--mode", "live", "--json", "plan", "list"]),
    );
    record_live(
        "plan_show_default",
        cli(live_dir.path(), &["--mode", "live", "--json", "plan", "show", "default"]),
    );
    record_live(
        "plan_show_saved",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "show", &format!("id:{id1}")],
        ),
    );
    let graph_plain = record_live(
        "graph_json",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "graph", "json", &format!("id:{id1}")],
        ),
    );
    record_live(
        "graph_json_with_ports",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "--with-ports", "graph", "json", &format!("id:{id1}")],
        ),
    );
    record_live(
        "plan_validate",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "validate", &format!("id:{id1}")],
        ),
    );
    record_live(
        "graph_validate_stdin",
        cli_stdin(
            live_dir.path(),
            &["--mode", "live", "--json", "graph", "validate", "-"],
            graph_plain["data"].to_string().as_bytes(),
        ),
    );

    let added = record_live(
        "graph_add",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "graph", "add", &format!("id:{id1}"), "core.glossary",
                "--xy", "500,140", "--name", "LiveGlossary",
            ],
        ),
    );
    let node_id = added["data"]["outcomes"][0]["nodeId"]
        .as_str()
        .unwrap()
        .to_owned();
    record_live(
        "graph_connect",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "graph", "connect", &format!("id:{id1}"),
                "asr.mic:text", &format!("{node_id}:text"),
            ],
        ),
    );
    let batch_ops = json!([{"op": "setPlanField", "key": "plan.name", "value": "AlphaDry"}]);
    record_live(
        "graph_batch_dry_run",
        cli_stdin(
            live_dir.path(),
            &["--mode", "live", "--json", "--dry-run", "graph", "batch", &format!("id:{id1}"), "-"],
            batch_ops.to_string().as_bytes(),
        ),
    );

    let preset_path = live_dir.path().join("live-preset.json");
    record_live(
        "plan_export_preset",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "plan", "save", &format!("id:{id1}"),
                "--preset", preset_path.to_str().unwrap(),
            ],
        ),
    );
    record_live(
        "plan_import_preset",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "plan", "apply",
                "--preset", preset_path.to_str().unwrap(), "--name", "Imported",
            ],
        ),
    );
    record_live(
        "plan_apply_workflow",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "apply", &format!("id:{id1}")],
        ),
    );
    let order_before = format!("{id1},{id2},3");
    record_live(
        "plan_reorder",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "plan", "reorder",
                &id2.to_string(), &id1.to_string(), "3",
                "--expected-order", &order_before,
            ],
        ),
    );
    record_live(
        "plan_rm_dry_run",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "--dry-run", "plan", "rm", &format!("id:{id2}"),
                "--expected-rev", "1", "--confirm-name", "Beta",
            ],
        ),
    );
    let deleted = record_live(
        "plan_rm",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "plan", "rm", &format!("id:{id2}"),
                "--expected-rev", "1", "--confirm-name", "Beta",
            ],
        ),
    );
    let undo_token = deleted["data"]["undoToken"].as_str().unwrap().to_owned();
    record_live(
        "plan_undo_delete",
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "undo-delete", "--token", &undo_token],
        ),
    );

    record_live(
        "live_start_translation",
        cli(live_dir.path(), &["--mode", "live", "--json", "live", "start", "translation"]),
    );
    record_live(
        "live_start_unchanged",
        cli(live_dir.path(), &["--mode", "live", "--json", "live", "start", "translation"]),
    );
    record_live(
        "live_start_tts",
        cli(live_dir.path(), &["--mode", "live", "--json", "live", "start", "tts"]),
    );

    let _ = wait_route_settled(live_dir.path());
    record_live(
        "live_voice_mute",
        cli(live_dir.path(), &["--mode", "live", "--json", "live", "voice", "mute"]),
    );
    let settled = wait_route_settled(live_dir.path());
    let obs = settled["data"]["voice"]["observationToken"]
        .as_str()
        .unwrap()
        .to_owned();
    record_live(
        "live_voice_unmute",
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "live", "voice", "unmute",
                "--expected-observation", &obs,
            ],
        ),
    );

    // MCP adapter structuredContent shape (external MCP 2025-11-25 contract unchanged over protocol 2)
    let mcp_input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{},\"clientInfo\":{\"name\":\"golden\",\"version\":\"1\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"astarot_pipeline_activity\",\"arguments\":{}}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"astarot_pipeline_readiness\"}}\n"
    );
    let mcp_out = cli_stdin(live_dir.path(), &["--mode", "live", "live", "mcp"], mcp_input.as_bytes());
    assert!(mcp_out.status.success());
    let mcp_lines: Vec<Value> = String::from_utf8_lossy(&mcp_out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let mcp_activity: McpPipelineFlags =
        serde_json::from_value(mcp_lines[1]["result"]["structuredContent"].clone()).unwrap();
    let mcp_readiness: McpPipelineFlags =
        serde_json::from_value(mcp_lines[2]["result"]["structuredContent"].clone()).unwrap();
    let mcp_shapes = json!({
        "activityStructuredContent": shape_of(&serde_json::to_value(mcp_activity).unwrap(), None),
        "readinessStructuredContent": shape_of(&serde_json::to_value(mcp_readiness).unwrap(), None),
    });

    // Error envelopes covering all error.details shapes (always null or object in cli-2)
    let mut error_envelopes = BTreeMap::<String, Value>::new();
    let mut record_err = |name: &str, expected_exit: i32, out: Output| {
        assert_eq!(out.status.code(), Some(expected_exit), "{name} exit mismatch");
        let val = parse_json(&out);
        let typed: CliErrorEnvelope = serde_json::from_value(val.clone())
            .unwrap_or_else(|e| panic!("typed CliErrorEnvelope failed for {name}: {e}\n{val}"));
        assert!(!typed.ok);
        assert_eq!(typed.schema, "astarot-cli-2");
        error_envelopes.insert(name.to_owned(), shape_of(&val, None));
    };

    record_err(
        "usage",
        2,
        cli(live_dir.path(), &["--json", "--unknown-flag"]),
    );
    record_err(
        "not_found",
        3,
        cli(live_dir.path(), &["--mode", "live", "--json", "plan", "show", "id:999"]),
    );
    record_err(
        "validation_failed",
        3,
        cli_stdin(live_dir.path(), &["--mode", "live", "--json", "graph", "validate", "-"], b"{}"),
    );
    record_err(
        "graph_edit_error",
        3,
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "graph", "rm", &format!("id:{id1}"), "missing.node"],
        ),
    );
    record_err(
        "consent_required",
        3,
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "graph", "node", "enable", &format!("id:{id1}"), "out.chatbox"],
        ),
    );
    record_err(
        "policy_denied",
        3,
        cli(
            live_dir.path(),
            &[
                "--mode", "live", "--json", "plan", "rm", "default",
                "--expected-rev", "0", "--confirm-name", "default",
            ],
        ),
    );
    record_err(
        "revision_conflict",
        4,
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "live", "voice", "unmute", "--expected-observation", "0:stale:0"],
        ),
    );
    record_err(
        "workflow_busy",
        5,
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "apply", &format!("id:{id2}")],
        ),
    );
    core.config().write(keys::ENABLE_TRANSLATION, false).unwrap();
    core.live().update_editor_state(Some(id2), true);
    record_err(
        "editor_dirty",
        4,
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "apply", &format!("id:{id2}")],
        ),
    );
    core.live().update_editor_state(None, false);
    core.config()
        .write(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH, false)
        .unwrap();
    record_err(
        "capability_denied",
        5,
        cli(
            live_dir.path(),
            &["--mode", "live", "--json", "plan", "apply", &format!("id:{id2}")],
        ),
    );

    // Stop server and verify `live watch --json` emits CliSuccessEnvelope<LiveEvent> lines (D5).
    host.stop();
    let watch_out = watch_child.wait_with_output().unwrap();
    assert_eq!(watch_out.status.code(), Some(0));
    let watch_events: Vec<Value> = String::from_utf8_lossy(&watch_out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let val: Value = serde_json::from_str(line).unwrap();
            let typed: CliSuccessEnvelope<LiveEvent> = serde_json::from_value(val.clone())
                .unwrap_or_else(|e| {
                    panic!("live watch --json line failed CliSuccessEnvelope<LiveEvent> decode: {e}\n{val}")
                });
            assert!(typed.ok);
            assert_eq!(typed.schema, "astarot-cli-2");
            assert!(typed.warnings.is_empty());
            val
        })
        .collect();
    let sample_watch_event = watch_events
        .iter()
        .find(|env| env["data"]["kind"] == "voice_muted")
        .expect("voice_muted watch event");
    let watch_shape = shape_of(sample_watch_event, None);

    record_err(
        "live_unavailable",
        5,
        cli(live_dir.path(), &["--mode", "live", "--json", "live", "status"]),
    );
    backend.kill_and_wait(Duration::from_secs(3));

    // Offline file-mode envelopes
    let file_dir = tempfile::tempdir().unwrap();
    let mut file_envelopes = BTreeMap::<String, Value>::new();
    let mut record_file = |name: &str, out: Output| -> Value {
        assert_eq!(out.status.code(), Some(0), "{name} failed");
        let val = parse_json(&out);
        let typed: CliSuccessEnvelope<FileResponse> = serde_json::from_value(val.clone())
            .unwrap_or_else(|e| {
                panic!("typed CliSuccessEnvelope<FileResponse> failed for {name}: {e}\n{val}")
            });
        assert!(typed.ok);
        assert_eq!(typed.schema, "astarot-cli-2");
        assert!(val.get("warnings").is_some_and(Value::is_array));
        file_envelopes.insert(name.to_owned(), shape_of(&val, None));
        val
    };
    record_file("plan_list", cli(file_dir.path(), &["--json", "plan", "list"]));
    record_file(
        "plan_show_default",
        cli(file_dir.path(), &["--json", "plan", "show", "default"]),
    );
    record_file(
        "plan_save",
        cli(file_dir.path(), &["--json", "plan", "save", "default", "--name", "OfflinePlan"]),
    );
    let file_preset = file_dir.path().join("offline-preset.json");
    record_file(
        "plan_export_preset",
        cli(
            file_dir.path(),
            &["--json", "plan", "save", "1", "--preset", file_preset.to_str().unwrap()],
        ),
    );
    record_err(
        "output_exists",
        4,
        cli(
            file_dir.path(),
            &["--json", "plan", "save", "1", "--preset", file_preset.to_str().unwrap()],
        ),
    );

    // Offline plugin validate & plugin pack envelopes
    let plugin_dir = tempfile::tempdir().unwrap();
    let plugin_out_dir = tempfile::tempdir().unwrap();
    let prog = if cfg!(windows) { "tool.exe" } else { "tool" };
    fs::create_dir_all(plugin_dir.path().join("data")).unwrap();
    let dict = b"vrchat\tVRChat\n";
    let dict_hash = "57099702c35dd85cd1039eaf42fac7a0227a27052fcece97606a19766cbaefda";
    fs::write(plugin_dir.path().join("data/dict.tsv"), dict).unwrap();
    fs::write(plugin_dir.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
    let manifest = json!({
        "id": "org.example.golden_plugin",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": prog,
        "protocol": 2,
        "kind": "text.final",
        "nodes": [{
            "id": "n1",
            "name": "Golden",
            "kind": "text.final",
            "params": [{"key": "prefix", "label": "Prefix", "type": "string", "default": ""}]
        }],
        "files": [{"path": "data/dict.tsv", "sha256": dict_hash}]
    });
    fs::write(plugin_dir.path().join("plugin.json"), manifest.to_string()).unwrap();

    let pv_out = cli_no_dir(&["--json", "plugin", "validate", plugin_dir.path().to_str().unwrap()]);
    assert_eq!(pv_out.status.code(), Some(0));
    let pv_val = parse_json(&pv_out);
    let pv_typed: CliSuccessEnvelope<PluginValidateResponse> =
        serde_json::from_value(pv_val.clone()).unwrap();
    assert_eq!(pv_typed.schema, "astarot-cli-2");
    assert!(pv_val.get("warnings").is_some_and(Value::is_array));

    let archive_path = plugin_out_dir.path().join("golden.astarot-plugin");
    let pp_out = cli_no_dir(&[
        "--json",
        "plugin",
        "pack",
        plugin_dir.path().to_str().unwrap(),
        archive_path.to_str().unwrap(),
    ]);
    assert_eq!(pp_out.status.code(), Some(0));
    let pp_val = parse_json(&pp_out);
    let pp_typed: CliSuccessEnvelope<PluginPackResponse> =
        serde_json::from_value(pp_val.clone()).unwrap();
    assert_eq!(pp_typed.schema, "astarot-cli-2");
    assert!(pp_val.get("warnings").is_some_and(Value::is_array));

    let plugin_envelopes = json!({
        "plugin_validate": shape_of(&pv_val, None),
        "plugin_pack": shape_of(&pp_val, None),
    });

    let snapshot = json!({
        "live": live_envelopes,
        "watchEvent": watch_shape,
        "mcp": mcp_shapes,
        "file": file_envelopes,
        "plugin": plugin_envelopes,
        "errors": error_envelopes,
    });
    assert_matches_golden(&snapshot);
}

#[test]
fn envelope_golden_comparator_rejects_shape_changes() {
    let base = json!({
        "ok": true,
        "schema": "astarot-cli-2",
        "data": {"feature": "translation", "active": true, "changed": false},
        "warnings": []
    });
    let base_shape = shape_of(&base, None);

    let mut with_extra = base.clone();
    with_extra["data"]["result"] = json!(true);
    assert_ne!(shape_of(&with_extra, None), base_shape);

    let mut without_warnings = base.clone();
    without_warnings.as_object_mut().unwrap().remove("warnings");
    assert_ne!(shape_of(&without_warnings, None), base_shape);

    let mut wrong_schema = base.clone();
    wrong_schema["schema"] = json!("astarot-cli-1");
    assert_ne!(shape_of(&wrong_schema, None), base_shape);
}
