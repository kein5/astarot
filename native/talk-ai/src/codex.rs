//! Protocol client and transport boundary for `codex app-server` over NDJSON JSON-RPC 2.0
//! (Issue #3038, ADR-043).
//!
//! This module fixes the wire contract between ASTAROT and a local `codex app-server`:
//! - Transport abstraction ([`CodexTransport`]) with an ASTAROT-owned stdio child transport
//!   ([`StdioChildTransport`]) so a shared-daemon transport can be added later without changing
//!   protocol or task logic.
//! - Environment allowlisting ([`filter_env`]) that strips pay-per-token API keys such as
//!   `OPENAI_API_KEY` so Codex always uses its own official subscription auth route.
//! - Safety invariants encoded in types:
//!   - [`PermissionProfile`] exposes only Level 0 (`read-only`) and Level 1 (`workspace-write`
//!     for one root, `approvalPolicy: "untrusted"`), both with `networkAccess: false`.
//!   - Every `thread/start` and `turn/start` pins `approvalsReviewer` to `"user"`.
//!   - [`SingleUseDecision`] exposes only `"accept"`, `"decline"`, and `"cancel"` (never
//!     session-wide or policy-amendment approvals).
//!
//! Diagnostics and errors never include conversation text, command arguments, or credentials.

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub mod connection;
pub mod speech;
pub mod task;

/// Checks whether a host environment variable name is permitted for a child `codex app-server`.
///
/// Explicitly excludes pay-per-token API keys (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`,
/// `GEMINI_API_KEY`, `DEEPL_API_KEY`, etc.), AppImage library overrides (`LD_LIBRARY_PATH`),
/// and ASTAROT internal variables while preserving system paths, proxy settings, and Codex's
/// own local login state directories (`HOME`, `XDG_*`, `CODEX_HOME`).
fn is_allowed_env_key(key: &str) -> bool {
    let shared = [
        "CODEX_HOME",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "NO_PROXY",
    ];
    if shared.iter().any(|entry| entry.eq_ignore_ascii_case(key)) {
        return true;
    }

    #[cfg(windows)]
    {
        let upper = key.to_ascii_uppercase();
        matches!(
            upper.as_str(),
            "PATH"
                | "PATHEXT"
                | "SYSTEMROOT"
                | "COMSPEC"
                | "USERPROFILE"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "TEMP"
                | "TMP"
                | "HOMEDRIVE"
                | "HOMEPATH"
        )
    }

    #[cfg(not(windows))]
    {
        matches!(
            key,
            "PATH"
                | "HOME"
                | "USER"
                | "LOGNAME"
                | "LANG"
                | "LC_ALL"
                | "LC_CTYPE"
                | "TMPDIR"
                | "XDG_CONFIG_HOME"
                | "XDG_CACHE_HOME"
                | "XDG_DATA_HOME"
                | "XDG_STATE_HOME"
                | "XDG_RUNTIME_DIR"
                | "DBUS_SESSION_BUS_ADDRESS"
        )
    }
}

/// Filters OS environment pairs to the minimal allowlist without panicking on non-Unicode values.
///
/// Under a Linux AppImage, `APPIMAGE_HOST_PATH` replaces the AppImage-prefixed `PATH` when present
/// so the child resolves host binaries rather than bundled GUI paths.
pub fn filter_env_os<I>(vars: I) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let mut host_path: Option<OsString> = None;
    let mut kept: Vec<(OsString, OsString)> = Vec::new();
    for (key, value) in vars {
        let Some(key_str) = key.to_str() else {
            continue;
        };
        if key_str == "APPIMAGE_HOST_PATH" && !value.is_empty() {
            host_path = Some(value);
            continue;
        }
        if is_allowed_env_key(key_str) {
            kept.push((key, value));
        }
    }
    if let Some(path) = host_path {
        if let Some((_, existing)) = kept.iter_mut().find(|(k, _)| k.as_os_str() == OsStr::new("PATH")) {
            *existing = path;
        } else {
            kept.push((OsString::from("PATH"), path));
        }
    }
    kept
}

/// Filters UTF-8 `(key, value)` environment pairs to the minimal allowlist.
pub fn filter_env<I>(vars: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    filter_env_os(vars.into_iter().map(|(k, v)| (OsString::from(k), OsString::from(v))))
        .into_iter()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// JSON-RPC 2.0 request identifier (integer or string per `RequestId.ts`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RequestId {
    Number(i64),
    String(String),
}

impl RequestId {
    fn to_json(&self) -> Value {
        match self {
            RequestId::Number(n) => json!(n),
            RequestId::String(s) => json!(s),
        }
    }

    fn from_json(value: &Value) -> Option<Self> {
        if let Some(n) = value.as_i64() {
            Some(RequestId::Number(n))
        } else if let Some(u) = value.as_u64().and_then(|u| i64::try_from(u).ok()) {
            Some(RequestId::Number(u))
        } else {
            value.as_str().map(|s| RequestId::String(s.to_owned()))
        }
    }
}

/// Permission profile exposed by ASTAROT (ADR-043).
///
/// Full-access (`danger-full-access`) and auto-approve (`approvalPolicy: "never"`) are
/// intentionally unrepresentable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionProfile {
    /// Level 0 (default): read-only sandbox, network disabled, `on-request` approvals.
    ReadOnly,
    /// Level 1 (explicit opt-in): single writable root, network disabled, `untrusted` approvals.
    WorkspaceWrite { writable_root: String },
}

impl PermissionProfile {
    pub fn sandbox_mode(&self) -> &'static str {
        match self {
            PermissionProfile::ReadOnly => "read-only",
            PermissionProfile::WorkspaceWrite { .. } => "workspace-write",
        }
    }

    pub fn approval_policy(&self) -> &'static str {
        match self {
            PermissionProfile::ReadOnly => "on-request",
            PermissionProfile::WorkspaceWrite { .. } => "untrusted",
        }
    }

    pub fn sandbox_policy_json(&self) -> Value {
        match self {
            PermissionProfile::ReadOnly => json!({
                "type": "readOnly",
                "networkAccess": false,
            }),
            PermissionProfile::WorkspaceWrite { writable_root } => json!({
                "type": "workspaceWrite",
                "writableRoots": [writable_root],
                "networkAccess": false,
                "excludeTmpdirEnvVar": false,
                "excludeSlashTmp": false,
            }),
        }
    }
}

/// Single-use approval decision sent back to `codex app-server` (ADR-043).
///
/// Session-wide grants (`acceptForSession`) and policy amendments are intentionally excluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SingleUseDecision {
    Accept,
    Decline,
    Cancel,
}

impl SingleUseDecision {
    pub fn as_wire(self) -> &'static str {
        match self {
            SingleUseDecision::Accept => "accept",
            SingleUseDecision::Decline => "decline",
            SingleUseDecision::Cancel => "cancel",
        }
    }
}

/// Input item attached to a `turn/start` or `turn/steer` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnInput {
    Text(String),
    LocalImage { path: String },
}

impl TurnInput {
    fn to_json(&self) -> Value {
        match self {
            TurnInput::Text(text) => json!({
                "type": "text",
                "text": text,
                "text_elements": [],
            }),
            TurnInput::LocalImage { path } => json!({
                "type": "localImage",
                "path": path,
            }),
        }
    }
}

/// Parameters for `thread/start`. `approvalsReviewer` is always pinned to `"user"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadStartConfig {
    pub cwd: String,
    pub profile: PermissionProfile,
    pub model: Option<String>,
    pub developer_instructions: Option<String>,
}

/// Result of `initialize`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitializeInfo {
    pub user_agent: String,
    pub codex_home: Option<String>,
    pub platform_family: Option<String>,
    pub platform_os: Option<String>,
}

/// Account type reported by `account/read`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountKind {
    ChatGpt { plan_type: Option<String> },
    ApiKey,
    Missing,
    Other(String),
}

/// Billing check disposition derived from `account/read` (ADR-043, decision ★7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillingDisposition {
    SubscriptionAllowed,
    ApiKeyRejected,
    AuthRequired,
    UnsupportedAccount,
}

/// Result of `account/read`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountStatus {
    pub account: AccountKind,
    pub requires_openai_auth: bool,
}

impl AccountStatus {
    /// Classifies whether the reported account may start a Codex Talk AI session.
    ///
    /// Only `chatgpt` subscription accounts are allowed by default; `apiKey` is rejected to
    /// prevent unintended pay-per-token billing.
    pub fn billing_disposition(&self) -> BillingDisposition {
        match &self.account {
            AccountKind::ChatGpt { .. } => BillingDisposition::SubscriptionAllowed,
            AccountKind::ApiKey => BillingDisposition::ApiKeyRejected,
            AccountKind::Missing => BillingDisposition::AuthRequired,
            AccountKind::Other(_) => BillingDisposition::UnsupportedAccount,
        }
    }
}

/// Quota snapshot reported by `account/rateLimits/read` or `account/rateLimits/updated`.
#[derive(Clone, Debug, PartialEq)]
pub struct RateLimitsStatus {
    /// Backend permission for ordinary included usage (`None` means unavailable; callers must not
    /// infer recovery from percentages or reset timestamps).
    pub ordinary_usage_allowed: Option<bool>,
    pub rate_limit_reached_type: Option<String>,
    pub spend_control_reached: Option<bool>,
    pub primary_used_percent: Option<f64>,
    pub primary_resets_at: Option<i64>,
}

impl RateLimitsStatus {
    /// True when the snapshot explicitly indicates usage is blocked.
    pub fn is_blocked(&self) -> bool {
        self.ordinary_usage_allowed == Some(false)
            || self.rate_limit_reached_type.is_some()
            || self.spend_control_reached == Some(true)
    }
}

/// Metadata returned by `thread/start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    pub thread_id: String,
    pub approvals_reviewer: Option<String>,
    pub approval_policy: Option<String>,
}

/// Metadata returned by `turn/start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnInfo {
    pub turn_id: String,
    pub status: TurnStatus,
}

/// Outcome of `turn/steer`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SteerResult {
    Steered { turn_id: String },
    NotSteerable,
}

/// Turn completion / lifecycle status (`TurnStatus.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnStatus {
    InProgress,
    Completed,
    Interrupted,
    Failed,
}

impl TurnStatus {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "inProgress" => Some(TurnStatus::InProgress),
            "completed" => Some(TurnStatus::Completed),
            "interrupted" => Some(TurnStatus::Interrupted),
            "failed" => Some(TurnStatus::Failed),
            _ => None,
        }
    }
}

/// Structured error classification from `TurnError.codexErrorInfo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodexErrorKind {
    ContextWindowExceeded,
    UsageLimitExceeded,
    RateLimitExceeded,
    SessionBudgetExceeded,
    Unauthorized,
    SandboxError,
    ActiveTurnNotSteerable,
    HttpConnectionFailed,
    Other(String),
}

impl CodexErrorKind {
    fn from_json(value: &Value) -> Self {
        if let Some(s) = value.as_str() {
            return match s {
                "contextWindowExceeded" => CodexErrorKind::ContextWindowExceeded,
                "usageLimitExceeded" => CodexErrorKind::UsageLimitExceeded,
                "rateLimitExceeded" => CodexErrorKind::RateLimitExceeded,
                "sessionBudgetExceeded" => CodexErrorKind::SessionBudgetExceeded,
                "unauthorized" => CodexErrorKind::Unauthorized,
                "sandboxError" => CodexErrorKind::SandboxError,
                other => CodexErrorKind::Other(other.to_owned()),
            };
        }
        if let Some(obj) = value.as_object() {
            if obj.contains_key("activeTurnNotSteerable") {
                return CodexErrorKind::ActiveTurnNotSteerable;
            }
            if obj.contains_key("httpConnectionFailed")
                || obj.contains_key("responseStreamConnectionFailed")
                || obj.contains_key("responseStreamDisconnected")
            {
                return CodexErrorKind::HttpConnectionFailed;
            }
            if let Some(key) = obj.keys().next() {
                return CodexErrorKind::Other(key.clone());
            }
        }
        CodexErrorKind::Other("unknown".to_owned())
    }

    pub fn is_quota_or_rate_limit(&self) -> bool {
        matches!(
            self,
            CodexErrorKind::UsageLimitExceeded
                | CodexErrorKind::RateLimitExceeded
                | CodexErrorKind::SessionBudgetExceeded
        )
    }
}

/// Error attached to a failed turn or `error` notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnErrorInfo {
    pub kind: CodexErrorKind,
    pub message: String,
}

/// Plan step from `turn/plan/updated`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub step: String,
    pub status: String,
}

/// Thread runtime status from `thread/status/changed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadStatus {
    NotLoaded,
    Idle,
    SystemError,
    Active {
        waiting_on_approval: bool,
        waiting_on_user_input: bool,
    },
}

/// Server-initiated command execution approval request (`item/commandExecution/requestApproval`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandApprovalRequest {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub kind: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
}

/// Server-initiated file change approval request (`item/fileChange/requestApproval`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChangeApprovalRequest {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub reason: Option<String>,
    pub grant_root: Option<String>,
}

/// Server-initiated additional permissions approval request (`item/permissions/requestApproval`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionsApprovalRequest {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub cwd: Option<String>,
    pub reason: Option<String>,
}

/// One question inside `item/tool/requestUserInput`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserInputQuestion {
    pub id: String,
    pub header: String,
    pub question: String,
    pub is_other: bool,
    pub is_secret: bool,
    pub option_labels: Vec<String>,
}

/// Server-initiated user input request (`item/tool/requestUserInput`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserInputRequest {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub is_blocking: bool,
    pub questions: Vec<UserInputQuestion>,
}

/// Server-initiated MCP elicitation request (`mcpServer/elicitation/request`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpElicitationRequest {
    pub thread_id: String,
    pub turn_id: Option<String>,
    pub server_name: String,
    pub mode: Option<String>,
    pub message: Option<String>,
}

/// Bidirectional request initiated by `codex app-server`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerRequest {
    CommandExecutionApproval {
        id: RequestId,
        params: CommandApprovalRequest,
    },
    FileChangeApproval {
        id: RequestId,
        params: FileChangeApprovalRequest,
    },
    PermissionsApproval {
        id: RequestId,
        params: PermissionsApprovalRequest,
    },
    UserInput {
        id: RequestId,
        params: UserInputRequest,
    },
    McpElicitation {
        id: RequestId,
        params: McpElicitationRequest,
    },
    Unknown {
        id: RequestId,
        method: String,
    },
}

/// Notification pushed by `codex app-server`.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerNotification {
    TurnStarted {
        thread_id: String,
        turn_id: String,
    },
    TurnPlanUpdated {
        thread_id: String,
        turn_id: String,
        explanation: Option<String>,
        plan: Vec<PlanStep>,
    },
    ItemStarted {
        thread_id: String,
        turn_id: String,
        item_id: Option<String>,
        item_type: Option<String>,
    },
    ItemCompleted {
        thread_id: String,
        turn_id: String,
        item_id: Option<String>,
        item_type: Option<String>,
        text: Option<String>,
    },
    AgentMessageDelta {
        thread_id: String,
        turn_id: String,
        item_id: Option<String>,
        delta: String,
    },
    ThreadStatusChanged {
        thread_id: String,
        status: ThreadStatus,
    },
    TurnCompleted {
        thread_id: String,
        turn_id: String,
        status: TurnStatus,
        error: Option<TurnErrorInfo>,
    },
    RateLimitsUpdated {
        rate_limits: RateLimitsStatus,
    },
    Error {
        thread_id: Option<String>,
        turn_id: Option<String>,
        will_retry: bool,
        error: TurnErrorInfo,
    },
    Unknown {
        method: String,
    },
}

/// Any server-initiated message received from `codex app-server`.
#[derive(Clone, Debug, PartialEq)]
pub enum CodexEvent {
    Notification(ServerNotification),
    Request(ServerRequest),
}

/// Protocol and transport error codes. No error variant carries secrets or user text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodexError {
    NotInstalled,
    SpawnFailed,
    Disconnected,
    InvalidFrame,
    UnexpectedResponse { method: &'static str },
    RpcError { code: i64, kind: Option<CodexErrorKind> },
    IoFailed,
}

impl fmt::Display for CodexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodexError::NotInstalled => write!(f, "talk_codex_not_installed"),
            CodexError::SpawnFailed => write!(f, "talk_codex_unavailable"),
            CodexError::Disconnected => write!(f, "talk_codex_disconnected"),
            CodexError::InvalidFrame => write!(f, "talk_codex_invalid_frame"),
            CodexError::UnexpectedResponse { method } => {
                write!(f, "talk_codex_unexpected_response:{method}")
            }
            CodexError::RpcError { code, .. } => write!(f, "talk_codex_rpc_error:{code}"),
            CodexError::IoFailed => write!(f, "talk_codex_io_failed"),
        }
    }
}

impl std::error::Error for CodexError {}

/// Abstract line-oriented JSON-RPC transport (ADR-043, decision ★1).
///
/// The initial implementation uses [`StdioChildTransport`]. A future shared-daemon transport
/// (`codex app-server proxy`) can implement this trait without altering [`CodexClient`].
pub trait CodexTransport {
    fn send_line(&mut self, line: &str) -> Result<(), CodexError>;
    fn read_line(&mut self) -> Result<Option<String>, CodexError>;
    fn close(&mut self);
}

/// Configuration for spawning a child `codex app-server` over `stdio://`.
#[derive(Clone, Debug)]
pub struct ChildSpawnConfig {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    /// Optional explicit environment passed to [`filter_env`]. `None` reads `std::env::vars()`.
    pub base_env: Option<Vec<(String, String)>>,
    /// Extra variables merged after [`filter_env`] (intended for test fixtures).
    pub extra_env: Vec<(String, String)>,
}

impl ChildSpawnConfig {
    /// Default configuration for the official `codex app-server --listen stdio://` binary.
    pub fn codex_stdio() -> Self {
        Self {
            program: PathBuf::from("codex"),
            args: vec![
                "app-server".to_string(),
                "--listen".to_string(),
                "stdio://".to_string(),
            ],
            working_dir: None,
            base_env: None,
            extra_env: Vec::new(),
        }
    }

    /// Builds a `std::process::Command` with a cleared, allowlisted environment (stripping
    /// pay-per-token API keys such as `OPENAI_API_KEY`) and piped stdio.
    pub fn build_command(&self) -> Command {
        let filtered = match &self.base_env {
            Some(vars) => filter_env_os(
                vars.iter()
                    .map(|(k, v)| (OsString::from(k), OsString::from(v))),
            ),
            None => filter_env_os(std::env::vars_os()),
        };

        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .env_clear()
            .envs(filtered)
            .envs(self.extra_env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        if let Some(dir) = &self.working_dir {
            cmd.current_dir(dir);
        }
        cmd
    }
}

/// ASTAROT-owned stdio child process running `codex app-server --listen stdio://`.
pub struct StdioChildTransport {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl StdioChildTransport {
    /// Spawns the child process with a cleared, allowlisted environment (stripping API keys).
    pub fn spawn(config: &ChildSpawnConfig) -> Result<Self, CodexError> {
        let mut cmd = config.build_command();
        let mut child = cmd.spawn().map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                CodexError::NotInstalled
            } else {
                CodexError::SpawnFailed
            }
        })?;

        let stdin = child.stdin.take().ok_or(CodexError::SpawnFailed)?;
        let stdout = child.stdout.take().ok_or(CodexError::SpawnFailed)?;

        Ok(Self {
            child,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
        })
    }

    /// Spawns the child process and splits it into a full-duplex [`connection::SplitTransport`]
    /// whose closer immediately kills and reaps the child process.
    pub fn spawn_split(config: &ChildSpawnConfig) -> Result<connection::SplitTransport, CodexError> {
        let mut cmd = config.build_command();
        let mut child = cmd.spawn().map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                CodexError::NotInstalled
            } else {
                CodexError::SpawnFailed
            }
        })?;
        let stdin = child.stdin.take().ok_or(CodexError::SpawnFailed)?;
        let stdout = child.stdout.take().ok_or(CodexError::SpawnFailed)?;
        let child = std::sync::Arc::new(std::sync::Mutex::new(child));
        let closer = std::sync::Arc::new(move || {
            let mut guard = child.lock().unwrap_or_else(|e| e.into_inner());
            let _ = guard.kill();
            let _ = guard.wait();
        });
        Ok(connection::SplitTransport {
            writer: Box::new(stdin),
            reader: Box::new(BufReader::new(stdout)),
            closer,
        })
    }
}

impl CodexTransport for StdioChildTransport {
    fn send_line(&mut self, line: &str) -> Result<(), CodexError> {
        let stdin = self.stdin.as_mut().ok_or(CodexError::Disconnected)?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|_| CodexError::Disconnected)
    }

    fn read_line(&mut self) -> Result<Option<String>, CodexError> {
        let mut buf = String::new();
        let bytes = self.stdout.read_line(&mut buf).map_err(|_| CodexError::IoFailed)?;
        if bytes == 0 {
            return Ok(None);
        }
        while buf.ends_with(['\n', '\r']) {
            buf.pop();
        }
        Ok(Some(buf))
    }

    fn close(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for StdioChildTransport {
    fn drop(&mut self) {
        self.close();
    }
}

/// NDJSON JSON-RPC 2.0 client for `codex app-server`.
pub struct CodexClient<T: CodexTransport> {
    transport: T,
    next_id: i64,
    pending_events: VecDeque<CodexEvent>,
}

impl<T: CodexTransport> CodexClient<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            next_id: 1,
            pending_events: VecDeque::new(),
        }
    }

    /// Runs the mandatory `initialize` request followed by the `initialized` notification.
    pub fn initialize(
        &mut self,
        client_name: &str,
        client_version: &str,
    ) -> Result<InitializeInfo, CodexError> {
        let result = self.call("initialize", Some(initialize_params(client_name, client_version)))?;
        self.send_notification("initialized", None)?;
        parse_initialize_result(&result)
    }

    /// Calls `account/read` without forcing a token refresh.
    pub fn read_account(&mut self) -> Result<AccountStatus, CodexError> {
        let result = self.call("account/read", Some(json!({ "refreshToken": false })))?;
        parse_account_result(&result)
    }

    /// Calls `account/rateLimits/read`.
    pub fn read_rate_limits(&mut self) -> Result<RateLimitsStatus, CodexError> {
        let result = self.call("account/rateLimits/read", None)?;
        parse_rate_limits_response(&result)
            .ok_or(CodexError::UnexpectedResponse { method: "account/rateLimits/read" })
    }

    /// Calls `thread/start`, pinning `approvalsReviewer: "user"` and `ephemeral: false`.
    pub fn start_thread(&mut self, config: &ThreadStartConfig) -> Result<ThreadInfo, CodexError> {
        let result = self.call("thread/start", Some(thread_start_params(config)))?;
        parse_thread_start_result(&result)
    }

    /// Calls `turn/start`, pinning `approvalsReviewer: "user"` and the profile's sandbox policy.
    pub fn start_turn(
        &mut self,
        thread_id: &str,
        input: &[TurnInput],
        profile: &PermissionProfile,
    ) -> Result<TurnInfo, CodexError> {
        let result = self.call("turn/start", Some(turn_start_params(thread_id, input, profile)))?;
        parse_turn_start_result(&result)
    }

    /// Calls `turn/steer` with an `expectedTurnId` precondition.
    pub fn steer_turn(
        &mut self,
        thread_id: &str,
        expected_turn_id: &str,
        input: &[TurnInput],
    ) -> Result<SteerResult, CodexError> {
        map_steer_call(self.call(
            "turn/steer",
            Some(steer_turn_params(thread_id, expected_turn_id, input)),
        ))
    }

    /// Calls `turn/interrupt` for an active turn.
    pub fn interrupt_turn(&mut self, thread_id: &str, turn_id: &str) -> Result<(), CodexError> {
        let _ = self.call(
            "turn/interrupt",
            Some(json!({ "threadId": thread_id, "turnId": turn_id })),
        )?;
        Ok(())
    }

    /// Responds to `item/commandExecution/requestApproval` with a single-use decision.
    pub fn respond_command_approval(
        &mut self,
        id: &RequestId,
        decision: SingleUseDecision,
    ) -> Result<(), CodexError> {
        self.send_response(id, json!({ "decision": decision.as_wire() }))
    }

    /// Responds to `item/fileChange/requestApproval` with a single-use decision.
    pub fn respond_file_change_approval(
        &mut self,
        id: &RequestId,
        decision: SingleUseDecision,
    ) -> Result<(), CodexError> {
        self.send_response(id, json!({ "decision": decision.as_wire() }))
    }

    /// Declines `item/permissions/requestApproval` by granting an empty turn-scoped profile.
    pub fn respond_permissions_decline(&mut self, id: &RequestId) -> Result<(), CodexError> {
        self.send_response(id, json!({ "permissions": {}, "scope": "turn" }))
    }

    /// Responds to `item/tool/requestUserInput` with answers keyed by question ID.
    pub fn respond_user_input(
        &mut self,
        id: &RequestId,
        answers: &BTreeMap<String, Vec<String>>,
    ) -> Result<(), CodexError> {
        self.send_response(id, user_input_response_json(answers))
    }

    /// Declines `mcpServer/elicitation/request`.
    pub fn respond_mcp_elicitation_decline(&mut self, id: &RequestId) -> Result<(), CodexError> {
        self.send_response(id, mcp_elicitation_decline_json())
    }

    /// Returns the next buffered or incoming server event (notification or server request).
    pub fn next_event(&mut self) -> Result<CodexEvent, CodexError> {
        if let Some(event) = self.pending_events.pop_front() {
            return Ok(event);
        }
        loop {
            match self.read_frame()? {
                IncomingFrame::Event(event) => return Ok(event),
                IncomingFrame::Response { .. } => {
                    // Stray response with no matching in-flight request; ignore safely.
                }
            }
        }
    }

    /// Closes the underlying transport and terminates any owned child process.
    pub fn close(&mut self) {
        self.transport.close();
    }

    fn call(&mut self, method: &'static str, params: Option<Value>) -> Result<Value, CodexError> {
        let id = self.next_id;
        self.next_id += 1;
        let expected_id = RequestId::Number(id);

        let mut payload = Map::new();
        payload.insert("jsonrpc".into(), json!("2.0"));
        payload.insert("id".into(), json!(id));
        payload.insert("method".into(), json!(method));
        if let Some(params) = params {
            payload.insert("params".into(), params);
        }
        let line = serde_json::to_string(&Value::Object(payload)).map_err(|_| CodexError::IoFailed)?;
        self.transport.send_line(&line)?;

        loop {
            match self.read_frame()? {
                IncomingFrame::Event(event) => {
                    self.pending_events.push_back(event);
                }
                IncomingFrame::Response { id: resp_id, result } if resp_id == expected_id => {
                    return result;
                }
                IncomingFrame::Response { .. } => {}
            }
        }
    }

    fn send_notification(
        &mut self,
        method: &str,
        params: Option<Value>,
    ) -> Result<(), CodexError> {
        let mut payload = Map::new();
        payload.insert("jsonrpc".into(), json!("2.0"));
        payload.insert("method".into(), json!(method));
        if let Some(params) = params {
            payload.insert("params".into(), params);
        }
        let line = serde_json::to_string(&Value::Object(payload)).map_err(|_| CodexError::IoFailed)?;
        self.transport.send_line(&line)
    }

    fn send_response(&mut self, id: &RequestId, result: Value) -> Result<(), CodexError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id.to_json(),
            "result": result,
        });
        let line = serde_json::to_string(&payload).map_err(|_| CodexError::IoFailed)?;
        self.transport.send_line(&line)
    }

    fn read_frame(&mut self) -> Result<IncomingFrame, CodexError> {
        loop {
            let Some(line) = self.transport.read_line()? else {
                return Err(CodexError::Disconnected);
            };
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(&line).map_err(|_| CodexError::InvalidFrame)?;
            return parse_incoming_frame(&value);
        }
    }
}

pub(super) fn initialize_params(client_name: &str, client_version: &str) -> Value {
    json!({
        "clientInfo": { "name": client_name, "version": client_version },
        "capabilities": null,
    })
}

pub(super) fn parse_initialize_result(result: &Value) -> Result<InitializeInfo, CodexError> {
    let user_agent = result
        .get("userAgent")
        .and_then(Value::as_str)
        .ok_or(CodexError::UnexpectedResponse { method: "initialize" })?
        .to_owned();
    Ok(InitializeInfo {
        user_agent,
        codex_home: result.get("codexHome").and_then(Value::as_str).map(str::to_owned),
        platform_family: result.get("platformFamily").and_then(Value::as_str).map(str::to_owned),
        platform_os: result.get("platformOs").and_then(Value::as_str).map(str::to_owned),
    })
}

pub(super) fn parse_account_result(result: &Value) -> Result<AccountStatus, CodexError> {
    let requires_openai_auth = result
        .get("requiresOpenaiAuth")
        .and_then(Value::as_bool)
        .ok_or(CodexError::UnexpectedResponse { method: "account/read" })?;
    let account = match result.get("account") {
        None | Some(Value::Null) => AccountKind::Missing,
        Some(Value::Object(obj)) => match obj.get("type").and_then(Value::as_str) {
            Some("chatgpt") => AccountKind::ChatGpt {
                plan_type: obj.get("planType").and_then(Value::as_str).map(str::to_owned),
            },
            Some("apiKey") => AccountKind::ApiKey,
            Some(other) => AccountKind::Other(other.to_owned()),
            None => return Err(CodexError::UnexpectedResponse { method: "account/read" }),
        },
        Some(_) => return Err(CodexError::UnexpectedResponse { method: "account/read" }),
    };
    Ok(AccountStatus {
        account,
        requires_openai_auth,
    })
}

pub(super) fn thread_start_params(config: &ThreadStartConfig) -> Value {
    let mut params = Map::new();
    params.insert("cwd".into(), json!(config.cwd));
    params.insert("sandbox".into(), json!(config.profile.sandbox_mode()));
    params.insert("approvalPolicy".into(), json!(config.profile.approval_policy()));
    params.insert("approvalsReviewer".into(), json!("user"));
    params.insert("ephemeral".into(), json!(false));
    if let Some(model) = &config.model {
        params.insert("model".into(), json!(model));
    }
    if let Some(instructions) = &config.developer_instructions {
        params.insert("developerInstructions".into(), json!(instructions));
    }
    Value::Object(params)
}

pub(super) fn parse_thread_start_result(result: &Value) -> Result<ThreadInfo, CodexError> {
    let thread_id = result
        .get("thread")
        .and_then(|t| t.get("id"))
        .and_then(Value::as_str)
        .ok_or(CodexError::UnexpectedResponse { method: "thread/start" })?
        .to_owned();
    Ok(ThreadInfo {
        thread_id,
        approvals_reviewer: result.get("approvalsReviewer").and_then(Value::as_str).map(str::to_owned),
        approval_policy: result.get("approvalPolicy").and_then(Value::as_str).map(str::to_owned),
    })
}

pub(super) fn turn_start_params(
    thread_id: &str,
    input: &[TurnInput],
    profile: &PermissionProfile,
) -> Value {
    let items: Vec<Value> = input.iter().map(TurnInput::to_json).collect();
    json!({
        "threadId": thread_id,
        "input": items,
        "approvalPolicy": profile.approval_policy(),
        "approvalsReviewer": "user",
        "sandboxPolicy": profile.sandbox_policy_json(),
    })
}

pub(super) fn parse_turn_start_result(result: &Value) -> Result<TurnInfo, CodexError> {
    let turn = result
        .get("turn")
        .ok_or(CodexError::UnexpectedResponse { method: "turn/start" })?;
    let turn_id = turn
        .get("id")
        .and_then(Value::as_str)
        .ok_or(CodexError::UnexpectedResponse { method: "turn/start" })?
        .to_owned();
    let status = turn
        .get("status")
        .and_then(Value::as_str)
        .and_then(TurnStatus::parse)
        .ok_or(CodexError::UnexpectedResponse { method: "turn/start" })?;
    Ok(TurnInfo { turn_id, status })
}

pub(super) fn steer_turn_params(
    thread_id: &str,
    expected_turn_id: &str,
    input: &[TurnInput],
) -> Value {
    let items: Vec<Value> = input.iter().map(TurnInput::to_json).collect();
    json!({
        "threadId": thread_id,
        "expectedTurnId": expected_turn_id,
        "input": items,
    })
}

pub(super) fn map_steer_call(call_result: Result<Value, CodexError>) -> Result<SteerResult, CodexError> {
    match call_result {
        Ok(result) => {
            let turn_id = result
                .get("turnId")
                .and_then(Value::as_str)
                .ok_or(CodexError::UnexpectedResponse { method: "turn/steer" })?
                .to_owned();
            Ok(SteerResult::Steered { turn_id })
        }
        Err(CodexError::RpcError {
            kind: Some(CodexErrorKind::ActiveTurnNotSteerable),
            ..
        }) => Ok(SteerResult::NotSteerable),
        Err(other) => Err(other),
    }
}

pub(super) fn user_input_response_json(answers: &BTreeMap<String, Vec<String>>) -> Value {
    let mut map = Map::new();
    for (question_id, list) in answers {
        map.insert(question_id.clone(), json!({ "answers": list }));
    }
    json!({ "answers": map })
}

pub(super) fn mcp_elicitation_decline_json() -> Value {
    json!({
        "action": "decline",
        "content": null,
        "_meta": null,
    })
}

enum IncomingFrame {
    Response {
        id: RequestId,
        result: Result<Value, CodexError>,
    },
    Event(CodexEvent),
}

fn parse_incoming_frame(value: &Value) -> Result<IncomingFrame, CodexError> {
    let obj = value.as_object().ok_or(CodexError::InvalidFrame)?;
    let id = obj.get("id").and_then(RequestId::from_json);
    let method = obj.get("method").and_then(Value::as_str);

    match (id, method) {
        // Server-initiated request: has both `id` and `method`.
        (Some(id), Some(method)) => {
            let params = obj.get("params").unwrap_or(&Value::Null);
            let req = parse_server_request(id, method, params)?;
            Ok(IncomingFrame::Event(CodexEvent::Request(req)))
        }
        // Server notification: has `method`, no `id`.
        (None, Some(method)) => {
            let params = obj.get("params").unwrap_or(&Value::Null);
            let notif = parse_server_notification(method, params)?;
            Ok(IncomingFrame::Event(CodexEvent::Notification(notif)))
        }
        // Response to a client request: has `id`, no `method`.
        (Some(id), None) => {
            if let Some(err) = obj.get("error") {
                let code = err.get("code").and_then(Value::as_i64).unwrap_or(-32000);
                let kind = err
                    .get("data")
                    .and_then(|d| d.get("codexErrorInfo").or(Some(d)))
                    .map(CodexErrorKind::from_json)
                    .or_else(|| {
                        let msg = err.get("message").and_then(Value::as_str).unwrap_or("");
                        if msg.contains("activeTurnNotSteerable") || msg.contains("not steerable") {
                            Some(CodexErrorKind::ActiveTurnNotSteerable)
                        } else {
                            None
                        }
                    });
                return Ok(IncomingFrame::Response {
                    id,
                    result: Err(CodexError::RpcError { code, kind }),
                });
            }
            let result = obj.get("result").cloned().unwrap_or(Value::Null);
            Ok(IncomingFrame::Response {
                id,
                result: Ok(result),
            })
        }
        (None, None) => Err(CodexError::InvalidFrame),
    }
}

fn parse_server_request(
    id: RequestId,
    method: &str,
    params: &Value,
) -> Result<ServerRequest, CodexError> {
    match method {
        "item/commandExecution/requestApproval" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let item_id = str_field(params, "itemId")?;
            Ok(ServerRequest::CommandExecutionApproval {
                id,
                params: CommandApprovalRequest {
                    thread_id,
                    turn_id,
                    item_id,
                    kind: opt_str_field(params, "kind"),
                    command: opt_str_field(params, "command"),
                    cwd: opt_str_field(params, "cwd"),
                    reason: opt_str_field(params, "reason"),
                },
            })
        }
        "item/fileChange/requestApproval" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let item_id = str_field(params, "itemId")?;
            Ok(ServerRequest::FileChangeApproval {
                id,
                params: FileChangeApprovalRequest {
                    thread_id,
                    turn_id,
                    item_id,
                    reason: opt_str_field(params, "reason"),
                    grant_root: opt_str_field(params, "grantRoot"),
                },
            })
        }
        "item/permissions/requestApproval" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let item_id = str_field(params, "itemId")?;
            Ok(ServerRequest::PermissionsApproval {
                id,
                params: PermissionsApprovalRequest {
                    thread_id,
                    turn_id,
                    item_id,
                    cwd: opt_str_field(params, "cwd"),
                    reason: opt_str_field(params, "reason"),
                },
            })
        }
        "item/tool/requestUserInput" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let item_id = str_field(params, "itemId")?;
            let is_blocking = params
                .get("isBlocking")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let questions = params
                .get("questions")
                .and_then(Value::as_array)
                .ok_or(CodexError::InvalidFrame)?
                .iter()
                .map(|q| {
                    let option_labels = q
                        .get("options")
                        .and_then(Value::as_array)
                        .map(|opts| {
                            opts.iter()
                                .filter_map(|o| o.get("label").and_then(Value::as_str).map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default();
                    Ok(UserInputQuestion {
                        id: str_field(q, "id")?,
                        header: opt_str_field(q, "header").unwrap_or_default(),
                        question: str_field(q, "question")?,
                        is_other: q.get("isOther").and_then(Value::as_bool).unwrap_or(false),
                        is_secret: q.get("isSecret").and_then(Value::as_bool).unwrap_or(false),
                        option_labels,
                    })
                })
                .collect::<Result<Vec<_>, CodexError>>()?;
            Ok(ServerRequest::UserInput {
                id,
                params: UserInputRequest {
                    thread_id,
                    turn_id,
                    item_id,
                    is_blocking,
                    questions,
                },
            })
        }
        "mcpServer/elicitation/request" => {
            let thread_id = str_field(params, "threadId")?;
            let server_name = str_field(params, "serverName")?;
            Ok(ServerRequest::McpElicitation {
                id,
                params: McpElicitationRequest {
                    thread_id,
                    turn_id: opt_str_field(params, "turnId"),
                    server_name,
                    mode: opt_str_field(params, "mode"),
                    message: opt_str_field(params, "message"),
                },
            })
        }
        other => Ok(ServerRequest::Unknown {
            id,
            method: other.to_owned(),
        }),
    }
}

fn parse_server_notification(
    method: &str,
    params: &Value,
) -> Result<ServerNotification, CodexError> {
    match method {
        "turn/started" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = params
                .get("turn")
                .and_then(|t| t.get("id"))
                .and_then(Value::as_str)
                .ok_or(CodexError::InvalidFrame)?
                .to_owned();
            Ok(ServerNotification::TurnStarted { thread_id, turn_id })
        }
        "turn/plan/updated" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let explanation = opt_str_field(params, "explanation");
            let plan = params
                .get("plan")
                .and_then(Value::as_array)
                .map(|steps| {
                    steps
                        .iter()
                        .filter_map(|s| {
                            Some(PlanStep {
                                step: s.get("step")?.as_str()?.to_owned(),
                                status: s.get("status")?.as_str()?.to_owned(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(ServerNotification::TurnPlanUpdated {
                thread_id,
                turn_id,
                explanation,
                plan,
            })
        }
        "item/started" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let item = params.get("item");
            Ok(ServerNotification::ItemStarted {
                thread_id,
                turn_id,
                item_id: item.and_then(|i| opt_str_field(i, "id")),
                item_type: item.and_then(|i| opt_str_field(i, "type")),
            })
        }
        "item/completed" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let item = params.get("item");
            Ok(ServerNotification::ItemCompleted {
                thread_id,
                turn_id,
                item_id: item.and_then(|i| opt_str_field(i, "id")),
                item_type: item.and_then(|i| opt_str_field(i, "type")),
                text: item.and_then(|i| opt_str_field(i, "text")),
            })
        }
        "item/agentMessage/delta" => {
            let thread_id = str_field(params, "threadId")?;
            let turn_id = str_field(params, "turnId")?;
            let delta = str_field(params, "delta")?;
            Ok(ServerNotification::AgentMessageDelta {
                thread_id,
                turn_id,
                item_id: opt_str_field(params, "itemId"),
                delta,
            })
        }
        "thread/status/changed" => {
            let thread_id = str_field(params, "threadId")?;
            let status_obj = params.get("status").ok_or(CodexError::InvalidFrame)?;
            let status = match status_obj.get("type").and_then(Value::as_str) {
                Some("notLoaded") => ThreadStatus::NotLoaded,
                Some("idle") => ThreadStatus::Idle,
                Some("systemError") => ThreadStatus::SystemError,
                Some("active") => {
                    let flags = status_obj
                        .get("activeFlags")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let has = |flag: &str| flags.iter().any(|v| v.as_str() == Some(flag));
                    ThreadStatus::Active {
                        waiting_on_approval: has("waitingOnApproval"),
                        waiting_on_user_input: has("waitingOnUserInput"),
                    }
                }
                _ => return Err(CodexError::InvalidFrame),
            };
            Ok(ServerNotification::ThreadStatusChanged { thread_id, status })
        }
        "turn/completed" => {
            let thread_id = str_field(params, "threadId")?;
            let turn = params.get("turn").ok_or(CodexError::InvalidFrame)?;
            let turn_id = str_field(turn, "id")?;
            let status = turn
                .get("status")
                .and_then(Value::as_str)
                .and_then(TurnStatus::parse)
                .ok_or(CodexError::InvalidFrame)?;
            let error = turn
                .get("error")
                .filter(|v| !v.is_null())
                .and_then(parse_turn_error);
            Ok(ServerNotification::TurnCompleted {
                thread_id,
                turn_id,
                status,
                error,
            })
        }
        "account/rateLimits/updated" => {
            let snapshot = params.get("rateLimits").ok_or(CodexError::InvalidFrame)?;
            Ok(ServerNotification::RateLimitsUpdated {
                rate_limits: parse_rate_limit_snapshot(None, snapshot),
            })
        }
        "error" => {
            let error = params
                .get("error")
                .and_then(parse_turn_error)
                .ok_or(CodexError::InvalidFrame)?;
            let will_retry = params
                .get("willRetry")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(ServerNotification::Error {
                thread_id: opt_str_field(params, "threadId"),
                turn_id: opt_str_field(params, "turnId"),
                will_retry,
                error,
            })
        }
        other => Ok(ServerNotification::Unknown {
            method: other.to_owned(),
        }),
    }
}

fn parse_turn_error(value: &Value) -> Option<TurnErrorInfo> {
    let message = value.get("message")?.as_str()?.to_owned();
    let kind = value
        .get("codexErrorInfo")
        .filter(|v| !v.is_null())
        .map(CodexErrorKind::from_json)
        .unwrap_or_else(|| CodexErrorKind::Other("unknown".to_owned()));
    Some(TurnErrorInfo { kind, message })
}

fn parse_rate_limits_response(result: &Value) -> Option<RateLimitsStatus> {
    let ordinary_usage_allowed = result.get("ordinaryUsageAllowed").and_then(Value::as_bool);
    let snapshot = result.get("rateLimits")?;
    Some(parse_rate_limit_snapshot(ordinary_usage_allowed, snapshot))
}

fn parse_rate_limit_snapshot(
    ordinary_usage_allowed: Option<bool>,
    snapshot: &Value,
) -> RateLimitsStatus {
    let primary = snapshot.get("primary").filter(|v| !v.is_null());
    RateLimitsStatus {
        ordinary_usage_allowed,
        rate_limit_reached_type: opt_str_field(snapshot, "rateLimitReachedType"),
        spend_control_reached: snapshot.get("spendControlReached").and_then(Value::as_bool),
        primary_used_percent: primary
            .and_then(|p| p.get("usedPercent"))
            .and_then(Value::as_f64),
        primary_resets_at: primary
            .and_then(|p| p.get("resetsAt"))
            .and_then(Value::as_i64),
    }
}

fn str_field(obj: &Value, key: &str) -> Result<String, CodexError> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(CodexError::InvalidFrame)
}

fn opt_str_field(obj: &Value, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_env_strips_api_keys_and_appimage_libs_and_restores_host_path() {
        let vars = vec![
            ("PATH".to_string(), "/tmp/.mount_app/usr/bin:/usr/bin".to_string()),
            ("APPIMAGE_HOST_PATH".to_string(), "/usr/local/bin:/usr/bin".to_string()),
            ("LD_LIBRARY_PATH".to_string(), "/tmp/.mount_app/usr/lib".to_string()),
            ("OPENAI_API_KEY".to_string(), "sk-live-secret".to_string()),
            ("ANTHROPIC_API_KEY".to_string(), "sk-ant-secret".to_string()),
            ("GEMINI_API_KEY".to_string(), "AIza-secret".to_string()),
            ("DEEPL_API_KEY".to_string(), "deepl-secret".to_string()),
            ("CODEX_HOME".to_string(), "/home/user/.codex".to_string()),
        ];

        let kept = filter_env(vars);
        let map: BTreeMap<String, String> = kept.into_iter().collect();

        assert_eq!(map.get("PATH").map(String::as_str), Some("/usr/local/bin:/usr/bin"));
        assert_eq!(map.get("CODEX_HOME").map(String::as_str), Some("/home/user/.codex"));
        assert!(!map.contains_key("OPENAI_API_KEY"));
        assert!(!map.contains_key("ANTHROPIC_API_KEY"));
        assert!(!map.contains_key("GEMINI_API_KEY"));
        assert!(!map.contains_key("DEEPL_API_KEY"));
        assert!(!map.contains_key("LD_LIBRARY_PATH"));
        assert!(!map.contains_key("APPIMAGE_HOST_PATH"));
    }

    #[cfg(unix)]
    #[test]
    fn filter_env_os_handles_non_unicode_values_without_panicking() {
        use std::os::unix::ffi::OsStringExt;

        let non_utf8_excluded_val = OsString::from_vec(vec![b'b', b'a', b'd', 0xff]);
        let non_utf8_excluded_key = OsString::from_vec(vec![b'K', 0xfe]);
        let non_utf8_home = OsString::from_vec(vec![b'/', b'h', b'o', b'm', b'e', b'/', 0xff]);

        let kept = filter_env_os(vec![
            (OsString::from("OPENAI_API_KEY"), non_utf8_excluded_val),
            (non_utf8_excluded_key, OsString::from("ignored")),
            (OsString::from("HOME"), non_utf8_home.clone()),
        ]);

        assert_eq!(kept, vec![(OsString::from("HOME"), non_utf8_home)]);
    }

    #[test]
    fn permission_profiles_never_enable_network_or_never_ask_approval() {
        let ro = PermissionProfile::ReadOnly;
        assert_eq!(ro.sandbox_mode(), "read-only");
        assert_eq!(ro.approval_policy(), "on-request");
        assert_eq!(ro.sandbox_policy_json()["networkAccess"], false);

        let ww = PermissionProfile::WorkspaceWrite {
            writable_root: "/workspace/project".to_string(),
        };
        assert_eq!(ww.sandbox_mode(), "workspace-write");
        assert_eq!(ww.approval_policy(), "untrusted");
        assert_eq!(ww.sandbox_policy_json()["networkAccess"], false);
        assert_eq!(ww.sandbox_policy_json()["writableRoots"], json!(["/workspace/project"]));
    }

    #[test]
    fn rate_limits_blocked_preserves_unknown_ordinary_usage() {
        let unknown = RateLimitsStatus {
            ordinary_usage_allowed: None,
            rate_limit_reached_type: None,
            spend_control_reached: None,
            primary_used_percent: Some(0.0),
            primary_resets_at: Some(1_700_000_000),
        };
        assert!(!unknown.is_blocked());
        assert_eq!(unknown.ordinary_usage_allowed, None);

        let denied = RateLimitsStatus {
            ordinary_usage_allowed: Some(false),
            ..unknown.clone()
        };
        assert!(denied.is_blocked());

        let reached = RateLimitsStatus {
            rate_limit_reached_type: Some("primary".to_string()),
            ..unknown.clone()
        };
        assert!(reached.is_blocked());

        let spend = RateLimitsStatus {
            spend_control_reached: Some(true),
            ..unknown
        };
        assert!(spend.is_blocked());
    }
}
