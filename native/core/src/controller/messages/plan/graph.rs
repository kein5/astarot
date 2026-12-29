//! Schema 3 free-graph editing engine shared by offline file mode and live RPC mode.
use super::{
    Project, RouteSwitches, SettingValue, TABS, TabEngines, files,
    free_graph::{
        ConnectOutcome, FREE_GRAPH_SCHEMA, FreeGraph, GraphEdge, GraphEditError, GraphNode,
        GraphRequires, GraphValidationError, PortSpec, is_known_kind, is_public_sink_kind,
        ports_for_kind, requires_consent_kind,
    },
    node_values::{NodeValue, Saved, SpeakerApp},
    share,
};
use crate::config::project_file;
use crate::controller::live::protocol::{
    NodePortsDto, PlanDocumentResponse, PortSpecDto, PresetDocument, ProjectDocument,
    Schema3GraphDocument, Schema3GraphNode, StoredWorkflowDocument, ValidResponse,
    WorkflowWriteAction, WorkflowWriteResponse,
};
use PlanError::*;
use astarot_tts::settings::EngineVoice;
pub use files::PresetLocation;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io,
    path::{Path, PathBuf},
};

/// Forbidden node setting keys that CLI callers can never mutate directly.
const FORBIDDEN_NODE_SETTING_KEYS: &[&str] = &[
    "consentConfirmed",
    "consentVersion",
    "guard",
    "bypassGuard",
    "requiredGuard",
    "enabled",
    "programs",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanError {
    NotFound,
    RevisionConflict,
    EditorDirty,
    LockTimeout,
    Timeout,
    OutputExists,
    UnresolvedNodes,
    ValidationFailed(Vec<String>),
    GraphEditError(String),
    ConsentRequired(String),
    SizeLimitExceeded,
    PolicyDenied,
    LiveUnavailable,
    LiveDisabled,
    CapabilityDenied(String),
    ProtocolMismatch,
    WorkflowBusy(Vec<String>),
    Io,
}
pub type Result<T> = std::result::Result<T, PlanError>;

impl From<io::Error> for PlanError {
    fn from(err: io::Error) -> Self {
        match err.kind() {
            io::ErrorKind::InvalidData => invalid("invalid document or non-regular file"),
            io::ErrorKind::AlreadyExists => RevisionConflict,
            io::ErrorKind::WouldBlock => LockTimeout,
            io::ErrorKind::TimedOut => Timeout,
            // Document limits are checked before writing. OS file limits are I/O failures.
            _ => Io,
        }
    }
}

fn invalid(reason: impl Into<String>) -> PlanError {
    ValidationFailed(vec![reason.into()])
}

fn map_graph_edit_error(err: GraphEditError) -> PlanError {
    match err {
        GraphEditError::SafetyGuardBypass(ref reason) if reason.ends_with("consent_required") => {
            ConsentRequired(reason.clone())
        }
        GraphEditError::UnknownNodeKind(kind) => GraphEditError(format!("unknown node kind: {kind}")),
        GraphEditError::MissingNode(id) => GraphEditError(format!("missing node: {id}")),
        GraphEditError::UnknownPort { node, port } => {
            GraphEditError(format!("unknown port {port} on node {node}"))
        }
        GraphEditError::SelfConnection => GraphEditError("cannot connect a node to itself".into()),
        GraphEditError::IncompatiblePortTypes { from, to } => {
            GraphEditError(format!("incompatible port types: {from:?} -> {to:?}"))
        }
        GraphEditError::CycleDetected => GraphEditError("connection would create a cycle".into()),
        GraphEditError::PrivateSourceToPublicSink { source_kind, sink_kind } => {
            GraphEditError(format!("private source {source_kind} cannot reach public sink {sink_kind}"))
        }
        GraphEditError::SafetyGuardBypass(reason) => {
            GraphEditError(format!("safety guard bypass refused: {reason}"))
        }
        GraphEditError::CanonicalFileSourceMismatch { expected_source } => {
            GraphEditError(format!("canonical file output requires source {expected_source}"))
        }
        GraphEditError::SharedFileOutput => {
            GraphEditError("cannot modify shared file output directly".into())
        }
        GraphEditError::UpstreamUnavailable => {
            GraphEditError("required upstream node is unavailable".into())
        }
        GraphEditError::SpliceAmbiguousInputs => {
            GraphEditError("splice refused: ambiguous multiple inputs into single-input port".into())
        }
        GraphEditError::AutoFallbackForbidden => {
            GraphEditError("automatic fallback is forbidden".into())
        }
    }
}

fn annotate_step(step: usize, err: PlanError) -> PlanError {
    let prefix = |msg: String| format!("step {step}: {msg}");
    match err {
        GraphEditError(msg) => GraphEditError(prefix(msg)),
        ConsentRequired(msg) => ConsentRequired(prefix(msg)),
        ValidationFailed(issues) => {
            ValidationFailed(issues.into_iter().map(prefix).collect())
        }
        other => other,
    }
}

/// Atomic Schema 3 graph and workflow editing operation, shared between file and live modes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum GraphOp {
    AddNode {
        kind: String,
        #[serde(default)]
        xy: Option<[i32; 2]>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        alias: Option<String>,
    },
    DuplicateNode {
        id: String,
        #[serde(default)]
        offset: Option<[i32; 2]>,
        #[serde(default)]
        alias: Option<String>,
    },
    RemoveNode {
        id: String,
        #[serde(default)]
        splice: bool,
    },
    Connect {
        from: String,
        to: String,
    },
    Disconnect {
        from: String,
        to: String,
    },
    SetNodeEnabled {
        id: String,
        enabled: bool,
    },
    SetNodeSetting {
        id: String,
        key: String,
        value: String,
    },
    ClearNodeSettings {
        id: String,
    },
    RenameNode {
        id: String,
        name: String,
    },
    MoveNode {
        id: String,
        xy: [i32; 2],
    },
    SetPlanField {
        key: String,
        value: String,
    },
}

/// Structured per-operation outcome returned after applying a batch of [`GraphOp`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum OpOutcome {
    AddNode {
        #[serde(rename = "nodeId")]
        node_id: String,
    },
    DuplicateNode {
        #[serde(rename = "nodeId")]
        node_id: String,
    },
    RemoveNode {
        #[serde(rename = "nodeId")]
        node_id: String,
        splice: bool,
    },
    Connect {
        outcome: String,
    },
    Disconnect {
        from: String,
        to: String,
    },
    SetNodeEnabled {
        #[serde(rename = "nodeId")]
        node_id: String,
        enabled: bool,
    },
    SetNodeSetting {
        #[serde(rename = "nodeId")]
        node_id: String,
        key: String,
    },
    ClearNodeSettings {
        #[serde(rename = "nodeId")]
        node_id: String,
    },
    RenameNode {
        #[serde(rename = "nodeId")]
        node_id: String,
    },
    MoveNode {
        #[serde(rename = "nodeId")]
        node_id: String,
    },
    SetPlanField {
        key: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Request {
    ListPlans,
    GetPlan(u64),
    GetGraph { id: u64, with_ports: bool },
    ValidatePlan(u64),
    ValidateDocument { bytes: Vec<u8>, graph: bool },
    MutateGraph { id: u64, ops: Vec<GraphOp> },
    SavePlan { id: u64, name: String },
    ExportPreset(u64),
    ImportPreset { bytes: Vec<u8>, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: u64,
    pub name: Option<String>,
    pub revision: Option<u64>,
    pub schema: Option<u64>,
    pub broken: bool,
    pub unresolved: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    Plans(Vec<Summary>),
    WorkflowWrite(WorkflowWriteResponse),
    Plan(PlanDocumentResponse),
    Graph(Schema3GraphDocument),
    Preset(PresetDocument),
    Valid(ValidResponse),
}

fn engines() -> Value {
    json!(crate::languages::translation_engines())
}

fn port_spec_dto(spec: &PortSpec) -> PortSpecDto {
    PortSpecDto {
        id: spec.id.to_owned(),
        kind: spec.kind,
        cardinality: spec.cardinality,
    }
}

fn ports_metadata_dto_for_kind(kind: &str) -> NodePortsDto {
    let (inputs, outputs) = ports_for_kind(kind);
    NodePortsDto {
        inputs: inputs.iter().map(port_spec_dto).collect(),
        outputs: outputs.iter().map(port_spec_dto).collect(),
    }
}

fn ports_metadata_for_kind(kind: &str) -> Value {
    serde_json::to_value(ports_metadata_dto_for_kind(kind)).expect("NodePortsDto serializes")
}

fn resolve_node_ref(raw: &str, created: &[String], aliases: &HashMap<String, String>) -> Result<String> {
    if let Some(rest) = raw.strip_prefix('$') {
        if let Some(target) = aliases.get(rest) {
            return Ok(target.clone());
        }
        if let Some(idx_str) = rest.strip_prefix("new")
            && let Ok(idx) = idx_str.parse::<usize>()
            && let Some(target) = created.get(idx)
        {
            return Ok(target.clone());
        }
        return Err(GraphEditError(format!("unknown batch node reference: {raw}")));
    }
    Ok(raw.to_owned())
}

fn split_endpoint(
    raw: &str,
    created: &[String],
    aliases: &HashMap<String, String>,
) -> Result<(String, String)> {
    let (node_raw, port) = raw
        .rsplit_once(':')
        .filter(|(n, p)| !n.is_empty() && !p.is_empty())
        .ok_or_else(|| invalid(format!("expected NODE_ID:PORT, got `{raw}`")))?;
    let node = resolve_node_ref(node_raw, created, aliases)?;
    Ok((node, port.to_owned()))
}

fn parse_node_value(kind: &str, key: &str, value: &str) -> Result<NodeValue> {
    if FORBIDDEN_NODE_SETTING_KEYS.contains(&key) {
        if matches!(key, "consentConfirmed" | "consentVersion") {
            return Err(ConsentRequired(format!("setting `{key}` cannot be modified from CLI")));
        }
        return Err(PolicyDenied);
    }
    match key {
        "device" => {
            if matches!(kind, "core.mic" | "core.speaker") {
                if value == "auto" {
                    return Ok(NodeValue::Capture(Saved {
                        auto: true,
                        ..Saved::default()
                    }));
                }
                let parsed: Value = serde_json::from_str(value)
                    .map_err(|_| invalid("device for mic/speaker must be `auto` or a JSON object"))?;
                let auto = parsed.get("auto").and_then(Value::as_bool).unwrap_or(false);
                if auto {
                    return Ok(NodeValue::Capture(Saved {
                        auto: true,
                        ..Saved::default()
                    }));
                }
                let id = parsed
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("device object requires string `id`"))?
                    .to_owned();
                let name = parsed
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("device object requires string `name`"))?
                    .to_owned();
                let host = parsed
                    .get("host")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                Ok(NodeValue::Capture(Saved { host, name, id, auto: false }))
            } else if kind == "core.output" {
                let parsed: Value = serde_json::from_str(value)
                    .map_err(|_| invalid("device for core.output must be a JSON object with `id` and `name`"))?;
                let id = parsed
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("output device requires string `id`"))?
                    .to_owned();
                let name = parsed
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                Ok(NodeValue::Output { id, name })
            } else {
                Err(invalid(format!("node kind `{kind}` does not accept `device`")))
            }
        }
        "app" => {
            if kind != "core.speaker" {
                return Err(invalid(format!("node kind `{kind}` does not accept `app`")));
            }
            let trimmed = value.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                return Ok(NodeValue::SpeakerApp(None));
            }
            if trimmed.starts_with('{') {
                let parsed: Value = serde_json::from_str(trimmed)
                    .map_err(|_| invalid("app for core.speaker must be a JSON object with `executable` or an executable name"))?;
                let executable = parsed
                    .get("executable")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("app object requires string `executable`"))?;
                let label = parsed.get("label").and_then(Value::as_str).unwrap_or_default();
                let app = SpeakerApp::new(executable, label)
                    .ok_or_else(|| invalid("app executable or label is invalid"))?;
                Ok(NodeValue::SpeakerApp(Some(app)))
            } else {
                let app = SpeakerApp::new(trimmed, "")
                    .ok_or_else(|| invalid("app executable is invalid"))?;
                Ok(NodeValue::SpeakerApp(Some(app)))
            }
        }
        "languagePreset" => {
            if !TABS.contains(&value) {
                return Err(invalid("languagePreset must be one of 1, 2, 3"));
            }
            Ok(NodeValue::Languages(value.to_owned()))
        }
        "translationInstructions" => {
            if kind != "core.translate" {
                return Err(invalid(format!(
                    "node kind `{kind}` does not accept `translationInstructions`"
                )));
            }
            if !value.trim().is_empty() && !crate::config::schema::llm_instructions_valid(value) {
                return Err(invalid(format!(
                    "translationInstructions must be at most {} characters and contain no control characters",
                    crate::config::schema::LLM_INSTRUCTIONS_MAX_CHARS
                )));
            }
            Ok(NodeValue::TranslationInstructions(value.to_owned()))
        }
        "voice" => Ok(NodeValue::Voice(value.to_owned())),
        "engineVoice" => {
            let parsed: Value = serde_json::from_str(value)
                .map_err(|_| invalid("engineVoice must be a JSON object with `id`, `speaker`, and `style`"))?;
            let id = parsed
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("engineVoice requires string `id`"))?
                .to_owned();
            let speaker = parsed
                .get("speaker")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("engineVoice requires string `speaker`"))?
                .to_owned();
            let style = parsed
                .get("style")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("engineVoice requires string `style`"))?
                .to_owned();
            Ok(NodeValue::EngineVoice(EngineVoice { id, speaker, style }))
        }
        "pitch" => {
            let pitch = value
                .parse::<i64>()
                .map_err(|_| invalid("pitch must be an integer in -24..=24"))?;
            if !(-24..=24).contains(&pitch) {
                return Err(invalid("pitch must be in -24..=24"));
            }
            Ok(NodeValue::Pitch(pitch))
        }
        "protect" => value.parse::<f64>().ok().filter(|n| (0.0..=0.5).contains(n))
            .map(NodeValue::Protect).ok_or_else(|| invalid("protect must be in 0..=0.5")),
        "filterRadius" => value.parse::<u8>().ok().filter(|n| *n <= 7)
            .map(NodeValue::FilterRadius).ok_or_else(|| invalid("filterRadius must be an integer in 0..=7")),
        "rmsMixRate" => value.parse::<f64>().ok().filter(|n| (0.0..=1.0).contains(n))
            .map(NodeValue::RmsMixRate).ok_or_else(|| invalid("rmsMixRate must be in 0..=1")),
        "indexRate" => {
            let rate = value
                .parse::<f64>()
                .map_err(|_| invalid("indexRate must be a number in 0..=1"))?;
            if !rate.is_finite() || !(0.0..=1.0).contains(&rate) {
                return Err(invalid("indexRate must be a finite number in 0..=1"));
            }
            Ok(NodeValue::IndexRate(rate))
        }
        "intervalMs" => {
            if kind == "core.text_split" {
                let ms = value
                    .parse::<u64>()
                    .map_err(|_| invalid("intervalMs must be an integer in 0..=10000"))?;
                if !super::node_values::SPLIT_INTERVAL_RANGE.contains(&ms) {
                    return Err(invalid("intervalMs must be an integer in 0..=10000"));
                }
                return Ok(NodeValue::SplitIntervalMs(ms));
            }
            if kind == "core.trigger.interval" {
                let ms = value
                    .parse::<u64>()
                    .map_err(|_| invalid("intervalMs must be an integer in 1000..=3600000"))?;
                if !super::node_values::TRIGGER_INTERVAL_RANGE.contains(&ms) {
                    return Err(invalid("intervalMs must be an integer in 1000..=3600000"));
                }
                return Ok(NodeValue::TriggerIntervalMs(ms));
            }
            let ms = value
                .parse::<u64>()
                .map_err(|_| invalid("intervalMs must be an integer in 100..=60000"))?;
            if !super::node_values::RATE_LIMIT_INTERVAL_RANGE.contains(&ms) {
                return Err(invalid("intervalMs must be an integer in 100..=60000"));
            }
            Ok(NodeValue::RateLimitIntervalMs(ms))
        }
        "overflow" => match value {
            "drop" | "queue" => Ok(NodeValue::RateLimitOverflow(value.to_owned())),
            _ => Err(invalid("overflow must be `drop` or `queue`")),
        },
        "windowMs" => {
            let ms = value
                .parse::<u64>()
                .map_err(|_| invalid("windowMs must be an integer in 100..=60000"))?;
            if !super::node_values::DEBOUNCE_WINDOW_RANGE.contains(&ms) {
                return Err(invalid("windowMs must be an integer in 100..=60000"));
            }
            Ok(NodeValue::DebounceWindowMs(ms))
        }
        "mode" => match value {
            "duplicate" | "any" => Ok(NodeValue::DebounceMode(value.to_owned())),
            _ => Err(invalid("mode must be `duplicate` or `any`")),
        },
        "find" => Ok(NodeValue::TextFind(value.to_owned())),
        "replace" => Ok(NodeValue::TextReplace(value.to_owned())),
        "caseSensitive" => {
            let flag = value
                .parse::<bool>()
                .map_err(|_| invalid("caseSensitive must be true or false"))?;
            Ok(NodeValue::TextCaseSensitive(flag))
        }
        "useRegex" => {
            let flag = value
                .parse::<bool>()
                .map_err(|_| invalid("useRegex must be true or false"))?;
            Ok(NodeValue::TextUseRegex(flag))
        }
        "maskWords" => Ok(NodeValue::TextMaskWords(value.to_owned())),
        "maxChars" => {
            let n = value
                .parse::<u64>()
                .map_err(|_| invalid("maxChars must be a non-negative integer"))?;
            Ok(NodeValue::TextMaxChars(n))
        }
        "template" => Ok(NodeValue::TextTemplate(value.to_owned())),
        "phrase" => Ok(NodeValue::PhraseText(value.to_owned())),
        "delayMs" => {
            if kind == "core.caption_delay" {
                let ms = value
                    .parse::<u64>()
                    .map_err(|_| invalid("delayMs must be an integer in 0..=10000"))?;
                if !super::node_values::CAPTION_DELAY_RANGE.contains(&ms) {
                    return Err(invalid("delayMs must be an integer in 0..=10000"));
                }
                return Ok(NodeValue::CaptionDelayMs(ms));
            }
            if kind == "core.audio_delay" {
                let ms = value
                    .parse::<u64>()
                    .map_err(|_| invalid("delayMs must be an integer in 0..=2000"))?;
                if !super::node_values::AUDIO_DELAY_RANGE.contains(&ms) {
                    return Err(invalid("delayMs must be an integer in 0..=2000"));
                }
                return Ok(NodeValue::AudioDelayMs(ms));
            }
            let ms = value
                .parse::<u64>()
                .map_err(|_| invalid("delayMs must be an integer in 0..=30000"))?;
            if !super::node_values::SLEEP_DELAY_RANGE.contains(&ms) {
                return Err(invalid("delayMs must be an integer in 0..=30000"));
            }
            Ok(NodeValue::SleepDelayMs(ms))
        }
        "every" => {
            let n = value
                .parse::<u64>()
                .map_err(|_| invalid("every must be an integer in 1..=1000"))?;
            if !super::node_values::COUNTER_EVERY_RANGE.contains(&n) {
                return Err(invalid("every must be an integer in 1..=1000"));
            }
            Ok(NodeValue::CounterEvery(n))
        }
        "open" => {
            let flag = value
                .parse::<bool>()
                .map_err(|_| invalid("open must be true or false"))?;
            Ok(NodeValue::GateOpen(flag))
        }
        "matchBy" => match value {
            "keyword" | "language" | "speaker" => Ok(NodeValue::SwitchMatchBy(value.to_owned())),
            _ => Err(invalid("matchBy must be `keyword`, `language`, or `speaker`")),
        },
        "pattern" => Ok(NodeValue::SwitchPattern(value.to_owned())),
        "candidates" => Ok(NodeValue::RandomCandidates(value.to_owned())),
        "hotkey" => Ok(NodeValue::TriggerHotkey(value.to_owned())),
        "thresholdDb" => {
            let db = value
                .parse::<i64>()
                .map_err(|_| invalid("thresholdDb must be an integer in -60..=0"))?;
            if !super::node_values::AUDIO_THRESHOLD_DB_RANGE.contains(&db) {
                return Err(invalid("thresholdDb must be an integer in -60..=0"));
            }
            Ok(NodeValue::AudioThresholdDb(db))
        }
        "cooldownMs" => {
            let ms = value
                .parse::<u64>()
                .map_err(|_| invalid("cooldownMs must be an integer in 100..=60000"))?;
            if !super::node_values::AUDIO_COOLDOWN_RANGE.contains(&ms) {
                return Err(invalid("cooldownMs must be an integer in 100..=60000"));
            }
            Ok(NodeValue::AudioCooldownMs(ms))
        }
        "gainDb" => {
            let db = value
                .parse::<i64>()
                .map_err(|_| invalid("gainDb must be an integer in -24..=24"))?;
            if !super::node_values::AUDIO_GAIN_DB_RANGE.contains(&db) {
                return Err(invalid("gainDb must be an integer in -24..=24"));
            }
            Ok(NodeValue::AudioGainDb(db))
        }
        "regionX" => {
            let v = value.parse::<u64>().map_err(|_| invalid("regionX must be in 0..=999"))?;
            Ok(NodeValue::RegionX(v))
        }
        "regionY" => {
            let v = value.parse::<u64>().map_err(|_| invalid("regionY must be in 0..=999"))?;
            Ok(NodeValue::RegionY(v))
        }
        "regionW" => {
            let v = value.parse::<u64>().map_err(|_| invalid("regionW must be in 1..=1000"))?;
            Ok(NodeValue::RegionW(v))
        }
        "regionH" => {
            let v = value.parse::<u64>().map_err(|_| invalid("regionH must be in 1..=1000"))?;
            Ok(NodeValue::RegionH(v))
        }
        "regionSource" => {
            if !matches!(value, "window" | "monitor" | "vr") {
                return Err(invalid("regionSource must be window, monitor, or vr"));
            }
            Ok(NodeValue::RegionSource(value.to_owned()))
        }
        "appendFile" => {
            crate::controller::messages::local_sinks::validate_append_file_name(value)
                .map_err(invalid)?;
            Ok(NodeValue::AppendFile(value.trim().to_owned()))
        }
        "appendFormat" => match value {
            "plain" | "timestamped" | "csv" | "jsonl" => Ok(NodeValue::AppendFormat(value.to_owned())),
            _ => Err(invalid("appendFormat must be `plain`, `timestamped`, `csv`, or `jsonl`")),
        },
        "oscHost" => {
            crate::controller::messages::local_sinks::validate_local_osc_host(value)
                .map_err(invalid)?;
            Ok(NodeValue::OscHost(value.trim().to_owned()))
        }
        "oscPort" => {
            let port = value
                .parse::<u64>()
                .map_err(|_| invalid("oscPort must be an integer in 1..=65535"))?;
            if !super::node_values::OSC_PORT_RANGE.contains(&port) {
                return Err(invalid("oscPort must be an integer in 1..=65535"));
            }
            Ok(NodeValue::OscPort(port))
        }
        "oscAddress" => {
            crate::controller::messages::local_sinks::validate_osc_address(value)
                .map_err(invalid)?;
            Ok(NodeValue::OscAddress(value.trim().to_owned()))
        }
        "oscValueType" => match value {
            "string" | "int" | "float" | "bool" => Ok(NodeValue::OscValueType(value.to_owned())),
            _ => Err(invalid("oscValueType must be `string`, `int`, `float`, or `bool`")),
        },
        _ => Err(invalid(format!("unsupported node setting key: `{key}`"))),
    }
}

fn node_matches_value(node: &GraphNode, value: &NodeValue) -> bool {
    match value {
        NodeValue::Capture(saved) => node.capture_choice().as_ref() == Some(saved),
        NodeValue::SpeakerApp(app) => node.kind == "core.speaker" && node.speaker_app() == *app,
        NodeValue::Output { id, name } => node.output_choice() == Some((id.as_str(), name.as_str())),
        NodeValue::Languages(tab) => node.own_languages() == Some(tab.as_str()),
        NodeValue::TranslationInstructions(text) => {
            if text.trim().is_empty() {
                node.kind == "core.translate" && !node.settings.contains_key("translationInstructions")
            } else {
                node.own_translation_instructions() == Some(text.as_str())
            }
        }
        NodeValue::Voice(voice) => node.own_voice() == Some(voice.as_str()),
        NodeValue::EngineVoice(voice) => node.own_engine_voice().is_some_and(|(_, cur)| &cur == voice),
        NodeValue::Pitch(pitch) => node.own_pitch() == Some(*pitch),
        NodeValue::IndexRate(rate) => node.own_index_rate() == Some(*rate),
        NodeValue::Protect(x) => node.own_protect() == Some(*x),
        NodeValue::FilterRadius(x) => node.own_filter_radius() == Some(*x),
        NodeValue::RmsMixRate(x) => node.own_rms_mix_rate() == Some(*x),
        NodeValue::RateLimitIntervalMs(ms) => node.own_rate_limit_interval_ms() == Some(*ms),
        NodeValue::RateLimitOverflow(mode) => node.own_rate_limit_overflow() == Some(mode.as_str()),
        NodeValue::DebounceWindowMs(ms) => node.own_debounce_window_ms() == Some(*ms),
        NodeValue::DebounceMode(mode) => node.own_debounce_mode() == Some(mode.as_str()),
        NodeValue::TextFind(text) => node.own_text_find() == Some(text.as_str()),
        NodeValue::TextReplace(text) => node.own_text_replace() == Some(text.as_str()),
        NodeValue::TextCaseSensitive(flag) => node.own_text_case_sensitive() == Some(*flag),
        NodeValue::TextUseRegex(flag) => node.own_text_use_regex() == Some(*flag),
        NodeValue::TextMaskWords(words) => node.own_text_mask_words() == Some(words.as_str()),
        NodeValue::TextMaxChars(n) => {
            node.own_text_max_chars() == Some(*n) || node.own_split_max_chars() == Some(*n)
        }
        NodeValue::TextTemplate(tpl) => node.own_text_template() == Some(tpl.as_str()),
        NodeValue::SplitIntervalMs(ms) => node.own_split_interval_ms() == Some(*ms),
        NodeValue::PhraseText(phrase) => node.own_phrase_text() == Some(phrase.as_str()),
        NodeValue::SleepDelayMs(ms) => node.own_sleep_delay_ms() == Some(*ms),
        NodeValue::CounterEvery(n) => node.own_counter_every() == Some(*n),
        NodeValue::GateOpen(open) => node.own_gate_open() == Some(*open),
        NodeValue::SwitchMatchBy(by) => node.own_switch_match_by() == Some(by.as_str()),
        NodeValue::SwitchPattern(pat) => node.own_switch_pattern() == Some(pat.as_str()),
        NodeValue::RandomCandidates(cands) => node.own_random_candidates() == Some(cands.as_str()),
        NodeValue::TriggerHotkey(keys) => node.own_trigger_hotkey() == Some(keys.as_str()),
        NodeValue::TriggerIntervalMs(ms) => node.own_trigger_interval_ms() == Some(*ms),
        NodeValue::AudioThresholdDb(db) => node.own_audio_threshold_db() == Some(*db),
        NodeValue::AudioCooldownMs(ms) => node.own_audio_cooldown_ms() == Some(*ms),
        NodeValue::CaptionDelayMs(ms) => node.own_caption_delay_ms() == Some(*ms),
        NodeValue::AudioGainDb(db) => node.own_audio_gain_db() == Some(*db),
        NodeValue::AudioDelayMs(ms) => node.own_audio_delay_ms() == Some(*ms),
        NodeValue::RegionX(v) => node.own_region_x() == Some(*v),
        NodeValue::RegionY(v) => node.own_region_y() == Some(*v),
        NodeValue::RegionW(v) => node.own_region_w() == Some(*v),
        NodeValue::RegionH(v) => node.own_region_h() == Some(*v),
        NodeValue::RegionSource(v) => node.own_region_source() == Some(v.as_str()),
        NodeValue::AppendFile(file) => node.own_append_file() == Some(file.as_str()),
        NodeValue::AppendFormat(fmt) => node.own_append_format() == Some(fmt.as_str()),
        NodeValue::OscHost(host) => node.own_osc_host() == Some(host.as_str()),
        NodeValue::OscPort(port) => node.own_osc_port() == Some(*port),
        NodeValue::OscAddress(addr) => node.own_osc_address() == Some(addr.as_str()),
        NodeValue::OscValueType(kind) => node.own_osc_value_type() == Some(kind.as_str()),
    }
}

fn incoming_edges_signature(graph: &FreeGraph, node_id: &str) -> BTreeSet<(String, String, String)> {
    graph
        .edges
        .iter()
        .filter(|e| e.to[0] == node_id && e.is_enabled())
        .map(|e| (e.from[0].clone(), e.from[1].clone(), e.to[1].clone()))
        .collect()
}

fn reachable_sources(graph: &FreeGraph, node_id: &str) -> BTreeSet<String> {
    graph
        .nodes
        .iter()
        .filter(|n| {
            matches!(
                n.kind.as_str(),
                "core.mic" | "core.chat" | "core.speaker" | "core.ocr"
            ) && graph.is_reachable(&n.id, node_id)
        })
        .map(|n| n.id.clone())
        .collect()
}

impl Project {
    /// Builds the typed Schema 3 graph document, optionally embedding port specs.
    pub fn schema3_graph_document(&self, with_ports: bool) -> Schema3GraphDocument {
        let nodes = self
            .graph
            .nodes
            .iter()
            .map(|node| Schema3GraphNode {
                node: node.clone(),
                ports: with_ports.then(|| ports_metadata_dto_for_kind(&node.kind)),
            })
            .collect();
        Schema3GraphDocument {
            schema: FREE_GRAPH_SCHEMA,
            project_id: self.id,
            revision: self.revision,
            name: self.name.clone(),
            nodes,
            edges: self.graph.edges.clone(),
            requires: self.graph.requires.clone(),
            tab: self.tab.clone(),
            own: self.own_dto(),
            targets: self.targets_dto(),
            engines: self.engines_dto(),
            template_origin: self.graph.template_origin.clone(),
        }
    }


    fn checked(self) -> Result<Self> {
        if !self.unresolved.is_empty() {
            return Err(UnresolvedNodes);
        }
        if self.id == 0 {
            if self.revision != 0 || !self.name.is_empty() || self.has_files() {
                return Err(invalid("invalid default plan"));
            }
        } else if self.revision == 0 || !self.valid_name() {
            return Err(invalid("invalid name or revision"));
        }
        if !self.portable(&engines()) {
            return Err(invalid("check the tab, languages, engines and file formats"));
        }
        if let Err(err) = self.graph.validate() {
            return match err {
                GraphValidationError::UnknownKinds(_) => Err(UnresolvedNodes),
                GraphValidationError::Invalid(reason) => Err(invalid(reason)),
            };
        }
        if !self.is_runtime_in_sync_with_graph() {
            return Err(invalid("runtime state is out of sync with the graph"));
        }
        Ok(self)
    }

    fn set_plan_field(&mut self, key: &str, value: &str) -> Result<()> {
        let boolean = || value.parse::<bool>().map_err(|_| invalid("expected true or false"));
        let parts: Vec<_> = key.split('.').collect();
        match parts.as_slice() {
            ["plan", "name"] => {
                self.name = value.trim().into();
                if !self.valid_name() {
                    return Err(invalid("invalid workflow name"));
                }
            }
            ["translate", "tab"] => {
                if !TABS.contains(&value) {
                    return Err(invalid("translate.tab must be 1, 2, or 3"));
                }
                self.tab = value.into();
                for node in &mut self.graph.nodes {
                    if node.kind == "core.translate" && node.settings.contains_key("tab") {
                        node.settings.insert("tab".into(), json!(value));
                    }
                }
            }
            ["translate", tab, field @ ..] => {
                let tab = tab
                    .strip_prefix("tab")
                    .filter(|t| TABS.contains(t))
                    .ok_or_else(|| invalid("unknown tab"))?;
                match field {
                    ["engine"] => {
                        self.engines
                            .set(tab, if value == "DeepL" { "DeepL_API" } else { value });
                    }
                    [group, slot, attr] => {
                        let choice = match *group {
                            "own" => self.own.tab_mut(tab),
                            "targets" => self.targets.tab_mut(tab),
                            _ => None,
                        }
                        .and_then(|slots| slots.get_mut(slot))
                        .ok_or_else(|| invalid("unknown language slot"))?;
                        match *attr {
                            "language" => choice.language = value.into(),
                            "country" => choice.country = value.into(),
                            "enable" => choice.enable = boolean()?,
                            _ => return Err(invalid(format!("unknown plan field: {key}"))),
                        }
                    }
                    _ => return Err(invalid(format!("unknown plan field: {key}"))),
                }
            }
            _ => return Err(invalid(format!("unsupported workflow field: {key}"))),
        }
        Ok(())
    }

    /// Applies an atomic transaction of Schema 3 [`GraphOp`] steps.
    ///
    /// On any error, `self` is left completely untouched.
    pub fn apply_ops(&mut self, ops: &[GraphOp]) -> Result<Vec<OpOutcome>> {
        if ops.is_empty() {
            return Err(invalid("at least one graph operation is required"));
        }
        let original = self.clone();
        let mut candidate = self.clone();
        let mut created: Vec<String> = Vec::new();
        let mut aliases: HashMap<String, String> = HashMap::new();
        let mut outcomes: Vec<OpOutcome> = Vec::with_capacity(ops.len());
        let mut enabled_consent_nodes: BTreeSet<String> = BTreeSet::new();

        for (step, op) in ops.iter().enumerate() {
            let outcome = candidate
                .apply_single_op(op, &mut created, &mut aliases, &mut enabled_consent_nodes)
                .map_err(|err| annotate_step(step, err))?;
            outcomes.push(outcome);
        }

        // Cross-step guard bypass check against the original graph:
        // a batch must not disconnect a required guard from a public sink and then wire around it.
        for orig_guard in original.graph.nodes.iter().filter(|n| n.is_required_guard()) {
            let Some(cand_guard) = candidate.graph.nodes.iter().find(|n| n.id == orig_guard.id) else {
                return Err(GraphEditError(format!(
                    "required guard `{}` cannot be removed",
                    orig_guard.id
                )));
            };
            if !cand_guard.is_required_guard() {
                return Err(GraphEditError(format!(
                    "required guard flag on `{}` cannot be cleared",
                    orig_guard.id
                )));
            }
            for orig_sink in original
                .graph
                .nodes
                .iter()
                .filter(|n| is_public_sink_kind(&n.kind) && original.graph.is_reachable(&orig_guard.id, &n.id))
            {
                if candidate.graph.nodes.iter().any(|n| n.id == orig_sink.id)
                    && candidate.graph.nodes.iter().any(|n| {
                        n.id != orig_guard.id
                            && matches!(
                                n.kind.as_str(),
                                "core.mic" | "core.chat" | "core.speaker" | "core.ocr"
                            )
                            && candidate.graph.is_reachable_enabled(&n.id, &orig_sink.id)
                    })
                    && !candidate.graph.is_reachable_enabled(&orig_guard.id, &orig_sink.id)
                {
                    return Err(GraphEditError(format!(
                        "batch bypassed required guard `{}` into `{}`",
                        orig_guard.id, orig_sink.id
                    )));
                }
            }
        }
        if candidate.graph.has_public_sink_guard_bypass() {
            return Err(GraphEditError("batch bypassed a required safety guard".into()));
        }

        // Do not reuse prior consent when incoming wiring or sources of a consent-requiring node changed.
        let revoke_consent_ids: Vec<String> = candidate
            .graph
            .nodes
            .iter()
            .filter(|node| requires_consent_kind(&node.kind))
            .filter(|node| {
                original
                    .graph
                    .nodes
                    .iter()
                    .find(|orig| orig.id == node.id)
                    .is_some_and(|orig| orig.consent_confirmed())
            })
            .filter(|node| {
                incoming_edges_signature(&original.graph, &node.id)
                    != incoming_edges_signature(&candidate.graph, &node.id)
                    || reachable_sources(&original.graph, &node.id)
                        != reachable_sources(&candidate.graph, &node.id)
            })
            .map(|node| node.id.clone())
            .collect();
        for node_id in revoke_consent_ids {
            if let Some(node) = candidate.graph.nodes.iter_mut().find(|n| n.id == node_id) {
                node.settings.remove("consentConfirmed");
                node.settings.remove("consentVersion");
                node.settings.insert("enabled".into(), json!(false));
            }
            if enabled_consent_nodes.contains(&node_id) {
                return Err(ConsentRequired(format!(
                    "route to `{node_id}` changed; re-confirm consent in the app before enabling"
                )));
            }
        }

        candidate.sync_runtime_from_graph();
        candidate.sync_graph();
        candidate.enforce_consent(false);
        candidate = candidate.checked()?;
        *self = candidate;
        Ok(outcomes)
    }

    fn apply_single_op(
        &mut self,
        op: &GraphOp,
        created: &mut Vec<String>,
        aliases: &mut HashMap<String, String>,
        enabled_consent_nodes: &mut BTreeSet<String>,
    ) -> Result<OpOutcome> {
        match op {
            GraphOp::AddNode {
                kind,
                xy,
                name,
                alias,
            } => {
                let id = self
                    .graph
                    .add_node(kind, xy.unwrap_or([200, 200]))
                    .map_err(map_graph_edit_error)?;
                if let Some(name) = name {
                    let changed = self
                        .graph
                        .rename_node(&id, name)
                        .map_err(map_graph_edit_error)?;
                    if !changed && name.trim().chars().filter(|c| !c.is_control()).count() == 0 {
                        return Err(invalid("node name cannot be empty"));
                    }
                }
                created.push(id.clone());
                if let Some(alias) = alias {
                    if alias.is_empty() || alias.starts_with('$') {
                        return Err(invalid("invalid node alias"));
                    }
                    aliases.insert(alias.clone(), id.clone());
                }
                Ok(OpOutcome::AddNode { node_id: id })
            }
            GraphOp::DuplicateNode { id, offset, alias } => {
                let target = resolve_node_ref(id, created, aliases)?;
                let new_id = self
                    .graph
                    .duplicate_node(&target, offset.unwrap_or([40, 40]))
                    .map_err(map_graph_edit_error)?;
                self.graph.programs.remove(&new_id);
                created.push(new_id.clone());
                if let Some(alias) = alias {
                    if alias.is_empty() || alias.starts_with('$') {
                        return Err(invalid("invalid node alias"));
                    }
                    aliases.insert(alias.clone(), new_id.clone());
                }
                Ok(OpOutcome::DuplicateNode { node_id: new_id })
            }
            GraphOp::RemoveNode { id, splice } => {
                let target = resolve_node_ref(id, created, aliases)?;
                let res = if *splice {
                    self.graph.try_splice_remove_node(&target)
                } else {
                    self.graph.remove_node(&target)
                };
                res.map_err(map_graph_edit_error)?;
                self.graph.programs.remove(&target);
                Ok(OpOutcome::RemoveNode {
                    node_id: target,
                    splice: *splice,
                })
            }
            GraphOp::Connect { from, to } => {
                let (from_node, from_port) = split_endpoint(from, created, aliases)?;
                let (to_node, to_port) = split_endpoint(to, created, aliases)?;
                let outcome = self
                    .graph
                    .connect_ports(&from_node, &from_port, &to_node, &to_port)
                    .map_err(map_graph_edit_error)?;
                let label = match outcome {
                    ConnectOutcome::Added => "added",
                    ConnectOutcome::Replaced { .. } => "replaced",
                    ConnectOutcome::Unchanged => "unchanged",
                };
                Ok(OpOutcome::Connect {
                    outcome: label.into(),
                })
            }
            GraphOp::Disconnect { from, to } => {
                let (from_node, from_port) = split_endpoint(from, created, aliases)?;
                let (to_node, to_port) = split_endpoint(to, created, aliases)?;
                self.graph
                    .disconnect_edge(&from_node, &from_port, &to_node, &to_port)
                    .ok_or_else(|| {
                        GraphEditError(format!(
                            "edge not found: {from_node}:{from_port} -> {to_node}:{to_port}"
                        ))
                    })?;
                Ok(OpOutcome::Disconnect {
                    from: format!("{from_node}:{from_port}"),
                    to: format!("{to_node}:{to_port}"),
                })
            }
            GraphOp::SetNodeEnabled { id, enabled } => {
                let target = resolve_node_ref(id, created, aliases)?;
                self.graph
                    .set_node_enabled(&target, *enabled)
                    .map_err(map_graph_edit_error)?;
                if *enabled
                    && self
                        .graph
                        .nodes
                        .iter()
                        .find(|n| n.id == target)
                        .is_some_and(|n| requires_consent_kind(&n.kind))
                {
                    enabled_consent_nodes.insert(target.clone());
                }
                Ok(OpOutcome::SetNodeEnabled {
                    node_id: target,
                    enabled: *enabled,
                })
            }
            GraphOp::SetNodeSetting { id, key, value } => {
                let target = resolve_node_ref(id, created, aliases)?;
                let node = self
                    .graph
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == target)
                    .ok_or_else(|| GraphEditError(format!("missing node: {target}")))?;
                let parsed = parse_node_value(&node.kind, key, value)?;
                if !node_matches_value(node, &parsed) && !node.set_own(&parsed) {
                    return Err(invalid(format!(
                        "setting `{key}` with value `{value}` is not valid for node `{target}` ({})",
                        node.kind
                    )));
                }
                Ok(OpOutcome::SetNodeSetting {
                    node_id: target,
                    key: key.clone(),
                })
            }
            GraphOp::ClearNodeSettings { id } => {
                let target = resolve_node_ref(id, created, aliases)?;
                let node = self
                    .graph
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == target)
                    .ok_or_else(|| GraphEditError(format!("missing node: {target}")))?;
                node.clear_own();
                Ok(OpOutcome::ClearNodeSettings { node_id: target })
            }
            GraphOp::RenameNode { id, name } => {
                let target = resolve_node_ref(id, created, aliases)?;
                if name.trim().chars().filter(|c| !c.is_control()).count() == 0 {
                    return Err(invalid("node name cannot be empty"));
                }
                self.graph
                    .rename_node(&target, name)
                    .map_err(map_graph_edit_error)?;
                Ok(OpOutcome::RenameNode { node_id: target })
            }
            GraphOp::MoveNode { id, xy } => {
                let target = resolve_node_ref(id, created, aliases)?;
                if !self.graph.nodes.iter().any(|n| n.id == target) {
                    return Err(GraphEditError(format!("missing node: {target}")));
                }
                self.graph.set_node_xy(&target, *xy);
                Ok(OpOutcome::MoveNode { node_id: target })
            }
            GraphOp::SetPlanField { key, value } => {
                self.set_plan_field(key, value)?;
                Ok(OpOutcome::SetPlanField { key: key.clone() })
            }
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Value> {
    if bytes.len() as u64 > project_file::LIMIT {
        return Err(SizeLimitExceeded);
    }
    project_file::parse_json(bytes).map_err(|_| invalid("invalid JSON or duplicate key"))
}

fn looks_like_legacy_projection(data: &Value) -> bool {
    let schema = data.get("schema").and_then(Value::as_u64);
    if matches!(schema, Some(1 | 2)) {
        return true;
    }
    if data
        .get("nodes")
        .and_then(Value::as_array)
        .is_some_and(|nodes| nodes.iter().any(|n| n.get("id").and_then(Value::as_str) == Some("tx.translate")))
    {
        return true;
    }
    if data
        .get("edges")
        .and_then(Value::as_array)
        .is_some_and(|edges| edges.iter().any(|e| e.get("from").is_some_and(Value::is_string)))
    {
        return true;
    }
    false
}

fn validate_schema3_graph_document(data: &Value) -> Result<()> {
    if looks_like_legacy_projection(data) {
        return Err(invalid(
            "legacy schema 1/2 projection is no longer supported; re-export from the saved workflow with `astarot-cli graph json <PLAN>`",
        ));
    }
    let Some(obj) = data.as_object() else {
        return Err(invalid("expected a JSON object"));
    };
    const ALLOWED_KEYS: &[&str] = &[
        "schema",
        "projectId",
        "revision",
        "name",
        "nodes",
        "edges",
        "requires",
        "templateOrigin",
        "tab",
        "routes",
        "own",
        "targets",
        "engines",
        "files",
    ];
    for key in obj.keys() {
        if !ALLOWED_KEYS.contains(&key.as_str()) {
            return Err(invalid(format!("unexpected top-level field: {key}")));
        }
    }
    if obj.get("schema").and_then(Value::as_u64) != Some(FREE_GRAPH_SCHEMA) {
        return Err(invalid("expected schema 3 graph document"));
    }
    let Some(raw_nodes) = obj.get("nodes").and_then(Value::as_array) else {
        return Err(invalid("missing `nodes` array"));
    };
    let mut nodes: Vec<GraphNode> = Vec::with_capacity(raw_nodes.len());
    for raw_node in raw_nodes {
        let Some(node_obj) = raw_node.as_object() else {
            return Err(invalid("each node must be a JSON object"));
        };
        let mut cleaned: Map<String, Value> = node_obj.clone();
        let attached_ports = cleaned.remove("ports");
        let node: GraphNode = serde_json::from_value(Value::Object(cleaned))
            .map_err(|_| invalid("invalid Schema 3 node structure"))?;
        if !is_known_kind(&node.kind) {
            return Err(UnresolvedNodes);
        }
        if let Some(ports) = attached_ports
            && ports != ports_metadata_for_kind(&node.kind)
        {
            return Err(invalid(format!(
                "port metadata on node `{}` does not match kind `{}`",
                node.id, node.kind
            )));
        }
        nodes.push(node);
    }
    let edges: Vec<GraphEdge> = serde_json::from_value(
        obj.get("edges")
            .cloned()
            .ok_or_else(|| invalid("missing `edges` array"))?,
    )
    .map_err(|_| invalid("invalid Schema 3 edges array"))?;
    let requires: GraphRequires = match obj.get("requires") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| invalid("invalid `requires`"))?,
        None => GraphRequires::default(),
    };
    let template_origin = match obj.get("templateOrigin") {
        Some(v) => Some(serde_json::from_value(v.clone()).map_err(|_| invalid("invalid `templateOrigin`"))?),
        None => None,
    };
    let graph = FreeGraph {
        nodes,
        edges,
        requires,
        template_origin,
        programs: BTreeMap::new(),
    };
    graph.validate().map_err(|err| match err {
        GraphValidationError::UnknownKinds(_) => UnresolvedNodes,
        GraphValidationError::Invalid(reason) => invalid(reason),
    })?;
    if graph.has_public_sink_guard_bypass() {
        return Err(invalid("graph bypasses a required safety guard"));
    }
    Ok(())
}

fn check_document_path(path: &Path, export: bool) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(name.as_str(), "config.json" | "secrets.json")
        || (export && name.ends_with(".astarot-graph.json"))
    {
        return Err(invalid(
            "choose a separate preset file, outside the settings and saved plan names",
        ));
    }
    Ok(())
}

pub fn read_document(path: &Path) -> Result<Vec<u8>> {
    check_document_path(path, false)?;
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() > project_file::LIMIT) {
        return Err(SizeLimitExceeded);
    }
    Ok(project_file::read_bytes(path)?)
}

pub fn write_preset_document(
    path: &Path,
    preset: &PresetDocument,
    dry_run: bool,
) -> Result<PresetLocation> {
    let value = serde_json::to_value(preset).map_err(|_| Io)?;
    write_preset(path, &value, dry_run)
}

pub fn write_preset(path: &Path, preset: &Value, dry_run: bool) -> Result<PresetLocation> {
    check_document_path(path, true)?;
    if path.extension().is_none_or(|ext| ext != "json") {
        return Err(invalid("use a .json file"));
    }
    if fs::symlink_metadata(path).is_ok() {
        return Err(OutputExists);
    }
    let bytes = share::text(preset)
        .map_err(|e| if e.kind() == io::ErrorKind::FileTooLarge { SizeLimitExceeded } else { Io })?
        .into_bytes();
    let imported = share::decode_preset(preset, String::new(), &engines())?;
    share::check_saved_size(imported, None)
        .map_err(|e| if e.kind() == io::ErrorKind::FileTooLarge { SizeLimitExceeded } else { Io })?;
    let destination = files::Destination::prepare(files::export_parent(path))?;
    if dry_run {
        return Ok(PresetLocation::Requested);
    }
    files::export_json(path, &destination, &bytes).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            OutputExists
        } else {
            e.into()
        }
    })
}

// Deserialize only the five delivery settings. Opening Config would migrate
// the user's profile and consult the secret store even for a dry run.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "SCREAMING_SNAKE_CASE")]
struct Settings {
    route_switches: Option<Value>,
    selected_tab_no: Value,
    selected_your_languages: Option<Value>,
    selected_target_languages: Option<Value>,
    selected_translation_engines: Option<Value>,
}

fn setting<T: SettingValue + Default>(data: Option<Value>) -> T {
    data.as_ref().map(T::from_stored).unwrap_or_default()
}

pub struct Library<'a> {
    pub directory: &'a Path,
}

impl Library<'_> {
    fn path(&self, id: u64) -> PathBuf {
        self.directory.join(format!("{id}.astarot-graph.json"))
    }

    fn default_plan(&self) -> Result<Project> {
        let path = self.directory.join("config.json");
        let s: Settings = match project_file::open_regular(&path, u64::MAX) {
            Ok(file) => {
                serde_json::from_reader(io::BufReader::new(file)).map_err(|_| invalid("invalid config.json"))?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e.into()),
        };
        // Match the loading branch of translation_engines_check, without opening Config.
        let available = crate::languages::translation_engines();
        let mut engines = TabEngines::default();
        for (tab, engine) in setting::<TabEngines>(s.selected_translation_engines).iter() {
            if available.iter().any(|known| known == engine) {
                engines.set(tab, engine);
            }
        }
        let tab: String = s
            .selected_tab_no
            .as_str()
            .filter(|tab| TABS.contains(tab))
            .unwrap_or(TABS[0])
            .into();
        let routes: RouteSwitches = setting(s.route_switches);
        let graph =
            super::free_graph::FreeGraph::canonical(&routes, &tab, [0; 4], &std::collections::HashMap::new());
        Project {
            id: 0,
            revision: 0,
            name: String::new(),
            files: [0; 4],
            graph,
            unresolved: vec![],
            tab,
            routes,
            own: setting(s.selected_your_languages),
            targets: setting(s.selected_target_languages),
            engines,
            config_summary: Box::default(),
        }
        .checked()
    }

    fn listed_id(&self, name: &str) -> Result<Option<u64>> {
        let Some((number, suffix)) = name.split_once('.') else {
            return Ok(None);
        };
        let Ok(id) = number.parse::<u64>() else {
            return Ok(None);
        };
        if id == 0 || number != id.to_string() || !suffix.eq_ignore_ascii_case("astarot-graph.json") {
            return Ok(None);
        }
        // Only the canonical path is ever read. On a case-sensitive volume
        // a distinct mixed-case entry cannot contribute another plan.
        Ok((suffix == "astarot-graph.json" || self.contains_id(id)?).then_some(id))
    }

    fn ids(&self) -> Result<Vec<u64>> {
        let mut ids = vec![0];
        let entries = match fs::read_dir(self.directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(ids),
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let name = entry?.file_name();
            if let Some(name) = name.to_str()
                && let Some(id) = self.listed_id(name)?
            {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    /// Check the canonical path even if the directory listing is stale.
    pub fn contains_id(&self, id: u64) -> Result<bool> {
        if id == 0 {
            return Ok(true);
        }
        match fs::symlink_metadata(self.path(id)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn load(&self, id: u64) -> Result<(Project, Value)> {
        if id == 0 {
            let p = self.default_plan()?;
            let data = p.encode();
            return Ok((p, data));
        }
        if !self.contains_id(id)? {
            return Err(NotFound);
        }
        let data = parse(&read_document(&self.path(id))?)?;
        let p = Project::decode(&data)
            .filter(|p| p.id == id && p.revision > 0 && p.valid_name())
            .ok_or_else(|| invalid("invalid plan identity"))?;
        Ok((p, data))
    }

    fn summary(&self, id: u64) -> Summary {
        let mut summary = Summary {
            id,
            name: None,
            revision: None,
            schema: None,
            broken: true,
            unresolved: false,
        };
        if let Ok((p, data)) = self.load(id) {
            summary.name = Some(if id == 0 { "default".into() } else { p.name.clone() });
            summary.revision = Some(p.revision);
            summary.schema = if p.unresolved.is_empty() {
                Some(FREE_GRAPH_SCHEMA)
            } else {
                data["schema"].as_u64()
            };
            summary.unresolved = !p.unresolved.is_empty();
            summary.broken = !summary.unresolved && p.checked().is_err();
        }
        summary
    }

    fn next_id_after(&self, mut id: u64) -> Result<u64> {
        loop {
            id = id.checked_add(1).ok_or(RevisionConflict)?;
            // Broken plans and entries created since the listing still occupy their paths.
            // write_project still compares under the lock after this probe.
            if !self.contains_id(id)? {
                return Ok(id);
            }
        }
    }

    /// Compare the saved snapshot without another read of the numbered file.
    pub fn saved_provider_matches(&self, data: &Value) -> Option<bool> {
        let p = Project::decode(data)?;
        Some(p.provider_matches(&self.default_plan().ok()?))
    }

    /// Compare a typed saved workflow document without another read of the numbered file.
    pub fn saved_provider_matches_document(&self, document: &ProjectDocument) -> Option<bool> {
        let value = serde_json::to_value(document).ok()?;
        self.saved_provider_matches(&value)
    }

    fn save(
        &self,
        mut p: Project,
        previous: Option<Value>,
        dry_run: bool,
        action: WorkflowWriteAction,
        outcomes: Vec<OpOutcome>,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<Response> {
        p.name = p.name.trim().into();
        if previous.is_none() {
            let last = self
                .ids()?
                .into_iter()
                .rev()
                .find(|&id| id != 0 && !self.summary(id).broken)
                .unwrap_or(0);
            p.id = self.next_id_after(last.max(super::workflow::highest(self.directory)?))?;
        }
        p.sync_runtime_from_graph();
        p.sync_graph();
        p.enforce_consent(false);
        p.revision = p.revision.checked_add(1).ok_or(RevisionConflict)?;
        let path = self.path(p.id);
        let checked = p.checked()?;
        let data = checked.encode();
        if crate::config::to_python_json(&data).len() as u64 > project_file::LIMIT {
            return Err(SizeLimitExceeded);
        }
        if !dry_run {
            fs::create_dir_all(self.directory)?;
            crate::config::write_project_checked(&path, previous.as_ref(), &data, check)?;
        }
        let document = checked.encode_document();
        let before = if dry_run {
            previous
                .map(|data| -> Result<_> {
                    let previous = Project::decode(&data).ok_or(Io)?;
                    Ok(StoredWorkflowDocument::Schema3(previous.encode_document()))
                })
                .transpose()?
        } else {
            None
        };
        Ok(Response::WorkflowWrite(WorkflowWriteResponse {
            action,
            dry_run,
            valid: true,
            before,
            document,
            outcomes,
        }))
    }

    pub fn execute(&self, request: Request, expected_revision: Option<u64>, dry_run: bool) -> Result<Response> {
        self.execute_checked(request, expected_revision, dry_run, || Ok(()))
    }

    /// Saves a duplicate of an already-loaded in-memory project (such as the live default project)
    /// through the same validation, size-limit, lock, and pre-commit check path as `SavePlan`.
    pub(crate) fn save_duplicate_checked(
        &self,
        project: Project,
        name: String,
        dry_run: bool,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<Response> {
        self.save(
            project.duplicate(name),
            None,
            dry_run,
            WorkflowWriteAction::Saved,
            Vec::new(),
            check,
        )
    }

    /// Recheck the caller's selector under the same lock as the compare and replace.
    /// The check must only read the library. It runs only for a real plan write.
    pub fn execute_checked(
        &self,
        request: Request,
        expected_revision: Option<u64>,
        dry_run: bool,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<Response> {
        use Request::*;
        let read = |id| {
            let (p, data) = self.load(id)?;
            if expected_revision.is_some_and(|rev| rev != p.revision) {
                return Err(RevisionConflict);
            }
            Ok((p.checked()?, data))
        };
        match request {
            ListPlans => Ok(Response::Plans(self.ids()?.into_iter().map(|id| self.summary(id)).collect())),
            GetPlan(id) => {
                let (p, data) = self.load(id)?;
                let name = if id == 0 {
                    "default".into()
                } else {
                    p.name.clone()
                };
                if !p.unresolved.is_empty() {
                    return Ok(Response::Plan(PlanDocumentResponse {
                        project_id: id,
                        revision: p.revision,
                        name,
                        schema: data["schema"].as_u64(),
                        unresolved: true,
                        provider_matches: None,
                        document: None,
                    }));
                }
                let p = p.checked()?;
                let document = StoredWorkflowDocument::Schema3(p.encode_document());
                let provider_matches = if id == 0 {
                    Some(true)
                } else {
                    self.default_plan()
                        .ok()
                        .map(|default| p.provider_matches(&default))
                };
                Ok(Response::Plan(PlanDocumentResponse {
                    project_id: id,
                    revision: p.revision,
                    name,
                    schema: Some(FREE_GRAPH_SCHEMA),
                    unresolved: false,
                    provider_matches,
                    document: Some(document),
                }))
            }
            GetGraph { id, with_ports } => {
                let (p, _) = read(id)?;
                Ok(Response::Graph(p.schema3_graph_document(with_ports)))
            }
            ValidatePlan(id) => {
                let (p, _) = read(id)?;
                p.graph.validate().map_err(|err| match err {
                    GraphValidationError::UnknownKinds(_) => UnresolvedNodes,
                    GraphValidationError::Invalid(reason) => invalid(reason),
                })?;
                Ok(Response::Valid(ValidResponse { valid: true }))
            }
            ValidateDocument { bytes, graph } => {
                let data = parse(&bytes)?;
                if data.get("format").is_some() {
                    share::decode_preset(&data, String::new(), &engines())?;
                } else if graph {
                    validate_schema3_graph_document(&data)?;
                } else {
                    if looks_like_legacy_projection(&data) && data.get("nodes").is_some() {
                        return Err(invalid(
                            "legacy schema 1/2 projection is no longer supported; re-export from the saved workflow with `astarot-cli graph json <PLAN>`",
                        ));
                    }
                    Project::decode(&data)
                        .filter(|p| p.id != 0)
                        .ok_or_else(|| invalid("invalid saved plan"))?
                        .checked()?;
                }
                Ok(Response::Valid(ValidResponse { valid: true }))
            }
            MutateGraph { id, ops } => {
                if id == 0 {
                    return Err(PolicyDenied);
                }
                let (mut p, old) = read(id)?;
                let outcomes = p.apply_ops(&ops)?;
                self.save(p, Some(old), dry_run, WorkflowWriteAction::Mutated, outcomes, check)
            }
            SavePlan { id, name } => self.save(
                read(id)?.0.duplicate(name),
                None,
                dry_run,
                WorkflowWriteAction::Saved,
                Vec::new(),
                check,
            ),
            ExportPreset(id) => Ok(Response::Preset(read(id)?.0.share_document())),
            ImportPreset { bytes, name } => self.save(
                share::decode_preset(&parse(&bytes)?, name, &engines())?,
                None,
                dry_run,
                WorkflowWriteAction::Imported,
                Vec::new(),
                check,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_file_limits_are_not_the_plan_size_limit() {
        let error = io::Error::from(io::ErrorKind::FileTooLarge);
        assert!(matches!(PlanError::from(error), Io));
        assert!(matches!(
            parse(&vec![0; project_file::LIMIT as usize + 1]),
            Err(SizeLimitExceeded)
        ));
    }

    #[test]
    fn mixed_case_listing_requires_an_addressable_canonical_path() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        let alias = "1.ASTAROT-GRAPH.JSON";
        assert_eq!(library.listed_id(alias).unwrap(), None);
        fs::write(library.path(1), b"occupied").unwrap();
        assert_eq!(library.listed_id(alias).unwrap(), Some(1));
        fs::write(dir.path().join(alias), b"other").unwrap();
        assert_eq!(library.ids().unwrap(), [0, 1]);
    }

    #[test]
    fn allocation_skips_entries_missing_from_the_listing() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        let last_seen = *library.ids().unwrap().last().unwrap();
        for id in [1, 2] {
            fs::write(library.path(id), b"occupied").unwrap();
        }
        assert_eq!(library.next_id_after(last_seen).unwrap(), 3);
        assert!(matches!(library.next_id_after(u64::MAX), Err(RevisionConflict)));
    }

    #[test]
    fn write_preset_rejects_a_shared_file_whose_saved_form_exceeds_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Library { directory: dir.path() }.default_plan().unwrap();
        let mut preset = project.share();
        let mut count = 0usize;
        while share::text(&preset).is_ok() {
            let imported = share::decode_preset(&preset, String::new(), &engines()).unwrap();
            if share::check_saved_size(imported, None).is_err() {
                break;
            }
            for _ in 0..20 {
                count += 1;
                project.graph.add_node("core.translate", [0, count as i32]).unwrap();
            }
            preset = project.share();
            assert!(count < 2000, "expected saved size to exceed limit before shared size");
        }
        assert!(share::text(&preset).is_ok(), "shared text fits within LIMIT");
        assert!(matches!(
            write_preset(&dir.path().join("too-big-to-import.json"), &preset, true),
            Err(SizeLimitExceeded)
        ));
    }

    #[test]
    fn schema3_batch_supports_new_node_aliases_and_rolls_back_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        library
            .execute(
                Request::SavePlan {
                    id: 0,
                    name: "Batch".into(),
                },
                None,
                false,
            )
            .unwrap();
        let before = fs::read(library.path(1)).unwrap();

        // Failing step 2 must roll back step 0 and step 1 completely.
        let err = library
            .execute(
                Request::MutateGraph {
                    id: 1,
                    ops: vec![
                        GraphOp::AddNode {
                            kind: "core.glossary".into(),
                            xy: Some([420, 120]),
                            name: Some("Glossary".into()),
                            alias: Some("gl".into()),
                        },
                        GraphOp::Connect {
                            from: "asr.mic:text".into(),
                            to: "$gl:text".into(),
                        },
                        GraphOp::SetNodeSetting {
                            id: "$gl".into(),
                            key: "consentConfirmed".into(),
                            value: "true".into(),
                        },
                    ],
                },
                Some(1),
                false,
            )
            .unwrap_err();
        assert!(matches!(err, ConsentRequired(ref msg) if msg.starts_with("step 2:")), "{err:?}");
        assert_eq!(fs::read(library.path(1)).unwrap(), before);

        // Valid batch with $new0 and node setting succeeds in one revision.
        let Response::WorkflowWrite(doc) = library
            .execute(
                Request::MutateGraph {
                    id: 1,
                    ops: vec![
                        GraphOp::AddNode {
                            kind: "core.translate".into(),
                            xy: Some([500, 180]),
                            name: Some("Second Tx".into()),
                            alias: None,
                        },
                        GraphOp::SetNodeSetting {
                            id: "$new0".into(),
                            key: "languagePreset".into(),
                            value: "2".into(),
                        },
                        GraphOp::Connect {
                            from: "asr.mic:text".into(),
                            to: "$new0:text".into(),
                        },
                    ],
                },
                Some(1),
                false,
            )
            .unwrap()
        else {
            panic!("expected mutated workflow document");
        };
        assert_eq!(doc.document.revision, 2);
        assert_eq!(doc.outcomes.len(), 3);
    }

    #[test]
    fn disconnect_then_bypass_required_guard_in_batch_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        let mut plan = library.default_plan().unwrap().duplicate("Guarded".into());
        plan.id = 1;
        plan.revision = 1;
        let guard = plan.graph.add_node("core.glossary", [900, 84]).unwrap();
        plan.graph
            .nodes
            .iter_mut()
            .find(|n| n.id == guard)
            .unwrap()
            .settings
            .insert("requiredGuard".into(), json!(true));
        plan.graph.disconnect_edge("tx.send", "text", "out.chatbox", "text").unwrap();
        plan.graph.connect_ports("tx.send", "text", &guard, "text").unwrap();
        plan.graph.connect_ports(&guard, "text", "out.chatbox", "text").unwrap();
        plan.sync_runtime_from_graph();
        fs::write(library.path(1), plan.encode().to_string()).unwrap();

        let err = library
            .execute(
                Request::MutateGraph {
                    id: 1,
                    ops: vec![
                        GraphOp::Disconnect {
                            from: format!("{guard}:text"),
                            to: "out.chatbox:text".into(),
                        },
                        GraphOp::Connect {
                            from: "tx.send:text".into(),
                            to: "out.chatbox:text".into(),
                        },
                    ],
                },
                Some(1),
                false,
            )
            .unwrap_err();
        assert!(matches!(err, GraphEditError(_)), "{err:?}");
    }

    #[test]
    fn legacy_projection_json_is_rejected_with_migration_guidance() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        let legacy = json!({
            "schema": 1,
            "projectId": 1,
            "revision": 1,
            "name": "Old",
            "nodes": [{"id": "tx.translate", "tab": "1"}],
            "edges": [{"from": "in.mic:text", "to": "out.chatbox:text", "translate": true}]
        });
        let err = library
            .execute(
                Request::ValidateDocument {
                    bytes: legacy.to_string().into_bytes(),
                    graph: true,
                },
                None,
                false,
            )
            .unwrap_err();
        assert!(
            matches!(err, ValidationFailed(ref issues) if issues.iter().any(|s| s.contains("astarot-cli graph json"))),
            "{err:?}"
        );
    }

    #[test]
    fn set_node_setting_supports_translation_instructions_and_validates() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        let mut plan = library.default_plan().unwrap().duplicate("Instructions".into());
        plan.id = 1;
        plan.revision = 1;
        fs::write(library.path(1), plan.encode().to_string()).unwrap();

        let set = |id: &str, value: &str| {
            library.execute(
                Request::MutateGraph {
                    id: 1,
                    ops: vec![GraphOp::SetNodeSetting {
                        id: id.into(),
                        key: "translationInstructions".into(),
                        value: value.into(),
                    }],
                },
                None,
                false,
            )
        };

        // Valid setting and idempotent re-set on core.translate succeed.
        set("tx.send", "Use casual tone").unwrap();
        let (loaded, _) = library.load(1).unwrap();
        let tx = loaded.graph.nodes.iter().find(|n| n.id == "tx.send").unwrap();
        assert_eq!(tx.own_translation_instructions(), Some("Use casual tone"));
        set("tx.send", "Use casual tone").unwrap();

        // Empty or whitespace clears the override, and repeated clear is idempotent.
        set("tx.send", "   ").unwrap();
        let (cleared, _) = library.load(1).unwrap();
        let tx = cleared.graph.nodes.iter().find(|n| n.id == "tx.send").unwrap();
        assert_eq!(tx.own_translation_instructions(), None);
        assert!(!tx.settings.contains_key("translationInstructions"));
        set("tx.send", "").unwrap();

        // Control chars, oversized text, and non-translation nodes are rejected.
        assert!(matches!(set("tx.send", "line1\nline2"), Err(ValidationFailed(_))));
        let too_long = "a".repeat(crate::config::schema::LLM_INSTRUCTIONS_MAX_CHARS + 1);
        assert!(matches!(set("tx.send", &too_long), Err(ValidationFailed(_))));
        assert!(matches!(set("in.mic", "Use casual tone"), Err(ValidationFailed(_))));
    }
}
