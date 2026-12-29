//! Allowlisted live CLI control service and safety boundaries (ADR-029).
//!
//! All live operations are disabled by default (`LIVE_CLI_ENABLED = false`) and split into
//! independent risk-tiered toggles. Permanent prohibitions (stopping running features, shutting
//! down, switching busy workflows, granting consent, reading/writing API keys or conversation
//! transcripts) are structurally absent from [`LiveRequest`].

use super::Core;
pub mod protocol;
pub mod transport;
pub use protocol::{
    ApplyWorkflowResponse, BudgetDetailDto, CLI_SCHEMA_V2, CliErrorBody, CliErrorDetails,
    CliErrorEnvelope, CliSuccessEnvelope, CliUndoRef, CliWarning, DeleteWorkflowResponse,
    FeatureReadinessEntry, FeatureReadinessMap, LanguageSlotDto, LegacyProjectDocument,
    LiveActiveFeatures, LiveEvent, LiveEventBody, LiveResponse, LiveStatus, LiveVoiceStatus,
    McpPipelineFlags, MuteVoiceResponse, NodePortsDto, PlanDocumentResponse, PluginDoctorResponse,
    PluginInitResponse, PluginPackResponse,
    PluginValidateActionDto, PluginValidateFileDto, PluginValidateNodeDto, PluginValidateResponse,
    PortSpecDto, PresetDocument, ProjectDocument, ReorderWorkflowsResponse, RouteSwitchDto,
    Schema3GraphDocument, Schema3GraphNode, StartFeatureResponse, StoredWorkflowDocument,
    UndoDeleteWorkflowResponse, UnmuteVoiceResponse, ValidResponse, VoiceRouteSnapshot,
    WatchAckResponse, WorkflowRef, WorkflowWriteAction, WorkflowWriteResponse,
};
use super::messages::plan::{
    Project,
    graph::{GraphOp, Library, PlanError, Request as FileRequest, Response as FileResponse, Summary},
};
use crate::config::{Config, keys};
use crate::dispatch::Dispatcher;
use crate::protocol::Reply;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Live protocol version spoken between `astarot-cli` and the running app (`astarot-cli-2`, D6).
pub const LIVE_PROTOCOL_VERSION: u32 = 2;

/// Maximum NDJSON frame size in bytes (256 KiB).
pub const MAX_LIVE_FRAME_BYTES: usize = 256 * 1024;

/// Maximum concurrent live IPC client connections.
pub const MAX_LIVE_CONNECTIONS: usize = 8;

/// Risk-split capability flags for live CLI operations. All default to `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCapabilities {
    pub workflow_write: bool,
    pub workflow_switch: bool,
    pub start_passive: bool,
    pub start_mic: bool,
    pub start_voice_out: bool,
    pub voice_mute: bool,
    pub voice_unmute: bool,
}

impl LiveCapabilities {
    pub fn from_config(config: &Config) -> Self {
        Self {
            workflow_write: config.read(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE),
            workflow_switch: config.read(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH),
            start_passive: config.read(keys::LIVE_CLI_ALLOW_START_PASSIVE),
            start_mic: config.read(keys::LIVE_CLI_ALLOW_START_MIC),
            start_voice_out: config.read(keys::LIVE_CLI_ALLOW_START_VOICE_OUT),
            voice_mute: config.read(keys::LIVE_CLI_ALLOW_VOICE_MUTE),
            voice_unmute: config.read(keys::LIVE_CLI_ALLOW_VOICE_UNMUTE),
        }
    }

    pub fn intersect(self, other: Self) -> Self {
        Self {
            workflow_write: self.workflow_write && other.workflow_write,
            workflow_switch: self.workflow_switch && other.workflow_switch,
            start_passive: self.start_passive && other.start_passive,
            start_mic: self.start_mic && other.start_mic,
            start_voice_out: self.start_voice_out && other.start_voice_out,
            voice_mute: self.voice_mute && other.voice_mute,
            voice_unmute: self.voice_unmute && other.voice_unmute,
        }
    }
}

/// Origin of the active voice output mute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MuteOrigin {
    #[default]
    None,
    User,
    Cli,
}

impl MuteOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::User => "user",
            Self::Cli => "cli",
        }
    }
}

/// Snapshot of UI editor dirty state pushed into `Core` (non-blocking for RPC threads, D5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorState {
    pub open_plan_id: Option<u64>,
    pub dirty: bool,
    pub generation: u64,
    pub synced: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            open_plan_id: None,
            dirty: false,
            generation: 0,
            synced: true,
        }
    }
}

impl EditorState {
    pub fn is_dirty_or_unsynced_for(&self, id: u64) -> bool {
        !self.synced || (self.dirty && self.open_plan_id == Some(id))
    }
}

/// Stage 3 startable features (asymmetric: start only, never stop).
/// Talk AI and file recording are excluded permanently because they require interactive consent/confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveFeature {
    Translation,
    Listening,
    Ocr,
    Mic,
    Tts,
    Rvc,
}

impl LiveFeature {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Translation => "translation",
            Self::Listening => "listening",
            Self::Ocr => "ocr",
            Self::Mic => "mic",
            Self::Tts => "tts",
            Self::Rvc => "rvc",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "translation" => Some(Self::Translation),
            "listening" => Some(Self::Listening),
            "ocr" => Some(Self::Ocr),
            "mic" => Some(Self::Mic),
            "tts" => Some(Self::Tts),
            "rvc" => Some(Self::Rvc),
            _ => None,
        }
    }

    fn active_index(self) -> usize {
        match self {
            Self::Translation => 0,
            Self::Mic => 1,
            Self::Listening => 2,
            Self::Ocr => 3,
            Self::Tts => 4,
            Self::Rvc => 5,
        }
    }
}

/// Allowlisted typed live RPC requests.
/// Stop operations, consent grants, secrets, Talk AI start, and file recording start are omitted by design.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum LiveRequest {
    // Stage 1: read-only inspection
    Status,
    ListPlans,
    GetPlan {
        id: u64,
    },
    GetGraph {
        id: u64,
        #[serde(default)]
        with_ports: bool,
    },
    ValidatePlan {
        id: u64,
    },
    ValidateDocument {
        bytes: Vec<u8>,
        #[serde(default)]
        graph: bool,
    },
    // Stage 2: workflow write & idle switch
    MutateGraph {
        id: u64,
        ops: Vec<GraphOp>,
        #[serde(default)]
        expected_rev: Option<u64>,
        #[serde(default)]
        dry_run: bool,
    },
    SavePlan {
        id: u64,
        name: String,
        #[serde(default)]
        expected_rev: Option<u64>,
        #[serde(default)]
        dry_run: bool,
    },
    ExportPreset {
        id: u64,
        #[serde(default)]
        expected_rev: Option<u64>,
    },
    ImportPreset {
        bytes: Vec<u8>,
        name: String,
        #[serde(default)]
        dry_run: bool,
    },
    DeleteWorkflow {
        id: u64,
        expected_rev: u64,
        confirm_name: String,
        #[serde(default)]
        dry_run: bool,
    },
    UndoDeleteWorkflow {
        token: String,
    },
    ReorderWorkflows {
        ids: Vec<u64>,
        expected_order: Vec<u64>,
    },
    ApplyWorkflow {
        id: u64,
        #[serde(default)]
        expected_rev: Option<u64>,
    },
    // Stage 3: asymmetric start & output mute/unmute
    StartFeature {
        feature: LiveFeature,
    },
    MuteVoice,
    UnmuteVoice {
        expected_observation: String,
    },
}

/// UI notifications emitted by live operations (routed through `AppCommands` in PR 5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveUiEvent {
    WorkflowsChanged,
    WorkflowApplied { id: u64, revision: u64 },
    FeatureStarted { feature: LiveFeature },
    VoiceMutedByCli,
    VoiceUnmutePending { request_id: u64, previous_origin: MuteOrigin },
    VoiceUnmuteCommitted { request_id: u64, previous_origin: MuteOrigin },
    VoiceUnmuteAborted { request_id: u64, reason: String },
}

/// Structured audit record for high-risk live operations (especially output unmute, D12 & D18).
/// Contains only metadata — never speech text, API keys, nonces, or raw CLI arguments.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveAuditRecord {
    pub timestamp_ms: u64,
    pub request_id: u64,
    pub phase: String,
    pub actor: String,
    pub action: String,
    pub previous_mute_origin: MuteOrigin,
    pub route_id: String,
    pub outcome: String,
    pub reason: Option<String>,
}

/// Persistent audit sink for mandatory unmute records (D12 & D18).
pub trait LiveAuditSink: Send + Sync {
    fn write(&self, record: &LiveAuditRecord) -> Result<(), String>;
}

/// Default audit sink appending JSONL to `<state_dir>/live-audit.log` even when diagnostic logs are off.
pub struct FileAuditSink {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileAuditSink {
    pub fn new(state_dir: &Path) -> Self {
        Self {
            path: state_dir.join("live-audit.log"),
            lock: Mutex::new(()),
        }
    }
}

impl LiveAuditSink for FileAuditSink {
    fn write(&self, record: &LiveAuditRecord) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let line = serde_json::to_string(record).map_err(|e| e.to_string())?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| e.to_string())?;
        writeln!(file, "{line}").map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// UI notification sink for live operations.
/// `register_unmute_notice` runs BEFORE unmuting output; failing it keeps output muted (D12).
pub trait LiveUiSink: Send + Sync {
    fn notify(&self, event: LiveUiEvent);
    fn register_unmute_notice(&self, request_id: u64, previous_origin: MuteOrigin) -> Result<(), String>;
    fn commit_unmute_notice(&self, request_id: u64, previous_origin: MuteOrigin) -> Result<(), String>;
    fn cancel_unmute_notice(&self, request_id: u64, reason: &str);
}

#[derive(Default)]
struct NoopUiSink;

impl LiveUiSink for NoopUiSink {
    fn notify(&self, _event: LiveUiEvent) {}
    fn register_unmute_notice(&self, _request_id: u64, _previous_origin: MuteOrigin) -> Result<(), String> {
        Err("ui_notice_sink_unregistered".into())
    }
    fn commit_unmute_notice(&self, _request_id: u64, _previous_origin: MuteOrigin) -> Result<(), String> {
        Err("ui_notice_sink_unregistered".into())
    }
    fn cancel_unmute_notice(&self, _request_id: u64, _reason: &str) {}
}

/// Injectable feature starter so live Stage 3 start can invoke the real Dispatcher in production
/// and deterministic fakes in tests (e.g., racing a user stop mid-start).
pub trait LiveFeatureStarter: Send + Sync {
    fn start(&self, core: &Core, feature: LiveFeature) -> Result<(), PlanError>;
}

/// Real Dispatcher-backed feature starter (start endpoints only; never stop).
/// Holds a `Weak<Dispatcher>` to avoid a reference cycle with `Core`.
pub struct DispatcherFeatureStarter {
    dispatcher: Weak<Dispatcher>,
}

impl DispatcherFeatureStarter {
    pub fn new(dispatcher: Weak<Dispatcher>) -> Self {
        Self { dispatcher }
    }
}

impl LiveFeatureStarter for DispatcherFeatureStarter {
    fn start(&self, core: &Core, feature: LiveFeature) -> Result<(), PlanError> {
        use crate::dispatch::CoreCommand;
        use crate::protocol::input::{DirectStart, TranscriptionOn, TtsOn};

        let dispatcher = self.dispatcher.upgrade().ok_or(PlanError::LiveUnavailable)?;
        let mut command = match feature {
            LiveFeature::Translation => CoreCommand::EnableTranslation,
            LiveFeature::Mic => CoreCommand::EnableTranscriptionSend(TranscriptionOn::plain()),
            LiveFeature::Listening => CoreCommand::EnableTranscriptionReceive(TranscriptionOn::plain()),
            LiveFeature::Ocr => CoreCommand::EnableOcrCapture,
            LiveFeature::Tts => {
                let generation = core.tts_generation().unwrap_or(0);
                CoreCommand::EnableTts(TtsOn { generation })
            }
            LiveFeature::Rvc => {
                let source = core
                    .preferred_direct_voice_endpoint()
                    .map_err(|reason| PlanError::ValidationFailed(vec![reason.into()]))?;
                // Direct voice conversion captures a live audio source; require startMic capability.
                let (_, caps, _) = core.live().effective_policy(core.config());
                if !caps.start_mic {
                    return Err(PlanError::CapabilityDenied("startMic".into()));
                }
                let settings = core.config().read(keys::DIRECT_VOICE_SETTINGS);
                let device = if settings.rvc_device.is_empty() {
                    "auto"
                } else {
                    settings.rvc_device.as_str()
                };
                let options = json!({
                    "engine": "rvc",
                    "runtime": settings.rvc_runtime,
                    "model": settings.rvc_model,
                    "index": settings.rvc_index,
                    "pitch": settings.rvc_pitch,
                    "index_rate": settings.rvc_index_rate,
            "protect": settings.rvc_protect, "filter_radius": settings.rvc_filter_radius, "rms_mix_rate": settings.rvc_rms_mix_rate,
                    "device": device,
                    "threads": settings.rvc_threads,
                    "highpass": settings.rvc_highpass,
                });
                if astarot_voice_conversion::process::rvc_options(&options).is_err() {
                    return Err(PlanError::ValidationFailed(vec![
                        "rvc_options_invalid".into(),
                    ]));
                }
                CoreCommand::StartDirectVoice(DirectStart {
                    source,
                    generation: 0,
                    mode: crate::voice_settings::DirectMode::Converted,
                    options,
                })
            }
        };
        core.stamp_command(&mut command);
        let Reply { status, result } = dispatcher.call_command(&command);
        if status == 200 {
            if result == Value::Bool(false) || result.get("ok") == Some(&Value::Bool(false)) {
                return Err(PlanError::ValidationFailed(vec![
                    result
                        .get("error_code")
                        .and_then(Value::as_str)
                        .unwrap_or("feature_start_refused")
                        .to_owned(),
                ]));
            }
            if matches!(
                feature,
                LiveFeature::Translation
                    | LiveFeature::Mic
                    | LiveFeature::Listening
                    | LiveFeature::Ocr
            ) && !core.active_features()[feature.active_index()]
            {
                return Err(PlanError::ValidationFailed(vec![
                    "feature_not_active_after_start".into(),
                ]));
            }
            if !(result.is_boolean() || result.is_object()) {
                return Err(PlanError::ValidationFailed(vec![
                    "feature_start_result_invalid_type".into(),
                ]));
            }
            Ok(())
        } else if status == 409 || status == 423 {
            Err(PlanError::WorkflowBusy(vec![
                result
                    .get("error_code")
                    .and_then(Value::as_str)
                    .unwrap_or("feature_busy")
                    .to_owned(),
            ]))
        } else {
            Err(PlanError::ValidationFailed(vec![
                result
                    .get("error_code")
                    .and_then(Value::as_str)
                    .or_else(|| result.get("message").and_then(Value::as_str))
                    .unwrap_or("feature start refused")
                    .to_owned(),
            ]))
        }
    }
}

/// Saved CLI deletion entry kept completely separate from UI's `Delivery::deleted` (D10).
#[derive(Clone, Debug)]
pub(crate) struct CliDeletedEntry {
    pub id: u64,
    pub token: String,
    pub name: String,
    pub data: Value,
}

#[derive(Default)]
struct StartupPolicy {
    /// True when `--enable-live-cli` was passed at app startup (this launch only, never saved).
    startup_enabled: bool,
    /// Cleared if the user disables live CLI in the UI during this launch.
    override_cleared: bool,
    /// Pre-approved capabilities snapshotted from config at launch when `--enable-live-cli` is used.
    startup_cap: Option<LiveCapabilities>,
    /// Last observed config snapshot to detect config writes and advance capability generation.
    last_config: Option<(bool, LiveCapabilities)>,
}

#[derive(Default)]
struct VoiceMuteTrack {
    origin: MuteOrigin,
    route_id: String,
    observation_generation: u64,
    pending_notice_recovery: Vec<u64>,
}

struct EventBus {
    seq: u64,
    ring: VecDeque<LiveEvent>,
    subscribers: Vec<std::sync::mpsc::SyncSender<LiveEvent>>,
}

/// Shared live control state owned by [`Core`].
pub struct LiveState {
    boot_generation: u64,
    capability_generation: AtomicU64,
    stop_generation: AtomicU64,
    audit_seq: AtomicU64,
    undo_seq: AtomicU64,
    policy: Mutex<StartupPolicy>,
    editor: RwLock<EditorState>,
    cli_deleted: Mutex<Option<CliDeletedEntry>>,
    /// Serializes mute origin changes with live unmute's final verification and `route.resume()`.
    voice_mute_commit: Mutex<()>,
    voice_mute: Mutex<VoiceMuteTrack>,
    event_bus: Mutex<EventBus>,
    audit_sink: RwLock<Option<Arc<dyn LiveAuditSink>>>,
    ui_sink: RwLock<Arc<dyn LiveUiSink>>,
    feature_starter: RwLock<Option<Arc<dyn LiveFeatureStarter>>>,
}

impl LiveState {
    pub(crate) fn new() -> Self {
        let boot_generation = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            .max(1);
        Self {
            boot_generation,
            capability_generation: AtomicU64::new(1),
            stop_generation: AtomicU64::new(1),
            audit_seq: AtomicU64::new(0),
            undo_seq: AtomicU64::new(0),
            policy: Mutex::new(StartupPolicy::default()),
            editor: RwLock::new(EditorState::default()),
            cli_deleted: Mutex::new(None),
            voice_mute_commit: Mutex::new(()),
            voice_mute: Mutex::new(VoiceMuteTrack {
                origin: MuteOrigin::None,
                route_id: "default".into(),
                observation_generation: 1,
                pending_notice_recovery: Vec::new(),
            }),
            event_bus: Mutex::new(EventBus {
                seq: 0,
                ring: VecDeque::with_capacity(64),
                subscribers: Vec::new(),
            }),
            audit_sink: RwLock::new(None),
            ui_sink: RwLock::new(Arc::new(NoopUiSink)),
            feature_starter: RwLock::new(None),
        }
    }

    pub fn boot_generation(&self) -> u64 {
        self.boot_generation
    }

    pub fn capability_generation(&self) -> u64 {
        self.capability_generation.load(Ordering::Acquire)
    }

    pub fn stop_generation(&self) -> u64 {
        self.stop_generation.load(Ordering::Acquire)
    }

    pub fn bump_stop_generation(&self) -> u64 {
        self.stop_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn bump_capability_generation(&self) -> u64 {
        self.capability_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Enables live acceptance for THIS launch only (`--enable-live-cli`, D15).
    /// Caps capabilities to what was already allowed in settings at launch and never writes config.
    pub fn enable_for_launch(&self, config: &Config) {
        let preapproved = LiveCapabilities::from_config(config);
        let mut policy = self.policy.lock().unwrap();
        policy.startup_enabled = true;
        policy.override_cleared = false;
        policy.startup_cap = Some(preapproved);
        policy.last_config = Some((config.read(keys::LIVE_CLI_ENABLED), preapproved));
        self.bump_capability_generation();
    }

    /// Called when the user disables live CLI in the UI: immediately overrides `--enable-live-cli`.
    pub fn disable_from_ui(&self, config: &Config) {
        let _ = config.write(keys::LIVE_CLI_ENABLED, false);
        let mut policy = self.policy.lock().unwrap();
        policy.override_cleared = true;
        policy.startup_enabled = false;
        policy.last_config = Some((false, LiveCapabilities::from_config(config)));
        self.bump_capability_generation();
        self.emit_event(LiveEventBody::LiveDisabled {});
    }

    /// Computes effective `(accepted, capabilities, capability_generation)` from live in-memory config.
    pub fn effective_policy(&self, config: &Config) -> (bool, LiveCapabilities, u64) {
        let cfg_enabled = config.read(keys::LIVE_CLI_ENABLED);
        let cfg_caps = LiveCapabilities::from_config(config);
        let mut policy = self.policy.lock().unwrap();
        if let Some((prev_enabled, prev_caps)) = policy.last_config {
            if prev_enabled != cfg_enabled || prev_caps != cfg_caps {
                if prev_enabled && !cfg_enabled {
                    policy.override_cleared = true;
                    policy.startup_enabled = false;
                }
                self.capability_generation.fetch_add(1, Ordering::AcqRel);
            }
        }
        policy.last_config = Some((cfg_enabled, cfg_caps));
        let cap_gen = self.capability_generation.load(Ordering::Acquire);
        if cfg_enabled {
            return (true, cfg_caps, cap_gen);
        }
        if policy.startup_enabled && !policy.override_cleared {
            let capped = policy
                .startup_cap
                .unwrap_or_default()
                .intersect(cfg_caps);
            return (true, capped, cap_gen);
        }
        (false, LiveCapabilities::default(), cap_gen)
    }

    /// Marks that a desktop UI host is attached and must sync editor state before live apply/delete.
    pub fn require_editor_sync(&self) {
        let mut ed = self.editor.write().unwrap();
        ed.synced = false;
        ed.generation = ed.generation.wrapping_add(1);
    }

    /// Pushes the UI editor's current `(open_plan_id, dirty)` state into `Core` (D5).
    pub fn update_editor_state(&self, open_plan_id: Option<u64>, dirty: bool) {
        let mut ed = self.editor.write().unwrap();
        let changed = !ed.synced || ed.open_plan_id != open_plan_id || ed.dirty != dirty;
        ed.open_plan_id = open_plan_id;
        ed.dirty = dirty;
        ed.synced = true;
        if changed {
            ed.generation = ed.generation.wrapping_add(1);
        }
    }

    pub fn editor_snapshot(&self) -> EditorState {
        *self.editor.read().unwrap()
    }

    pub(crate) fn editor_read_guard(&self) -> RwLockReadGuard<'_, EditorState> {
        self.editor
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn lock_voice_mute_commit(&self) -> MutexGuard<'_, ()> {
        self.voice_mute_commit
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_audit_sink(&self, sink: Arc<dyn LiveAuditSink>) {
        *self.audit_sink.write().unwrap() = Some(sink);
    }

    pub fn set_ui_sink(&self, sink: Arc<dyn LiveUiSink>) {
        *self.ui_sink.write().unwrap() = sink;
    }

    pub fn set_feature_starter(&self, starter: Arc<dyn LiveFeatureStarter>) {
        *self.feature_starter.write().unwrap() = Some(starter);
    }

    pub fn record_mute_origin(&self, origin: MuteOrigin, route_id: String, already_muted_bump: bool) {
        let mut track = self.voice_mute.lock().unwrap();
        if !route_id.is_empty() {
            track.route_id = route_id;
        }
        // Never overwrite an existing origin (e.g. User) with a subsequent CLI mute (D9/D12).
        if track.origin == MuteOrigin::None || origin == MuteOrigin::User {
            if track.origin == MuteOrigin::None {
                track.origin = origin;
            }
        }
        if already_muted_bump {
            track.observation_generation = track.observation_generation.wrapping_add(1);
        }
    }

    pub fn record_unmute(&self, route_id: String) {
        let mut track = self.voice_mute.lock().unwrap();
        if !route_id.is_empty() {
            track.route_id = route_id;
        }
        track.origin = MuteOrigin::None;
        track.observation_generation = track.observation_generation.wrapping_add(1);
    }

    pub fn voice_observation(&self, current_route_id: &str) -> (String, MuteOrigin, u64) {
        let mut track = self.voice_mute.lock().unwrap();
        if !current_route_id.is_empty() && track.route_id != current_route_id {
            track.route_id = current_route_id.to_owned();
            track.observation_generation = track.observation_generation.wrapping_add(1);
        }
        let token = format!(
            "{}:{}:{}",
            self.boot_generation, track.route_id, track.observation_generation
        );
        (token, track.origin, track.observation_generation)
    }

    pub fn pending_notice_recoveries(&self) -> Vec<u64> {
        self.voice_mute.lock().unwrap().pending_notice_recovery.clone()
    }

    pub fn subscribe_events(&self) -> std::sync::mpsc::Receiver<LiveEvent> {
        let (tx, rx) = std::sync::mpsc::sync_channel(64);
        self.event_bus
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .subscribers
            .push(tx);
        rx
    }

    pub fn emit_event(&self, body: LiveEventBody) -> LiveEvent {
        let mut bus = self
            .event_bus
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        bus.seq += 1;
        let event = LiveEvent {
            seq: bus.seq,
            boot_generation: self.boot_generation,
            body,
        };
        if bus.ring.len() >= 64 {
            bus.ring.pop_front();
        }
        bus.ring.push_back(event.clone());
        bus.subscribers.retain(|tx| match tx.try_send(event.clone()) {
            Ok(()) | Err(std::sync::mpsc::TrySendError::Full(_)) => true,
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => false,
        });
        event
    }

    pub(crate) fn peek_cli_undo(&self) -> Option<(u64, String)> {
        self.cli_deleted
            .lock()
            .unwrap()
            .as_ref()
            .map(|e| (e.id, e.name.clone()))
    }

    pub(crate) fn store_cli_undo(&self, id: u64, name: String, data: Value) -> String {
        let seq = self.undo_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let token = format!("cli-undo-{}-{id}-{seq}", self.boot_generation);
        *self.cli_deleted.lock().unwrap() = Some(CliDeletedEntry {
            id,
            token: token.clone(),
            name,
            data,
        });
        token
    }

    pub(crate) fn match_cli_undo(&self, token: &str) -> Result<CliDeletedEntry, PlanError> {
        let guard = self.cli_deleted.lock().unwrap();
        let Some(entry) = guard.as_ref() else {
            return Err(PlanError::NotFound);
        };
        if entry.token != token {
            return Err(PlanError::RevisionConflict);
        }
        Ok(entry.clone())
    }

    pub(crate) fn clear_cli_undo_if_token(&self, token: &str) {
        let mut guard = self.cli_deleted.lock().unwrap();
        if guard.as_ref().is_some_and(|e| e.token == token) {
            *guard = None;
        }
    }

    fn audit_sink_for(&self, core: &Core) -> Arc<dyn LiveAuditSink> {
        if let Some(sink) = self.audit_sink.read().unwrap().as_ref() {
            return Arc::clone(sink);
        }
        Arc::new(FileAuditSink::new(&core.config().environment().state_dir))
    }

    fn ui_sink(&self) -> Arc<dyn LiveUiSink> {
        Arc::clone(&self.ui_sink.read().unwrap())
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Computes all Stage 3 capabilities required to start `feature` under the currently applied graph.
fn required_capabilities_for_start(
    project: &Project,
    feature: LiveFeature,
) -> Result<Vec<&'static str>, PlanError> {
    if !project.unresolved.is_empty() {
        return Err(PlanError::UnresolvedNodes);
    }
    let mut needed: Vec<&'static str> = Vec::new();
    match feature {
        LiveFeature::Translation | LiveFeature::Listening | LiveFeature::Ocr => {
            needed.push("startPassive");
        }
        LiveFeature::Mic => {
            needed.push("startMic");
        }
        LiveFeature::Tts => {
            needed.push("startVoiceOut");
        }
        LiveFeature::Rvc => {
            needed.push("startVoiceOut");
            // Check whether the applied graph feeds microphone input into RVC (or default direct mic mode).
            let mic_feeds_rvc = project.graph.nodes.iter().any(|mic| {
                mic.kind == "core.mic"
                    && project.graph.nodes.iter().any(|rvc| {
                        rvc.kind == "core.rvc" && project.graph.is_reachable(&mic.id, &rvc.id)
                    })
            }) || project.id == 0;
            if mic_feeds_rvc {
                needed.push("startMic");
            }
        }
    }
    Ok(needed)
}

fn has_capability(caps: &LiveCapabilities, name: &str) -> bool {
    match name {
        "workflowWrite" => caps.workflow_write,
        "workflowSwitch" => caps.workflow_switch,
        "startPassive" => caps.start_passive,
        "startMic" => caps.start_mic,
        "startVoiceOut" => caps.start_voice_out,
        "voiceMute" => caps.voice_mute,
        "voiceUnmute" => caps.voice_unmute,
        _ => false,
    }
}

/// Allowlisted RPC service operating directly against a running [`Core`].
pub struct LiveService {
    core: Arc<Core>,
}

impl LiveService {
    pub fn new(core: Arc<Core>) -> Self {
        Self { core }
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    fn require_enabled(&self) -> Result<(LiveCapabilities, u64), PlanError> {
        if self.core.shutdown_requested() {
            return Err(PlanError::LiveUnavailable);
        }
        let (enabled, caps, cap_gen) = self.core.live().effective_policy(self.core.config());
        if !enabled {
            return Err(PlanError::LiveDisabled);
        }
        Ok((caps, cap_gen))
    }

    fn require_capability(&self, cap_name: &str) -> Result<u64, PlanError> {
        let (caps, cap_gen) = self.require_enabled()?;
        if !has_capability(&caps, cap_name) {
            return Err(PlanError::CapabilityDenied(cap_name.to_owned()));
        }
        Ok(cap_gen)
    }

    fn current_route_id(&self) -> String {
        self.core
            .voice()
            .map(|v| v.live_route_id())
            .unwrap_or_else(|| "default".into())
    }

    fn current_muted(&self) -> bool {
        self.core.voice().is_some_and(|v| v.muted())
    }

    fn status_payload(&self, caps: LiveCapabilities, cap_gen: u64) -> LiveStatus {
        let active = self.core.active_project();
        let running = self.core.running_workflow();
        let busy_reasons = self.core.live_busy_reasons();
        let editor = self.core.live().editor_snapshot();
        let route_id = self.current_route_id();
        let (obs_token, mute_origin, obs_gen) = self.core.live().voice_observation(&route_id);
        let voice_route = self.core.voice().map(|v| v.live_route_snapshot());
        let file_status = self.core.file_status();
        let active_features = self.core.active_features();
        LiveStatus {
            protocol: LIVE_PROTOCOL_VERSION,
            boot_generation: self.core.live().boot_generation(),
            capability_generation: cap_gen,
            capabilities: caps,
            ui_language: self.core.config().read(keys::UI_LANGUAGE),
            delivery_epoch: self.core.delivery_epoch(),
            can_switch_now: busy_reasons.is_empty(),
            busy_reasons,
            active_workflow: active.map(|p| WorkflowRef {
                id: p.id,
                revision: p.revision,
                name: p.name,
            }),
            running_workflow: running.map(|p| WorkflowRef {
                id: p.id,
                revision: p.revision,
                name: p.name,
            }),
            features: LiveActiveFeatures {
                translation: active_features[0],
                mic: active_features[1],
                listening: active_features[2],
                ocr: active_features[3],
                tts: active_features[4],
                rvc: active_features[5],
            },
            feature_readiness: self.core.feature_readiness_typed(),
            saving_files: self.core.saving_files(),
            finalizing_files: !file_status.finalizing.is_empty(),
            stopping_files: file_status.stopping,
            talk_ai_active: self.core.talk_ai_active(),
            recording_phrase: self.core.recording_phrase(),
            editor,
            voice: LiveVoiceStatus {
                muted: self.current_muted(),
                mute_origin,
                route_id,
                observation_generation: obs_gen,
                observation_token: obs_token,
                route: voice_route,
            },
            cli_undo: self
                .core
                .live()
                .peek_cli_undo()
                .map(|(id, name)| CliUndoRef { id, name }),
        }
    }

    fn plans_summary(&self) -> Vec<Summary> {
        let mut rows = Vec::new();
        let default = self.core.default_project();
        rows.push(Summary {
            id: 0,
            name: Some("default".into()),
            revision: Some(0),
            schema: Some(3),
            broken: false,
            unresolved: false,
        });
        let (projects, broken, _) = self.core.workflow_library();
        for p in projects {
            rows.push(Summary {
                id: p.id,
                name: Some(p.name),
                revision: Some(p.revision),
                schema: Some(3),
                broken: false,
                unresolved: !p.unresolved.is_empty(),
            });
        }
        for id in broken {
            rows.push(Summary {
                id,
                name: None,
                revision: None,
                schema: None,
                broken: true,
                unresolved: false,
            });
        }
        let _ = default;
        rows
    }

    fn execute_workflow_write(
        &self,
        library: &Library<'_>,
        request: FileRequest,
        expected_rev: Option<u64>,
        dry_run: bool,
        make_event: impl FnOnce(u64, u64) -> LiveEventBody,
        explicit_id: Option<u64>,
    ) -> Result<LiveResponse, PlanError> {
        let _workflow_op = self.core.lock_workflow_op();
        let start_cap = self.require_capability("workflowWrite")?;
        let recheck = || {
            let (_, now_gen) = self.require_enabled()?;
            let _ = self.require_capability("workflowWrite")?;
            if now_gen != start_cap {
                return Err(PlanError::CapabilityDenied("workflowWrite".into()));
            }
            Ok(())
        };
        let res = match request {
            FileRequest::SavePlan { id: 0, name } => {
                if expected_rev.is_some_and(|r| r != 0) {
                    return Err(PlanError::RevisionConflict);
                }
                let default = self.core.default_project();
                library.save_duplicate_checked(default, name, dry_run, recheck)?
            }
            other => library.execute_checked(other, expected_rev, dry_run, recheck)?,
        };
        let (response, committed_meta) = match res {
            FileResponse::WorkflowWrite(write) => {
                let meta = (!write.dry_run).then_some((write.document.project_id, write.document.revision));
                (LiveResponse::WorkflowWrite(write), meta)
            }
            _ => return Err(PlanError::Io),
        };
        if !dry_run
            && let Some((doc_id, revision)) = committed_meta
        {
            self.core.live().ui_sink().notify(LiveUiEvent::WorkflowsChanged);
            let id = explicit_id.unwrap_or(doc_id);
            self.core.live().emit_event(make_event(id, revision));
        }
        Ok(response)
    }

    /// Executes one allowlisted [`LiveRequest`].
    pub fn handle(&self, req: LiveRequest) -> Result<LiveResponse, PlanError> {
        let (caps, cap_gen) = self.require_enabled()?;
        let state_dir = self.core.config().environment().state_dir.clone();
        let library = Library { directory: &state_dir };
        match req {
            // ---------------- Stage 1 ----------------
            LiveRequest::Status => Ok(LiveResponse::Status(self.status_payload(caps, cap_gen))),
            LiveRequest::ListPlans => Ok(LiveResponse::Plans(self.plans_summary())),
            LiveRequest::GetPlan { id } => {
                if id == 0 {
                    let p = self.core.default_project();
                    let doc = p.encode_document();
                    return Ok(LiveResponse::Plan(PlanDocumentResponse {
                        project_id: 0,
                        revision: p.revision,
                        name: "default".into(),
                        schema: Some(doc.schema),
                        unresolved: false,
                        provider_matches: Some(true),
                        document: Some(StoredWorkflowDocument::Schema3(doc)),
                    }));
                }
                match library.execute(FileRequest::GetPlan(id), None, false)? {
                    FileResponse::Plan(plan) => Ok(LiveResponse::Plan(plan)),
                    _ => Err(PlanError::Io),
                }
            }
            LiveRequest::GetGraph { id, with_ports } => {
                if id == 0 {
                    return Ok(LiveResponse::Graph(
                        self.core.default_project().schema3_graph_document(with_ports),
                    ));
                }
                match library.execute(FileRequest::GetGraph { id, with_ports }, None, false)? {
                    FileResponse::Graph(graph) => Ok(LiveResponse::Graph(graph)),
                    _ => Err(PlanError::Io),
                }
            }
            LiveRequest::ValidatePlan { id } => {
                if id == 0 {
                    self.core
                        .default_project()
                        .graph
                        .validate()
                        .map_err(|_| PlanError::ValidationFailed(vec!["invalid default plan".into()]))?;
                    return Ok(LiveResponse::Valid(ValidResponse { valid: true }));
                }
                match library.execute(FileRequest::ValidatePlan(id), None, false)? {
                    FileResponse::Valid(valid) => Ok(LiveResponse::Valid(valid)),
                    _ => Err(PlanError::Io),
                }
            }
            LiveRequest::ValidateDocument { bytes, graph } => {
                match library.execute(FileRequest::ValidateDocument { bytes, graph }, None, false)? {
                    FileResponse::Valid(valid) => Ok(LiveResponse::Valid(valid)),
                    _ => Err(PlanError::Io),
                }
            }

            // ---------------- Stage 2 ----------------
            LiveRequest::MutateGraph {
                id,
                ops,
                expected_rev,
                dry_run,
            } => self.execute_workflow_write(
                &library,
                FileRequest::MutateGraph { id, ops },
                expected_rev,
                dry_run,
                |id, revision| LiveEventBody::WorkflowSaved { id, revision },
                Some(id),
            ),
            LiveRequest::SavePlan {
                id,
                name,
                expected_rev,
                dry_run,
            } => self.execute_workflow_write(
                &library,
                FileRequest::SavePlan { id, name },
                expected_rev,
                dry_run,
                |id, revision| LiveEventBody::WorkflowCreated { id, revision },
                None,
            ),
            LiveRequest::ExportPreset { id, expected_rev } => {
                if id == 0 {
                    if expected_rev.is_some_and(|r| r != 0) {
                        return Err(PlanError::RevisionConflict);
                    }
                    return Ok(LiveResponse::Preset(self.core.default_project().share_document()));
                }
                match library.execute(FileRequest::ExportPreset(id), expected_rev, false)? {
                    FileResponse::Preset(preset) => Ok(LiveResponse::Preset(preset)),
                    _ => Err(PlanError::Io),
                }
            }
            LiveRequest::ImportPreset { bytes, name, dry_run } => self.execute_workflow_write(
                &library,
                FileRequest::ImportPreset { bytes, name },
                None,
                dry_run,
                |id, revision| LiveEventBody::WorkflowImported { id, revision },
                None,
            ),
            LiveRequest::DeleteWorkflow {
                id,
                expected_rev,
                confirm_name,
                dry_run,
            } => {
                self.require_capability("workflowWrite")?;
                let result = self
                    .core
                    .delete_workflow_from_cli(id, expected_rev, &confirm_name, dry_run)?;
                if !dry_run {
                    self.core.live().ui_sink().notify(LiveUiEvent::WorkflowsChanged);
                    self.core
                        .live()
                        .emit_event(LiveEventBody::WorkflowDeleted { id });
                }
                Ok(LiveResponse::DeleteWorkflow(result))
            }
            LiveRequest::UndoDeleteWorkflow { token } => {
                self.require_capability("workflowWrite")?;
                let restored = self.core.undo_delete_workflow_from_cli(&token)?;
                self.core.live().ui_sink().notify(LiveUiEvent::WorkflowsChanged);
                self.core.live().emit_event(LiveEventBody::WorkflowRestored {
                    id: restored.id,
                    revision: restored.revision,
                });
                Ok(LiveResponse::UndoDeleteWorkflow(UndoDeleteWorkflowResponse {
                    restored: true,
                    id: restored.id,
                    revision: restored.revision,
                    name: restored.name,
                }))
            }
            LiveRequest::ReorderWorkflows { ids, expected_order } => {
                self.require_capability("workflowWrite")?;
                let order = self
                    .core
                    .reorder_workflows_from_cli(&ids, &expected_order)?;
                self.core.live().ui_sink().notify(LiveUiEvent::WorkflowsChanged);
                self.core
                    .live()
                    .emit_event(LiveEventBody::WorkflowsReordered { order: order.clone() });
                Ok(LiveResponse::ReorderWorkflows(ReorderWorkflowsResponse { order }))
            }
            LiveRequest::ApplyWorkflow { id, expected_rev } => {
                let _start_cap = self.require_capability("workflowSwitch")?;
                let applied = self.core.activate_workflow_if_idle(id, expected_rev)?;
                self.core.live().ui_sink().notify(LiveUiEvent::WorkflowApplied {
                    id: applied.id,
                    revision: applied.revision,
                });
                self.core.live().emit_event(LiveEventBody::WorkflowApplied {
                    id: applied.id,
                    revision: applied.revision,
                    name: applied.name.clone(),
                });
                Ok(LiveResponse::ApplyWorkflow(ApplyWorkflowResponse {
                    applied: true,
                    id: applied.id,
                    revision: applied.revision,
                    name: applied.name,
                    delivery_epoch: self.core.delivery_epoch(),
                }))
            }

            // ---------------- Stage 3 ----------------
            LiveRequest::StartFeature { feature } => {
                self.handle_start_feature(feature).map(LiveResponse::StartFeature)
            }
            LiveRequest::MuteVoice => self.handle_mute_voice().map(LiveResponse::MuteVoice),
            LiveRequest::UnmuteVoice { expected_observation } => self
                .handle_unmute_voice(&expected_observation)
                .map(LiveResponse::UnmuteVoice),
        }
    }

    fn handle_start_feature(&self, feature: LiveFeature) -> Result<StartFeatureResponse, PlanError> {
        let (caps, start_cap_gen) = self.require_enabled()?;
        let applied = self
            .core
            .active_project()
            .unwrap_or_else(|| self.core.default_project());
        let needed = required_capabilities_for_start(&applied, feature)?;
        for cap in &needed {
            if !has_capability(&caps, cap) {
                return Err(PlanError::CapabilityDenied((*cap).to_owned()));
            }
        }

        // Already running: return uniform D2 object with changed=false without restarting.
        if self.core.active_features()[feature.active_index()] {
            return Ok(StartFeatureResponse {
                feature,
                active: true,
                changed: false,
            });
        }

        // Prevent Voice::start_direct from preempting user audition or phrase recording (D1).
        if feature == LiveFeature::Rvc
            && (self.core.recording_phrase()
                || self.core.voice().is_some_and(|v| v.audition_active()))
        {
            return Err(PlanError::WorkflowBusy(vec!["audition_or_recording".into()]));
        }

        let start_stop_gen = self.core.live().stop_generation();
        let applied_id = applied.id;
        let applied_rev = applied.revision;

        // Re-verify before calling starter.
        let starter = self
            .core
            .live()
            .feature_starter
            .read()
            .unwrap()
            .clone()
            .ok_or(PlanError::LiveUnavailable)?;

        // Check races right before dispatch.
        if self.core.live().stop_generation() != start_stop_gen {
            return Err(PlanError::WorkflowBusy(vec!["user_stopped".into()]));
        }
        let (caps_now, cap_gen_now) = self.require_enabled()?;
        if cap_gen_now != start_cap_gen || needed.iter().any(|c| !has_capability(&caps_now, c)) {
            return Err(PlanError::CapabilityDenied(
                needed.first().copied().unwrap_or("start").to_owned(),
            ));
        }

        starter.start(&self.core, feature)?;

        // Re-check stop generation, capability generation, and applied workflow after start returns.
        if self.core.live().stop_generation() != start_stop_gen {
            return Err(PlanError::WorkflowBusy(vec!["user_stopped".into()]));
        }
        let current_applied = self
            .core
            .active_project()
            .unwrap_or_else(|| self.core.default_project());
        if current_applied.id != applied_id || current_applied.revision != applied_rev {
            return Err(PlanError::RevisionConflict);
        }
        let (caps_after, cap_gen_after) = self.require_enabled()?;
        if cap_gen_after != start_cap_gen || needed.iter().any(|c| !has_capability(&caps_after, c)) {
            return Err(PlanError::CapabilityDenied(
                needed.first().copied().unwrap_or("start").to_owned(),
            ));
        }

        self.core.step_with(
            "live_cli_feature_started",
            &json!({"feature": feature.as_str(), "outcome": "started"}),
        );
        self.core
            .live()
            .ui_sink()
            .notify(LiveUiEvent::FeatureStarted { feature });
        self.core
            .live()
            .emit_event(LiveEventBody::FeatureStarted { feature });
        Ok(StartFeatureResponse {
            feature,
            active: true,
            changed: true,
        })
    }

    fn handle_mute_voice(&self) -> Result<MuteVoiceResponse, PlanError> {
        self.require_capability("voiceMute")?;
        let voice = self.core.voice().ok_or(PlanError::LiveUnavailable)?;
        let (route_id, was_muted, route_status, obs_token, origin, obs_gen) = {
            let _commit = self.core.live().lock_voice_mute_commit();
            let route_id = voice.live_route_id();
            let was_muted = voice.muted();
            let route_status = if was_muted {
                // Preserve first mute origin (e.g., User), while advancing observation generation so
                // stale unmute tokens are rejected (D9 & D12).
                self.core
                    .live()
                    .record_mute_origin(MuteOrigin::Cli, route_id.clone(), true);
                voice.live_route_snapshot()
            } else {
                let status = voice.mute_output_only().map_err(|_| PlanError::Io)?;
                self.core
                    .live()
                    .record_mute_origin(MuteOrigin::Cli, route_id.clone(), true);
                status
            };
            let (obs_token, origin, obs_gen) = self.core.live().voice_observation(&route_id);
            (route_id, was_muted, route_status, obs_token, origin, obs_gen)
        };
        self.core.step_with(
            "live_cli_voice_mute",
            &json!({"routeId": route_id, "unchanged": was_muted, "origin": origin.as_str()}),
        );
        if !was_muted {
            self.core.live().ui_sink().notify(LiveUiEvent::VoiceMutedByCli);
        }
        self.core.live().emit_event(LiveEventBody::VoiceMuted {
            origin,
            observation_token: obs_token.clone(),
        });
        Ok(MuteVoiceResponse {
            muted: true,
            changed: !was_muted,
            mute_origin: origin,
            route_id,
            observation_generation: obs_gen,
            observation_token: obs_token,
            route: route_status,
        })
    }

    fn handle_unmute_voice(&self, expected_observation: &str) -> Result<UnmuteVoiceResponse, PlanError> {
        let start_cap_gen = self.require_capability("voiceUnmute")?;
        let voice = self.core.voice().ok_or(PlanError::LiveUnavailable)?;
        let route_id = voice.live_route_id();
        let route_status = voice.live_route_snapshot();
        if route_status.closed
            || route_status.preparing
            || route_status.pending
            || route_status.error.is_some()
        {
            return Err(PlanError::WorkflowBusy(vec!["voice_route_transitioning".into()]));
        }

        let (current_obs, prev_origin, obs_gen) = self.core.live().voice_observation(&route_id);
        if expected_observation != current_obs {
            return Err(PlanError::RevisionConflict);
        }
        if !voice.muted() {
            return Ok(UnmuteVoiceResponse {
                unmuted: true,
                committed: false,
                changed: false,
                request_id: None,
                previous_mute_origin: prev_origin,
                route_id,
                observation_generation: obs_gen,
                observation_token: current_obs,
                route: route_status,
                recording_errors: Vec::new(),
            });
        }

        let request_id = self.core.live().audit_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let audit_sink = self.core.live().audit_sink_for(&self.core);
        let ui_sink = self.core.live().ui_sink();

        // Step 1: Mandatory pre-unmute audit write (no voice lock held). Failure keeps output muted.
        let pending_record = LiveAuditRecord {
            timestamp_ms: now_ms(),
            request_id,
            phase: "pending".into(),
            actor: "cli".into(),
            action: "voice_unmute".into(),
            previous_mute_origin: prev_origin,
            route_id: route_id.clone(),
            outcome: "pending".into(),
            reason: None,
        };
        if let Err(err) = audit_sink.write(&pending_record) {
            self.core.step_with(
                "live_cli_voice_unmute_audit_failed",
                &json!({"requestId": request_id, "reason": err}),
            );
            return Err(PlanError::Io);
        }

        // Step 2: Mandatory UI notice registration (no voice lock held). Failure keeps output muted.
        if let Err(err) = ui_sink.register_unmute_notice(request_id, prev_origin) {
            let _ = audit_sink.write(&LiveAuditRecord {
                timestamp_ms: now_ms(),
                phase: "aborted".into(),
                outcome: "aborted".into(),
                reason: Some(format!("notice_registration_failed: {err}")),
                ..pending_record
            });
            return Err(PlanError::Io);
        }

        let abort_unmute = |phase: &str, reason: &str| {
            ui_sink.cancel_unmute_notice(request_id, reason);
            let _ = audit_sink.write(&LiveAuditRecord {
                timestamp_ms: now_ms(),
                phase: phase.into(),
                outcome: phase.into(),
                reason: Some(reason.into()),
                ..pending_record.clone()
            });
        };

        // Step 3 & 4: Under `voice_mute_commit`, re-verify capability, route, observation token,
        // and submit `resume_output_only()` atomically so a concurrent user mute cannot be
        // overwritten by a stale CLI unmute.
        let (route_id_now, target_gen) = {
            let _commit = self.core.live().lock_voice_mute_commit();
            let recheck_cap = match self.require_capability("voiceUnmute") {
                Ok(cap_gen) if cap_gen == start_cap_gen => Ok(()),
                _ => Err(PlanError::CapabilityDenied("voiceUnmute".into())),
            };
            if let Err(err) = recheck_cap {
                drop(_commit);
                abort_unmute("refused", "capability_revoked");
                return Err(err);
            }

            let route_id_now = voice.live_route_id();
            let (obs_now, _, _) = self.core.live().voice_observation(&route_id_now);
            if route_id_now != route_id || obs_now != expected_observation {
                drop(_commit);
                abort_unmute("refused", "observation_changed");
                return Err(PlanError::RevisionConflict);
            }

            match voice.resume_output_only() {
                Ok((route_gen, _)) => (route_id_now, route_gen),
                Err(code) => {
                    drop(_commit);
                    abort_unmute("failed", &code);
                    return Err(PlanError::WorkflowBusy(vec![code]));
                }
            }
        };

        // Wait for the VoiceRoute worker to confirm the resume at `target_gen` before clearing
        // mute origin or reporting `unmuted: true`.
        let confirm_deadline = Instant::now() + Duration::from_secs(3);
        let after_route = loop {
            let snap = voice.live_route_snapshot();
            if snap.generation > target_gen {
                abort_unmute("failed", "superseded_by_mute");
                return Err(PlanError::RevisionConflict);
            }
            if snap.generation == target_gen && !snap.pending && !snap.preparing {
                if snap.closed || snap.error.is_some() || snap.observed_muted != Some(false) {
                    let reason = snap
                        .error
                        .as_deref()
                        .unwrap_or("voice_route_unmute_failed")
                        .to_owned();
                    abort_unmute("failed", &reason);
                    return Err(PlanError::WorkflowBusy(vec![reason]));
                }
                break snap;
            }
            if Instant::now() >= confirm_deadline {
                abort_unmute("failed", "unmute_confirm_timeout");
                return Err(PlanError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(10));
        };

        let (new_obs, new_obs_gen) = {
            let _commit = self.core.live().lock_voice_mute_commit();
            let snap_now = voice.live_route_snapshot();
            if snap_now.generation != target_gen || snap_now.observed_muted != Some(false) {
                drop(_commit);
                abort_unmute("failed", "superseded_by_mute");
                return Err(PlanError::RevisionConflict);
            }
            self.core.live().record_unmute(route_id_now.clone());
            let (obs, _, obs_gen) = self.core.live().voice_observation(&route_id_now);
            (obs, obs_gen)
        };

        // Step 5: Post-commit audit outcome & notice update.
        // If either fails after output already unmuted, DO NOT re-execute unmute; report both
        // committed state and recording failure, and queue notice recovery.
        let mut recording_errors: Vec<String> = Vec::new();
        if let Err(err) = audit_sink.write(&LiveAuditRecord {
            timestamp_ms: now_ms(),
            phase: "committed".into(),
            outcome: "unmuted".into(),
            reason: None,
            ..pending_record
        }) {
            recording_errors.push(format!("audit_finalize_failed: {err}"));
        }
        if let Err(err) = ui_sink.commit_unmute_notice(request_id, prev_origin) {
            recording_errors.push(format!("notice_update_failed: {err}"));
            self.core
                .live()
                .voice_mute
                .lock()
                .unwrap()
                .pending_notice_recovery
                .push(request_id);
        }

        self.core.step_with(
            "live_cli_voice_unmute",
            &json!({
                "requestId": request_id,
                "previousMuteOrigin": prev_origin.as_str(),
                "routeId": route_id_now,
                "outcome": "unmuted",
                "recordingErrors": recording_errors,
            }),
        );
        self.core.live().emit_event(LiveEventBody::VoiceUnmuted {
            request_id,
            previous_mute_origin: prev_origin,
            observation_token: new_obs.clone(),
        });

        Ok(UnmuteVoiceResponse {
            unmuted: true,
            committed: true,
            changed: true,
            request_id: Some(request_id),
            previous_mute_origin: prev_origin,
            route_id: route_id_now,
            observation_generation: new_obs_gen,
            observation_token: new_obs,
            route: after_route,
            recording_errors,
        })
    }
}

impl Core {
    /// Mutes voice output only on behalf of the user (for example, from the persistent live-unmute
    /// banner's one-click Re-mute button) and records `MuteOrigin::User`.
    pub fn live_remute_output_as_user(&self) -> bool {
        let Some(voice) = self.voice() else {
            return false;
        };
        let _commit = self.live().lock_voice_mute_commit();
        let route_id = voice.live_route_id();
        let _ = voice.mute_output_only();
        self.live()
            .record_mute_origin(MuteOrigin::User, route_id, true);
        true
    }

    /// Returns whether voice output is currently muted.
    pub fn live_voice_muted(&self) -> bool {
        self.voice().is_some_and(|v| v.muted())
    }
}
