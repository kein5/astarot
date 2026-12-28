//! Golden contract tests locking down all `astarot-cli-1` wire IPC frames, responses, and events
//! (Issue #3001 B-3, ADR-029).
//!
//! Every `LiveRequest` response, `LiveEvent`, `ServerFrame`, `ClientFrame`, `Handshake*`,
//! `EndpointRecord`, and `PlanError` wire encoding is serialized from the typed DTOs, validated
//! through round-trip deserialization, and compared structurally against
//! `native/core/tests/data/cli_v1_wire_golden.json`.

mod common;

use astarot_core::config::{Platform, keys};
use astarot_core::controller::Core;
use astarot_core::controller::live::{
    LIVE_PROTOCOL_VERSION, LiveAuditRecord, LiveAuditSink, LiveCapabilities, LiveEvent,
    LiveEventBody, LiveFeature, LiveFeatureStarter, LiveRequest, LiveResponse, LiveService,
    LiveUiEvent, LiveUiSink, MuteOrigin, StartFeatureResult, WatchAckResponse,
    transport::{ClientFrame, EndpointRecord, HandshakeReply, HandshakeRequest, ServerFrame},
};
use astarot_core::controller::messages::plan::graph::{GraphOp, PlanError};
use common::fake_audio::FakeAudio;
use common::fake_voice::FakeVoice;
use common::{Setup, Ui};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const GOLDEN_PATH: &str = "tests/data/cli_v1_wire_golden.json";

/// Discriminator keys whose exact literal values are preserved in the structural golden snapshot.
const LITERAL_KEYS: &[&str] = &[
    "ok",
    "schema",
    "kind",
    "op",
    "format",
    "code",
    "protocol",
    "transport",
    "valid",
    "watching",
    "unresolved",
    "applied",
    "deleted",
    "dryRun",
    "restored",
    "muted",
    "unmuted",
    "committed",
    "started",
    "unchanged",
    "feature",
    "muteOrigin",
    "previousMuteOrigin",
    "connectOutcome",
    "phase",
    "ready",
    "reason",
    "action",
];

/// Converts a JSON value into a deterministic structural shape snapshot.
///
/// Object keys are sorted and preserved verbatim (so adding, removing, or renaming any key fails).
/// Literal discriminator fields keep their exact values; all other primitives become type tags
/// (`"null"`, `"bool"`, `"number"`, `"string"`). Arrays deduplicate element shapes in order.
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
            // `nodes[i].settings` holds node-kind-specific arbitrary values; keep it as a map shape
            // while still enforcing every top-level and nested protocol object's exact keys.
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
    if std::env::var_os("ASTAROT_UPDATE_CLI_V1_GOLDEN").is_some() {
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
        "astarot-cli-1 wire golden mismatch against {}",
        path.display()
    );
}

fn start_live(saved: Option<Value>) -> (Ui, LiveService) {
    let voice = FakeVoice::new();
    let audio = FakeAudio::new();
    let mut setup = Setup {
        saved,
        platform: Platform::Linux,
        ..Setup::default()
    };
    setup.services.voice = voice.platform();
    setup.services.audio = audio.platform();
    setup.services.translation.weight_available = Arc::new(|_| true);
    let ui = Ui::with(setup);
    ui.ready();
    let svc = LiveService::new(Arc::clone(ui.backend.core()));
    (ui, svc)
}

#[derive(Default)]
struct GoldenAuditSink {
    fail_on_call: Mutex<Option<usize>>,
    calls: AtomicUsize,
}

impl LiveAuditSink for GoldenAuditSink {
    fn write(&self, _record: &LiveAuditRecord) -> Result<(), String> {
        let n = self.calls.fetch_add(1, Ordering::AcqRel) + 1;
        if *self.fail_on_call.lock().unwrap() == Some(n) {
            return Err("simulated_audit_failure".into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct GoldenUiSink {
    fail_commit: AtomicBool,
}

impl LiveUiSink for GoldenUiSink {
    fn notify(&self, _event: LiveUiEvent) {}
    fn register_unmute_notice(&self, _request_id: u64, _previous_origin: MuteOrigin) -> Result<(), String> {
        Ok(())
    }
    fn commit_unmute_notice(&self, _request_id: u64, _previous_origin: MuteOrigin) -> Result<(), String> {
        if self.fail_commit.load(Ordering::Acquire) {
            return Err("simulated_notice_failure".into());
        }
        Ok(())
    }
    fn cancel_unmute_notice(&self, _request_id: u64, _reason: &str) {}
}

struct GoldenFeatureStarter;
impl LiveFeatureStarter for GoldenFeatureStarter {
    fn start(&self, core: &Core, feature: LiveFeature) -> Result<StartFeatureResult, PlanError> {
        match feature {
            LiveFeature::Translation => {
                let _ = core.config().write(keys::ENABLE_TRANSLATION, true);
                Ok(StartFeatureResult::Flag(true))
            }
            LiveFeature::Tts => {
                let mut map = Map::new();
                map.insert("muted".into(), json!(false));
                map.insert("tts_server_starting".into(), json!(false));
                map.insert("tts_server_stage".into(), Value::Null);
                Ok(StartFeatureResult::Object(map))
            }
            _ => Ok(StartFeatureResult::Flag(true)),
        }
    }
}

fn round_trip_response(req: &LiveRequest, resp: &LiveResponse) -> Value {
    assert!(
        resp.matches_request(req),
        "LiveResponse did not match request {req:?}: {resp:?}"
    );
    let val = serde_json::to_value(resp).expect("serialize LiveResponse");
    let decoded: LiveResponse = serde_json::from_value(val.clone())
        .unwrap_or_else(|e| panic!("deserialize LiveResponse failed for {req:?}: {e}\n{val}"));
    assert_eq!(
        &decoded, resp,
        "LiveResponse round-trip mismatch for {req:?}"
    );
    val
}

fn wait_route_settled(svc: &LiveService) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let LiveResponse::Status(s) = svc.handle(LiveRequest::Status).unwrap() else {
            panic!("expected Status");
        };
        let route = s.voice.route.as_ref().expect("voice route");
        if !route.closed && !route.preparing && !route.pending && route.error.is_none() {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "voice route stayed transitioning: {route:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn cli_v1_wire_protocol_matches_golden_shapes() {
    let (_ui, svc) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_WORKFLOW_WRITE": true,
        "LIVE_CLI_ALLOW_WORKFLOW_SWITCH": true,
        "LIVE_CLI_ALLOW_START_PASSIVE": true,
        "LIVE_CLI_ALLOW_START_MIC": true,
        "LIVE_CLI_ALLOW_START_VOICE_OUT": true,
        "LIVE_CLI_ALLOW_VOICE_MUTE": true,
        "LIVE_CLI_ALLOW_VOICE_UNMUTE": true,
    })));
    let core = svc.core();
    let audit = Arc::new(GoldenAuditSink::default());
    let ui_sink = Arc::new(GoldenUiSink::default());
    core.live().set_audit_sink(audit.clone());
    core.live().set_ui_sink(ui_sink.clone());
    core.live().set_feature_starter(Arc::new(GoldenFeatureStarter));
    wait_route_settled(&svc);

    let mut responses = BTreeMap::<String, Value>::new();
    let mut record = |name: &str, req: LiveRequest| -> LiveResponse {
        let resp = svc.handle(req.clone()).unwrap_or_else(|e| {
            panic!("LiveService::handle failed for {name}: {e:?}");
        });
        let val = round_trip_response(&req, &resp);
        responses.insert(name.to_owned(), shape_of(&val, None));
        resp
    };

    // 1. Save workflows + dry-run
    record(
        "save_plan_dry_run",
        LiveRequest::SavePlan {
            id: 0,
            name: "Preview".into(),
            expected_rev: None,
            dry_run: true,
        },
    );
    let LiveResponse::WorkflowSaved(saved1) = record(
        "save_plan",
        LiveRequest::SavePlan {
            id: 0,
            name: "Alpha".into(),
            expected_rev: None,
            dry_run: false,
        },
    ) else {
        panic!("expected WorkflowSaved");
    };
    let id1 = saved1.project_id;
    let LiveResponse::WorkflowSaved(saved2) = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "Beta".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
    else {
        panic!("expected WorkflowSaved");
    };
    let id2 = saved2.project_id;

    // Create an unresolved workflow file on disk to lock down the 5-key unresolved stub shape.
    let unresolved_id = id2 + 1;
    let unresolved_path = core
        .config()
        .environment()
        .state_dir
        .join(format!("{unresolved_id}.astarot-graph.json"));
    let mut unresolved_json = serde_json::to_value(&saved2).unwrap();
    unresolved_json["projectId"] = json!(unresolved_id);
    unresolved_json["name"] = json!("UnresolvedPlan");
    unresolved_json["nodes"] = json!([
        {"id": "ext1", "kind": "external.future_node", "version": 1, "xy": [0, 0], "settings": {}}
    ]);
    unresolved_json["edges"] = json!([]);
    fs::write(&unresolved_path, unresolved_json.to_string()).unwrap();

    // 2. Stage 1 reads
    record("list_plans", LiveRequest::ListPlans);
    record("get_plan_default", LiveRequest::GetPlan { id: 0 });
    record("get_plan_saved", LiveRequest::GetPlan { id: id1 });
    record("get_plan_unresolved", LiveRequest::GetPlan { id: unresolved_id });
    record(
        "get_graph_plain",
        LiveRequest::GetGraph {
            id: id1,
            with_ports: false,
        },
    );
    let LiveResponse::Graph(graph_with_ports) = record(
        "get_graph_with_ports",
        LiveRequest::GetGraph {
            id: id1,
            with_ports: true,
        },
    ) else {
        panic!("expected Graph");
    };
    record("validate_plan", LiveRequest::ValidatePlan { id: id1 });
    record(
        "validate_document",
        LiveRequest::ValidateDocument {
            bytes: serde_json::to_vec(&graph_with_ports).unwrap(),
            graph: true,
        },
    );

    // 3. Stage 2 graph edits + dry-run
    record(
        "mutate_graph_dry_run",
        LiveRequest::MutateGraph {
            id: id1,
            ops: vec![GraphOp::AddNode {
                kind: "core.glossary".into(),
                xy: Some([480, 120]),
                name: Some("Dry Glossary".into()),
                alias: None,
            }],
            expected_rev: Some(1),
            dry_run: true,
        },
    );
    let LiveResponse::WorkflowMutated(added) = record(
        "mutate_graph_add",
        LiveRequest::MutateGraph {
            id: id1,
            ops: vec![GraphOp::AddNode {
                kind: "core.glossary".into(),
                xy: Some([480, 120]),
                name: Some("Glossary".into()),
                alias: None,
            }],
            expected_rev: Some(1),
            dry_run: false,
        },
    ) else {
        panic!("expected WorkflowMutated");
    };
    let added_id = added.node_id.clone().expect("nodeId");
    record(
        "mutate_graph_connect",
        LiveRequest::MutateGraph {
            id: id1,
            ops: vec![GraphOp::Connect {
                from: "asr.mic:text".into(),
                to: format!("{added_id}:text"),
            }],
            expected_rev: Some(2),
            dry_run: false,
        },
    );
    record(
        "mutate_graph_batch",
        LiveRequest::MutateGraph {
            id: id1,
            ops: vec![
                GraphOp::RenameNode {
                    id: added_id.clone(),
                    name: "Renamed Glossary".into(),
                },
                GraphOp::MoveNode {
                    id: added_id,
                    xy: [520, 160],
                },
            ],
            expected_rev: Some(3),
            dry_run: false,
        },
    );

    // 4. Presets
    let LiveResponse::Preset(preset) = record(
        "export_preset",
        LiveRequest::ExportPreset {
            id: id1,
            expected_rev: None,
        },
    ) else {
        panic!("expected Preset");
    };
    let preset_bytes = serde_json::to_vec(&preset).unwrap();
    record(
        "import_preset_dry_run",
        LiveRequest::ImportPreset {
            bytes: preset_bytes.clone(),
            name: "ImportedDry".into(),
            dry_run: true,
        },
    );
    record(
        "import_preset",
        LiveRequest::ImportPreset {
            bytes: preset_bytes,
            name: "Imported".into(),
            dry_run: false,
        },
    );

    // 5. Apply, reorder, delete dry-run & committed, undo-delete
    record(
        "apply_workflow",
        LiveRequest::ApplyWorkflow {
            id: id1,
            expected_rev: Some(4),
        },
    );
    let current_order: Vec<u64> = core.saved_projects().iter().map(|p| p.id).collect();
    let mut reversed = current_order.clone();
    reversed.reverse();
    record(
        "reorder_workflows",
        LiveRequest::ReorderWorkflows {
            ids: reversed,
            expected_order: current_order,
        },
    );
    record(
        "delete_workflow_dry_run",
        LiveRequest::DeleteWorkflow {
            id: id2,
            expected_rev: 1,
            confirm_name: "Beta".into(),
            dry_run: true,
        },
    );
    let LiveResponse::DeleteWorkflow(
        astarot_core::controller::live::DeleteWorkflowResponse::Deleted(deleted),
    ) = record(
        "delete_workflow_committed",
        LiveRequest::DeleteWorkflow {
            id: id2,
            expected_rev: 1,
            confirm_name: "Beta".into(),
            dry_run: false,
        },
    )
    else {
        panic!("expected DeleteWorkflow::Deleted");
    };
    // Record status while activeWorkflow, runningWorkflow, and cliUndo are all populated!
    record("status", LiveRequest::Status);
    record(
        "undo_delete_workflow",
        LiveRequest::UndoDeleteWorkflow {
            token: deleted.undo_token,
        },
    );

    // 6. Stage 3 start (bool, object, unchanged)
    record(
        "start_feature_started_bool",
        LiveRequest::StartFeature {
            feature: LiveFeature::Translation,
        },
    );
    record(
        "start_feature_unchanged",
        LiveRequest::StartFeature {
            feature: LiveFeature::Translation,
        },
    );
    record(
        "start_feature_started_object",
        LiveRequest::StartFeature {
            feature: LiveFeature::Tts,
        },
    );

    // 7. Voice mute / unmute (unchanged, committed, committed with recordingError)
    let LiveResponse::Status(before_mute) = svc.handle(LiveRequest::Status).unwrap() else {
        panic!("expected Status");
    };
    record(
        "unmute_voice_unchanged",
        LiveRequest::UnmuteVoice {
            expected_observation: before_mute.voice.observation_token,
        },
    );
    record("mute_voice", LiveRequest::MuteVoice);
    wait_route_settled(&svc);
    let LiveResponse::Status(muted_status) = svc.handle(LiveRequest::Status).unwrap() else {
        panic!("expected Status");
    };
    record(
        "unmute_voice_committed",
        LiveRequest::UnmuteVoice {
            expected_observation: muted_status.voice.observation_token,
        },
    );
    wait_route_settled(&svc);

    // Trigger post-commit recording error to lock down the optional `recordingError` shape.
    let _ = svc.handle(LiveRequest::MuteVoice).unwrap();
    wait_route_settled(&svc);
    let LiveResponse::Status(muted_again) = svc.handle(LiveRequest::Status).unwrap() else {
        panic!("expected Status");
    };
    *audit.fail_on_call.lock().unwrap() = Some(audit.calls.load(Ordering::Acquire) + 2);
    ui_sink.fail_commit.store(true, Ordering::Release);
    record(
        "unmute_voice_committed_with_recording_error",
        LiveRequest::UnmuteVoice {
            expected_observation: muted_again.voice.observation_token,
        },
    );

    // Watch acknowledgment response
    let watch_ack = LiveResponse::WatchAck(WatchAckResponse { watching: true });
    let watch_ack_val = serde_json::to_value(&watch_ack).unwrap();
    assert_eq!(
        serde_json::from_value::<LiveResponse>(watch_ack_val.clone()).unwrap(),
        watch_ack
    );
    responses.insert("watch_ack".into(), shape_of(&watch_ack_val, None));

    // All 11 LiveEvent shapes
    let events_list = vec![
        LiveEventBody::LiveDisabled {},
        LiveEventBody::WorkflowSaved { id: 1, revision: 2 },
        LiveEventBody::WorkflowCreated { id: 1, revision: 1 },
        LiveEventBody::WorkflowImported { id: 2, revision: 1 },
        LiveEventBody::WorkflowRestored { id: 2, revision: 1 },
        LiveEventBody::WorkflowDeleted { id: 2 },
        LiveEventBody::WorkflowsReordered { order: vec![2, 1] },
        LiveEventBody::WorkflowApplied {
            id: 1,
            revision: 2,
            name: "Alpha".into(),
        },
        LiveEventBody::FeatureStarted {
            feature: LiveFeature::Translation,
        },
        LiveEventBody::VoiceMuted {
            origin: MuteOrigin::Cli,
            observation_token: "1:linux:direct:2".into(),
        },
        LiveEventBody::VoiceUnmuted {
            request_id: 1,
            previous_mute_origin: MuteOrigin::User,
            observation_token: "1:linux:direct:3".into(),
        },
    ];
    let mut events = BTreeMap::<String, Value>::new();
    for (idx, body) in events_list.into_iter().enumerate() {
        let ev = LiveEvent {
            seq: (idx + 1) as u64,
            boot_generation: 100,
            body,
        };
        let val = serde_json::to_value(&ev).unwrap();
        let decoded: LiveEvent = serde_json::from_value(val.clone()).unwrap();
        assert_eq!(decoded, ev);
        events.insert(ev.kind().to_owned(), shape_of(&val, None));
    }

    // Wire frames, discovery, handshake, and all 18 PlanError encodings
    let endpoint = EndpointRecord {
        protocol: LIVE_PROTOCOL_VERSION,
        transport: "unix".into(),
        endpoint: "/run/user/1000/astarot/live-0000000000000000-1.sock".into(),
        pid: 1,
        instance: "0123456789abcdef0123456789abcdef".into(),
        app_version: "0.11.0".into(),
    };
    let hs_req = HandshakeRequest {
        protocol: LIVE_PROTOCOL_VERSION,
        instance: endpoint.instance.clone(),
    };
    let hs_ok = HandshakeReply {
        ok: true,
        protocol: LIVE_PROTOCOL_VERSION,
        app_version: Some("0.11.0".into()),
        boot_generation: Some(100),
        ui_language: Some("en".into()),
        capabilities: Some(LiveCapabilities::default()),
        error: None,
    };
    let hs_err = HandshakeReply {
        ok: false,
        protocol: LIVE_PROTOCOL_VERSION,
        app_version: None,
        boot_generation: None,
        ui_language: None,
        capabilities: None,
        error: Some(PlanError::ProtocolMismatch),
    };
    let client_req = ClientFrame::Request {
        id: 1,
        request: LiveRequest::Status,
    };
    let client_watch = ClientFrame::Watch;
    let server_ok = ServerFrame::Response {
        id: 1,
        ok: true,
        data: Some(LiveResponse::WatchAck(WatchAckResponse { watching: true })),
        error: None,
    };
    let server_err = ServerFrame::Response {
        id: 1,
        ok: false,
        data: None,
        error: Some(PlanError::CapabilityDenied("workflowWrite".into())),
    };
    let server_ev = ServerFrame::Event {
        event: LiveEvent {
            seq: 1,
            boot_generation: 100,
            body: LiveEventBody::LiveDisabled {},
        },
    };
    let frames = json!({
        "endpointRecord": shape_of(&serde_json::to_value(&endpoint).unwrap(), None),
        "handshakeRequest": shape_of(&serde_json::to_value(&hs_req).unwrap(), None),
        "handshakeReplyOk": shape_of(&serde_json::to_value(&hs_ok).unwrap(), None),
        "handshakeReplyError": shape_of(&serde_json::to_value(&hs_err).unwrap(), None),
        "clientFrameRequest": shape_of(&serde_json::to_value(&client_req).unwrap(), None),
        "clientFrameWatch": shape_of(&serde_json::to_value(&client_watch).unwrap(), None),
        "serverFrameResponseOk": shape_of(&serde_json::to_value(&server_ok).unwrap(), None),
        "serverFrameResponseError": shape_of(&serde_json::to_value(&server_err).unwrap(), None),
        "serverFrameEvent": shape_of(&serde_json::to_value(&server_ev).unwrap(), None),
    });

    let all_errors = [
        ("NotFound", PlanError::NotFound),
        ("RevisionConflict", PlanError::RevisionConflict),
        ("EditorDirty", PlanError::EditorDirty),
        ("LockTimeout", PlanError::LockTimeout),
        ("Timeout", PlanError::Timeout),
        ("OutputExists", PlanError::OutputExists),
        ("UnresolvedNodes", PlanError::UnresolvedNodes),
        ("ValidationFailed", PlanError::ValidationFailed(vec!["issue".into()])),
        ("GraphEditError", PlanError::GraphEditError("reason".into())),
        ("ConsentRequired", PlanError::ConsentRequired("consent".into())),
        ("SizeLimitExceeded", PlanError::SizeLimitExceeded),
        ("PolicyDenied", PlanError::PolicyDenied),
        ("LiveUnavailable", PlanError::LiveUnavailable),
        ("LiveDisabled", PlanError::LiveDisabled),
        ("CapabilityDenied", PlanError::CapabilityDenied("workflowWrite".into())),
        ("ProtocolMismatch", PlanError::ProtocolMismatch),
        ("WorkflowBusy", PlanError::WorkflowBusy(vec!["translation".into()])),
        ("Io", PlanError::Io),
    ];
    let mut plan_errors = BTreeMap::<String, Value>::new();
    for (name, err) in all_errors {
        let val = serde_json::to_value(&err).unwrap();
        let decoded: PlanError = serde_json::from_value(val.clone()).unwrap();
        assert_eq!(decoded, err);
        plan_errors.insert(name.to_owned(), val);
    }

    let snapshot = json!({
        "frames": frames,
        "planErrors": plan_errors,
        "responses": responses,
        "events": events,
    });
    assert_matches_golden(&snapshot);
}

#[test]
fn golden_shape_comparator_detects_added_removed_renamed_and_retyped_fields() {
    let baseline = json!({
        "ok": true,
        "schema": "astarot-cli-1",
        "data": {
            "id": 1,
            "applied": true,
            "name": "Alpha",
            "optional": null
        }
    });
    let base_shape = shape_of(&baseline, None);

    // Added field -> must differ
    let mut added = baseline.clone();
    added["data"]["extra"] = json!(true);
    assert_ne!(shape_of(&added, None), base_shape);

    // Removed field -> must differ
    let mut removed = baseline.clone();
    removed["data"].as_object_mut().unwrap().remove("optional");
    assert_ne!(shape_of(&removed, None), base_shape);

    // Renamed field -> must differ
    let mut renamed = baseline.clone();
    let val = renamed["data"].as_object_mut().unwrap().remove("name").unwrap();
    renamed["data"]["title"] = val;
    assert_ne!(shape_of(&renamed, None), base_shape);

    // Retyped field -> must differ
    let mut retyped = baseline.clone();
    retyped["data"]["id"] = json!("1");
    assert_ne!(shape_of(&retyped, None), base_shape);

    // Discriminator value change -> must differ
    let mut schema_changed = baseline.clone();
    schema_changed["schema"] = json!("astarot-cli-2");
    assert_ne!(shape_of(&schema_changed, None), base_shape);
}
