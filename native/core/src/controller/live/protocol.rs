//! Typed `astarot-cli-1` protocol DTOs, events, and CLI JSON envelopes (Issue #3001 B-3, ADR-029).
//!
//! This module is the single source of truth for the wire and CLI response shapes of
//! `astarot-cli-1`. Existing field names, casing, optionality, and variant shapes are preserved
//! verbatim so that `astarot-cli-2` (#3033) can build on a frozen, golden-tested v1 baseline.

use super::{EditorState, LiveCapabilities, LiveFeature, LiveRequest, MuteOrigin};
use crate::controller::messages::plan::{
    free_graph::{GraphEdge, GraphNode, GraphRequires, PortCardinality, PortKind, TemplateOrigin},
    graph::{OpOutcome, Summary},
};
use crate::controller::readiness::{self, Action, Reason};
use crate::controller::resource_budget::OverBudget;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Stable CLI JSON envelope schema identifier for `astarot-cli-1`.
pub const CLI_SCHEMA_V1: &str = "astarot-cli-1";

/// Legacy four-route switch entry embedded in saved workflow documents and presets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSwitchDto {
    pub on: bool,
    pub translate: bool,
}

/// Language slot entry (`own` / `targets`) embedded in workflow documents and presets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageSlotDto {
    pub language: String,
    pub country: String,
    pub enable: bool,
}

/// Static port metadata embedded in `graph json --with-ports`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortSpecDto {
    pub id: String,
    pub kind: PortKind,
    pub cardinality: PortCardinality,
}

/// Input and output port metadata attached to a node when `--with-ports` is requested.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodePortsDto {
    pub inputs: Vec<PortSpecDto>,
    pub outputs: Vec<PortSpecDto>,
}

/// Node object emitted by `graph json` (with optional `ports` when `--with-ports` is set).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Schema3GraphNode {
    #[serde(flatten)]
    pub node: GraphNode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<NodePortsDto>,
}

/// Schema 3 graph document emitted by `graph json` and live `plan show default`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema3GraphDocument {
    pub schema: u64,
    pub project_id: u64,
    pub revision: u64,
    pub name: String,
    pub nodes: Vec<Schema3GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub requires: GraphRequires,
    pub tab: String,
    pub own: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub targets: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub engines: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_origin: Option<TemplateOrigin>,
}

/// Full saved Schema 3 workflow document (`Project::encode`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDocument {
    pub schema: u64,
    pub project_id: u64,
    pub revision: u64,
    pub name: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    #[serde(default)]
    pub requires: GraphRequires,
    pub tab: String,
    pub routes: BTreeMap<String, RouteSwitchDto>,
    pub own: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub targets: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub engines: BTreeMap<String, String>,
    pub files: [u8; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_origin: Option<TemplateOrigin>,
}

/// Legacy Schema 1 or 2 workflow document loaded directly from disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyProjectDocument {
    pub schema: u64,
    pub project_id: u64,
    pub revision: u64,
    pub name: String,
    pub tab: String,
    pub routes: BTreeMap<String, RouteSwitchDto>,
    pub own: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub targets: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub engines: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<[u8; 4]>,
}

/// Stored workflow document as persisted on disk (Schema 3 or legacy Schema 1/2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StoredWorkflowDocument {
    Schema3(ProjectDocument),
    Legacy(LegacyProjectDocument),
}

/// Portable workflow preset (`astarot-workflow-1`) produced by `plan save --preset`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetDocument {
    pub format: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub tab: String,
    pub routes: BTreeMap<String, RouteSwitchDto>,
    pub own: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub targets: BTreeMap<String, BTreeMap<String, LanguageSlotDto>>,
    pub engines: BTreeMap<String, String>,
}

/// Compact workflow reference embedded in `live status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRef {
    pub id: u64,
    pub revision: u64,
    pub name: String,
}

/// Compact CLI undo-slot reference embedded in `live status` and `plan rm`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliUndoRef {
    pub id: u64,
    pub name: String,
}

/// Active state of the six Stage 3 controllable features in `live status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveActiveFeatures {
    pub translation: bool,
    pub mic: bool,
    pub listening: bool,
    pub ocr: bool,
    pub tts: bool,
    pub rvc: bool,
}

/// Readiness status of one feature in `featureReadiness` (`astarot-cli-1` wire shape).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FeatureReadinessEntry {
    Blocked {
        ready: bool,
        reason: Reason,
        action: Option<Action>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing: Vec<Reason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        budget: Option<OverBudget>,
    },
    Ready {
        ready: bool,
    },
}

impl FeatureReadinessEntry {
    pub fn ready() -> Self {
        Self::Ready { ready: true }
    }

    pub fn from_block(block: &readiness::Block) -> Self {
        Self::Blocked {
            ready: false,
            reason: block.reason,
            action: block.action,
            missing: block.missing.clone(),
            budget: block.over_budget,
        }
    }

    pub fn is_ready(&self) -> bool {
        match self {
            Self::Ready { ready } | Self::Blocked { ready, .. } => *ready,
        }
    }
}

/// Static readiness map of all six main switches (uses legacy `snake_case` switch IDs in `cli-1`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureReadinessMap {
    pub translation: FeatureReadinessEntry,
    pub transcription_send: FeatureReadinessEntry,
    pub transcription_receive: FeatureReadinessEntry,
    pub ocr: FeatureReadinessEntry,
    pub tts: FeatureReadinessEntry,
    pub rvc: FeatureReadinessEntry,
}

/// Voice output route status snapshot (uses `snake_case` keys in `astarot-cli-1`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRouteSnapshot {
    pub phase: String,
    pub managed: bool,
    pub requested_muted: bool,
    pub observed_muted: Option<bool>,
    pub ready: bool,
    pub pending: bool,
    pub error: Option<String>,
    pub preparing: bool,
    pub generation: u64,
    pub closed: bool,
    pub requested_direct_suppressed: bool,
    pub observed_direct_suppressed: Option<bool>,
    pub observation_id: String,
    pub covers_direct: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Voice mute and route observation section of `live status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveVoiceStatus {
    pub muted: bool,
    pub mute_origin: MuteOrigin,
    pub route_id: String,
    pub observation_generation: u64,
    pub observation_token: String,
    pub route: Option<VoiceRouteSnapshot>,
}

/// Response payload for `LiveRequest::Status` (`live status`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStatus {
    pub protocol: u32,
    pub boot_generation: u64,
    pub capability_generation: u64,
    pub capabilities: LiveCapabilities,
    pub ui_language: String,
    pub delivery_epoch: u64,
    pub can_switch_now: bool,
    pub busy_reasons: Vec<String>,
    pub active_workflow: Option<WorkflowRef>,
    pub running_workflow: Option<WorkflowRef>,
    pub features: LiveActiveFeatures,
    pub feature_readiness: FeatureReadinessMap,
    pub saving_files: bool,
    pub finalizing_files: bool,
    pub stopping_files: bool,
    pub talk_ai_active: bool,
    pub recording_phrase: bool,
    pub editor: EditorState,
    pub voice: LiveVoiceStatus,
    pub cli_undo: Option<CliUndoRef>,
}

/// Response payload for `ValidatePlan` / `ValidateDocument`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidResponse {
    pub valid: bool,
}

/// Response payload acknowledging `ClientFrame::Watch`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchAckResponse {
    pub watching: bool,
}

/// Resolved saved workflow payload for `plan show` (`id > 0`, or `id == 0` in offline file mode).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedPlanDocument {
    #[serde(flatten)]
    pub document: StoredWorkflowDocument,
    pub provider_matches: Option<bool>,
    pub unresolved: bool,
}

/// Default workflow payload for live `plan show default` (`id == 0` in live mode).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultLivePlanDocument {
    #[serde(flatten)]
    pub graph: Schema3GraphDocument,
    pub provider_matches: bool,
    pub unresolved: bool,
}

/// Read-only stub returned by `plan show` when a saved workflow contains unknown node kinds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedPlanDocument {
    pub project_id: u64,
    pub revision: u64,
    pub name: String,
    pub schema: Option<u64>,
    pub unresolved: bool,
}

/// Response payload for `GetPlan` (`plan show`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PlanDocumentResponse {
    Saved(SavedPlanDocument),
    DefaultLive(DefaultLivePlanDocument),
    Unresolved(UnresolvedPlanDocument),
}

/// Dry-run preview payload returned by `MutateGraph`, `SavePlan`, and `ImportPreset`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDryRunDocument {
    pub before: Option<StoredWorkflowDocument>,
    pub after: ProjectDocument,
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcomes: Option<Vec<OpOutcome>>,
}

/// Committed `MutateGraph` payload (`ProjectDocument` plus `outcomes` and optional single-op fields).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutatedWorkflowDocument {
    #[serde(flatten)]
    pub document: ProjectDocument,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_outcome: Option<String>,
    pub outcomes: Vec<OpOutcome>,
}

/// Dry-run preview payload for `DeleteWorkflow` (`plan rm --dry-run`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteWorkflowDryRun {
    pub dry_run: bool,
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub node_count: usize,
    pub replaces_cli_undo: Option<CliUndoRef>,
}

/// Committed payload for `DeleteWorkflow` (`plan rm`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteWorkflowCommitted {
    pub deleted: bool,
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub node_count: usize,
    pub undo_token: String,
    pub replaced_cli_undo: Option<CliUndoRef>,
}

/// Response payload for `LiveRequest::DeleteWorkflow`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DeleteWorkflowResponse {
    Deleted(DeleteWorkflowCommitted),
    DryRun(DeleteWorkflowDryRun),
}

/// Response payload for `LiveRequest::UndoDeleteWorkflow` (`plan undo-delete`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoDeleteWorkflowResponse {
    pub restored: bool,
    pub id: u64,
    pub revision: u64,
    pub name: String,
}

/// Response payload for `LiveRequest::ReorderWorkflows` (`plan reorder`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderWorkflowsResponse {
    pub order: Vec<u64>,
}

/// Response payload for `LiveRequest::ApplyWorkflow` (`plan apply <PLAN>`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyWorkflowResponse {
    pub applied: bool,
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub delivery_epoch: u64,
}

/// Legacy `astarot-cli-1` `StartFeature` inner `result` payload.
///
/// `translation`/`mic`/`listening`/`ocr` return a boolean (`true`), while `tts` and `rvc` return
/// a status object. Uniform normalization is deferred to `astarot-cli-2` (#3033 D2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StartFeatureResult {
    Flag(bool),
    Object(Map<String, Value>),
}

impl TryFrom<Value> for StartFeatureResult {
    type Error = &'static str;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        match value {
            Value::Bool(flag) => Ok(Self::Flag(flag)),
            Value::Object(map) => Ok(Self::Object(map)),
            _ => Err("feature_start_result_invalid_type"),
        }
    }
}

/// Response payload for `LiveRequest::StartFeature` (`live start <FEATURE>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StartFeatureResponse {
    Started {
        feature: LiveFeature,
        started: bool,
        unchanged: bool,
        result: StartFeatureResult,
    },
    Unchanged {
        feature: LiveFeature,
        started: bool,
        unchanged: bool,
    },
}

/// Response payload for `LiveRequest::MuteVoice` (`live voice mute`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MuteVoiceResponse {
    pub muted: bool,
    pub unchanged: bool,
    pub mute_origin: MuteOrigin,
    pub route_id: String,
    pub observation_generation: u64,
    pub observation_token: String,
    pub route: VoiceRouteSnapshot,
}

/// Committed response payload for `LiveRequest::UnmuteVoice` when output was muted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmuteVoiceCommitted {
    pub unmuted: bool,
    pub committed: bool,
    pub unchanged: bool,
    pub request_id: u64,
    pub previous_mute_origin: MuteOrigin,
    pub route_id: String,
    pub observation_generation: u64,
    pub observation_token: String,
    pub route: VoiceRouteSnapshot,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recording_error: Vec<String>,
}

/// Unchanged response payload for `LiveRequest::UnmuteVoice` when output was already unmuted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmuteVoiceUnchanged {
    pub unmuted: bool,
    pub unchanged: bool,
    pub route_id: String,
    pub observation_token: String,
}

/// Response payload for `LiveRequest::UnmuteVoice` (`live voice unmute`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UnmuteVoiceResponse {
    Committed(UnmuteVoiceCommitted),
    Unchanged(UnmuteVoiceUnchanged),
}

/// Typed `astarot-cli-1` IPC response payload carried by `ServerFrame::Response`.
///
/// Variant ordering is significant for `#[serde(untagged)]` deserialization: more specific shapes
/// (carrying required discriminating keys such as `after`, `outcomes`, `unresolved`, or `routes`)
/// precede subsets (`ProjectDocument`, `Schema3GraphDocument`, `ValidResponse`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LiveResponse {
    Status(LiveStatus),
    Plans(Vec<Summary>),
    WatchAck(WatchAckResponse),
    DeleteWorkflow(DeleteWorkflowResponse),
    UndoDeleteWorkflow(UndoDeleteWorkflowResponse),
    ReorderWorkflows(ReorderWorkflowsResponse),
    ApplyWorkflow(ApplyWorkflowResponse),
    StartFeature(StartFeatureResponse),
    MuteVoice(MuteVoiceResponse),
    UnmuteVoice(UnmuteVoiceResponse),
    Preset(PresetDocument),
    WorkflowDryRun(WorkflowDryRunDocument),
    WorkflowMutated(MutatedWorkflowDocument),
    Plan(PlanDocumentResponse),
    WorkflowSaved(ProjectDocument),
    Graph(Schema3GraphDocument),
    Valid(ValidResponse),
}

impl LiveResponse {
    /// Checks whether this response variant is valid for `request`.
    pub fn matches_request(&self, request: &LiveRequest) -> bool {
        match request {
            LiveRequest::Status => matches!(self, Self::Status(_)),
            LiveRequest::ListPlans => matches!(self, Self::Plans(_)),
            LiveRequest::GetPlan { .. } => matches!(self, Self::Plan(_)),
            LiveRequest::GetGraph { .. } => matches!(self, Self::Graph(_)),
            LiveRequest::ValidatePlan { .. } | LiveRequest::ValidateDocument { .. } => {
                matches!(self, Self::Valid(_))
            }
            LiveRequest::MutateGraph { dry_run: true, .. }
            | LiveRequest::SavePlan { dry_run: true, .. }
            | LiveRequest::ImportPreset { dry_run: true, .. } => {
                matches!(self, Self::WorkflowDryRun(_))
            }
            LiveRequest::MutateGraph { dry_run: false, .. } => {
                matches!(self, Self::WorkflowMutated(_))
            }
            LiveRequest::SavePlan { dry_run: false, .. }
            | LiveRequest::ImportPreset { dry_run: false, .. } => {
                matches!(self, Self::WorkflowSaved(_))
            }
            LiveRequest::ExportPreset { .. } => matches!(self, Self::Preset(_)),
            LiveRequest::DeleteWorkflow { dry_run: true, .. } => {
                matches!(self, Self::DeleteWorkflow(DeleteWorkflowResponse::DryRun(_)))
            }
            LiveRequest::DeleteWorkflow { dry_run: false, .. } => {
                matches!(self, Self::DeleteWorkflow(DeleteWorkflowResponse::Deleted(_)))
            }
            LiveRequest::UndoDeleteWorkflow { .. } => matches!(self, Self::UndoDeleteWorkflow(_)),
            LiveRequest::ReorderWorkflows { .. } => matches!(self, Self::ReorderWorkflows(_)),
            LiveRequest::ApplyWorkflow { .. } => matches!(self, Self::ApplyWorkflow(_)),
            LiveRequest::StartFeature { .. } => matches!(self, Self::StartFeature(_)),
            LiveRequest::MuteVoice => matches!(self, Self::MuteVoice(_)),
            LiveRequest::UnmuteVoice { .. } => matches!(self, Self::UnmuteVoice(_)),
        }
    }

    /// Serializes this typed response into its `serde_json::Value` wire representation.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("LiveResponse serializes to JSON")
    }
}

/// Typed `astarot-cli-1` `live watch` event body (`kind` + `payload`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum LiveEventBody {
    LiveDisabled {},
    WorkflowSaved {
        id: u64,
        revision: u64,
    },
    WorkflowCreated {
        id: u64,
        revision: u64,
    },
    WorkflowImported {
        id: u64,
        revision: u64,
    },
    WorkflowRestored {
        id: u64,
        revision: u64,
    },
    WorkflowDeleted {
        id: u64,
    },
    WorkflowsReordered {
        order: Vec<u64>,
    },
    WorkflowApplied {
        id: u64,
        revision: u64,
        name: String,
    },
    FeatureStarted {
        feature: LiveFeature,
    },
    VoiceMuted {
        origin: MuteOrigin,
        #[serde(rename = "observationToken")]
        observation_token: String,
    },
    VoiceUnmuted {
        #[serde(rename = "requestId")]
        request_id: u64,
        #[serde(rename = "previousMuteOrigin")]
        previous_mute_origin: MuteOrigin,
        #[serde(rename = "observationToken")]
        observation_token: String,
    },
}

impl LiveEventBody {
    /// Returns the wire `kind` string for this event.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::LiveDisabled {} => "live_disabled",
            Self::WorkflowSaved { .. } => "workflow_saved",
            Self::WorkflowCreated { .. } => "workflow_created",
            Self::WorkflowImported { .. } => "workflow_imported",
            Self::WorkflowRestored { .. } => "workflow_restored",
            Self::WorkflowDeleted { .. } => "workflow_deleted",
            Self::WorkflowsReordered { .. } => "workflows_reordered",
            Self::WorkflowApplied { .. } => "workflow_applied",
            Self::FeatureStarted { .. } => "feature_started",
            Self::VoiceMuted { .. } => "voice_muted",
            Self::VoiceUnmuted { .. } => "voice_unmuted",
        }
    }
}

/// Monotonic watch event emitted to `live watch` subscribers (`astarot-cli-1`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveEvent {
    pub seq: u64,
    pub boot_generation: u64,
    #[serde(flatten)]
    pub body: LiveEventBody,
}

impl LiveEvent {
    /// Returns the wire `kind` string for this event.
    pub fn kind(&self) -> &'static str {
        self.body.kind()
    }
}

/// Warning entry attached to a CLI `--json` success envelope (e.g., preset destination changed).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliWarning {
    pub code: String,
    pub message: String,
    pub path: Option<String>,
}

/// CLI `--json` success envelope (`{"ok": true, "schema": "astarot-cli-1", "data": ...}`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CliSuccessEnvelope<T> {
    pub ok: bool,
    pub schema: String,
    pub data: T,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<CliWarning>,
}

impl<T> CliSuccessEnvelope<T> {
    pub fn v1(data: T, warnings: Vec<CliWarning>) -> Self {
        Self {
            ok: true,
            schema: CLI_SCHEMA_V1.to_owned(),
            data,
            warnings,
        }
    }
}

/// Typed `error.details` shapes emitted by `astarot-cli-1`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CliErrorDetails {
    ValidationIssues(Vec<String>),
    Reason { reason: String },
    Capability { capability: String },
    Reasons { reasons: Vec<String> },
}

/// Error object inside [`CliErrorEnvelope`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliErrorBody {
    pub code: String,
    pub message: String,
    pub details: Option<CliErrorDetails>,
}

/// CLI `--json` error envelope (`{"ok": false, "schema": "astarot-cli-1", "error": {...}}`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliErrorEnvelope {
    pub ok: bool,
    pub schema: String,
    pub error: CliErrorBody,
}

impl CliErrorEnvelope {
    pub fn v1(code: impl Into<String>, message: impl Into<String>, details: Option<CliErrorDetails>) -> Self {
        Self {
            ok: false,
            schema: CLI_SCHEMA_V1.to_owned(),
            error: CliErrorBody {
                code: code.into(),
                message: message.into(),
                details,
            },
        }
    }
}

/// Node summary inside `plugin validate --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginValidateNodeDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub param_count: usize,
}

/// Bundled file summary inside `plugin validate --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginValidateFileDto {
    pub path: String,
    pub sha256: String,
}

/// Declared action summary inside `plugin validate --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginValidateActionDto {
    pub id: String,
    pub label: String,
    pub vr_menu: bool,
}

/// Response payload for offline `plugin validate --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginValidateResponse {
    pub id: String,
    pub version: String,
    pub license: String,
    pub os: String,
    pub arch: String,
    pub protocol: u32,
    pub program: String,
    pub sha256: String,
    pub archive_sha256: Option<String>,
    pub nodes: Vec<PluginValidateNodeDto>,
    pub files: Vec<PluginValidateFileDto>,
    pub capabilities: Vec<String>,
    pub actions: Vec<PluginValidateActionDto>,
    pub total_bytes: u64,
    pub max_package_bytes: u64,
}

/// Response payload for offline `plugin pack --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPackResponse {
    pub id: String,
    pub version: String,
    pub output: String,
    pub archive_bytes: u64,
    pub archive_sha256: String,
    pub program_sha256: String,
    pub total_bytes: u64,
}

/// Five boolean flags exposed by the local MCP adapter (`live mcp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPipelineFlags {
    pub tts: bool,
    pub rvc: bool,
    pub asr_mic: bool,
    pub asr_listening: bool,
    pub translation: bool,
}

impl McpPipelineFlags {
    pub fn from_status(status: &LiveStatus, readiness: bool) -> Self {
        if readiness {
            Self {
                tts: status.feature_readiness.tts.is_ready(),
                rvc: status.feature_readiness.rvc.is_ready(),
                asr_mic: status.feature_readiness.transcription_send.is_ready(),
                asr_listening: status.feature_readiness.transcription_receive.is_ready(),
                translation: status.feature_readiness.translation.is_ready(),
            }
        } else {
            Self {
                tts: status.features.tts,
                rvc: status.features.rvc,
                asr_mic: status.features.mic,
                asr_listening: status.features.listening,
                translation: status.features.translation,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::resource_budget::Resource;
    use serde_json::json;

    #[test]
    fn live_event_all_eleven_variants_preserve_exact_v1_wire_shape_and_round_trip() {
        let cases: Vec<(LiveEventBody, Value)> = vec![
            (
                LiveEventBody::LiveDisabled {},
                json!({"seq": 1, "bootGeneration": 42, "kind": "live_disabled", "payload": {}}),
            ),
            (
                LiveEventBody::WorkflowSaved { id: 2, revision: 3 },
                json!({"seq": 1, "bootGeneration": 42, "kind": "workflow_saved", "payload": {"id": 2, "revision": 3}}),
            ),
            (
                LiveEventBody::WorkflowCreated { id: 2, revision: 1 },
                json!({"seq": 1, "bootGeneration": 42, "kind": "workflow_created", "payload": {"id": 2, "revision": 1}}),
            ),
            (
                LiveEventBody::WorkflowImported { id: 3, revision: 1 },
                json!({"seq": 1, "bootGeneration": 42, "kind": "workflow_imported", "payload": {"id": 3, "revision": 1}}),
            ),
            (
                LiveEventBody::WorkflowRestored { id: 3, revision: 1 },
                json!({"seq": 1, "bootGeneration": 42, "kind": "workflow_restored", "payload": {"id": 3, "revision": 1}}),
            ),
            (
                LiveEventBody::WorkflowDeleted { id: 3 },
                json!({"seq": 1, "bootGeneration": 42, "kind": "workflow_deleted", "payload": {"id": 3}}),
            ),
            (
                LiveEventBody::WorkflowsReordered { order: vec![2, 1] },
                json!({"seq": 1, "bootGeneration": 42, "kind": "workflows_reordered", "payload": {"order": [2, 1]}}),
            ),
            (
                LiveEventBody::WorkflowApplied { id: 2, revision: 3, name: "Alpha".into() },
                json!({"seq": 1, "bootGeneration": 42, "kind": "workflow_applied", "payload": {"id": 2, "revision": 3, "name": "Alpha"}}),
            ),
            (
                LiveEventBody::FeatureStarted { feature: LiveFeature::Translation },
                json!({"seq": 1, "bootGeneration": 42, "kind": "feature_started", "payload": {"feature": "translation"}}),
            ),
            (
                LiveEventBody::VoiceMuted {
                    origin: MuteOrigin::Cli,
                    observation_token: "42:linux:direct:2".into(),
                },
                json!({"seq": 1, "bootGeneration": 42, "kind": "voice_muted", "payload": {"origin": "cli", "observationToken": "42:linux:direct:2"}}),
            ),
            (
                LiveEventBody::VoiceUnmuted {
                    request_id: 7,
                    previous_mute_origin: MuteOrigin::User,
                    observation_token: "42:linux:direct:3".into(),
                },
                json!({"seq": 1, "bootGeneration": 42, "kind": "voice_unmuted", "payload": {"requestId": 7, "previousMuteOrigin": "user", "observationToken": "42:linux:direct:3"}}),
            ),
        ];

        for (body, expected) in cases {
            let event = LiveEvent {
                seq: 1,
                boot_generation: 42,
                body,
            };
            let actual = serde_json::to_value(&event).unwrap();
            assert_eq!(actual, expected, "wire mismatch for {}", event.kind());
            let decoded: LiveEvent = serde_json::from_value(actual).unwrap();
            assert_eq!(decoded, event);
        }
    }

    #[test]
    fn feature_readiness_entry_distinguishes_ready_and_blocked_shapes() {
        let ready = FeatureReadinessEntry::ready();
        assert_eq!(serde_json::to_value(&ready).unwrap(), json!({"ready": true}));
        assert_eq!(
            serde_json::from_value::<FeatureReadinessEntry>(json!({"ready": true})).unwrap(),
            ready
        );

        let blocked_wait = FeatureReadinessEntry::Blocked {
            ready: false,
            reason: Reason::TranslationDownloading,
            action: None,
            missing: Vec::new(),
            budget: None,
        };
        let v = serde_json::to_value(&blocked_wait).unwrap();
        assert_eq!(v, json!({"ready": false, "reason": "translation_downloading", "action": null}));
        assert_eq!(serde_json::from_value::<FeatureReadinessEntry>(v).unwrap(), blocked_wait);

        let blocked_budget = FeatureReadinessEntry::Blocked {
            ready: false,
            reason: Reason::ResourceBudget,
            action: Some(Action::AdvancedSettings),
            missing: vec![Reason::TtsModel, Reason::TtsOutputDevice],
            budget: Some(OverBudget {
                resource: Resource::Vram,
                predicted_bytes: 5_000,
                limit_bytes: 4_000,
            }),
        };
        let v2 = serde_json::to_value(&blocked_budget).unwrap();
        assert_eq!(
            v2,
            json!({
                "ready": false,
                "reason": "resource_budget",
                "action": "advanced_settings",
                "missing": ["tts_model", "tts_output_device"],
                "budget": {"resource": "vram", "predicted_bytes": 5000, "limit_bytes": 4000}
            })
        );
        assert_eq!(serde_json::from_value::<FeatureReadinessEntry>(v2).unwrap(), blocked_budget);
    }
}
