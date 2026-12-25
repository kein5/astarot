//! Experimental external CLI translation provider specification, command builders,
//! environment allowlist, and structured output parsers.
//!
//! Each translation invokes a single short-lived CLI process (1 translation = 1 process) with:
//! - an empty temporary working directory,
//! - a minimal allowlisted environment (never passing ASTAROT API keys or touching CLI OAuth tokens),
//! - the fixed safety-wrapped prompt on stdin (never in CLI arguments),
//! - strict rejection of any tool-call events.
//!
//! Official presets are limited to Codex CLI (`codex`), Claude Code (`claude`), and generic
//! `custom`. Antigravity CLI (`agy`) is intentionally excluded.

use crate::prompt::{self, HistoryItem};
use serde_json::Value;
use std::path::Path;

/// Minimum and maximum allowed per-translation timeout (seconds).
pub const MIN_TIMEOUT_SECS: u64 = 5;
pub const MAX_TIMEOUT_SECS: u64 = 60;
pub const DEFAULT_TIMEOUT_SECS: u64 = 15;

/// Maximum length of a configured executable path, model name, or custom argument.
pub const MAX_EXECUTABLE_CHARS: usize = 512;
pub const MAX_MODEL_CHARS: usize = 128;
pub const MAX_CUSTOM_ARGS: usize = 32;
pub const MAX_CUSTOM_ARG_CHARS: usize = 256;

/// Official preset identifiers. `agy` is intentionally absent and rejected by [`CliPreset::parse`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CliPreset {
    #[default]
    Codex,
    Claude,
    Custom,
}

impl CliPreset {
    pub const ALL: [&'static str; 3] = ["codex", "claude", "custom"];

    pub fn as_str(self) -> &'static str {
        match self {
            CliPreset::Codex => "codex",
            CliPreset::Claude => "claude",
            CliPreset::Custom => "custom",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "codex" => Some(CliPreset::Codex),
            "claude" => Some(CliPreset::Claude),
            "custom" => Some(CliPreset::Custom),
            _ => None,
        }
    }

    pub fn default_executable(self) -> &'static str {
        match self {
            CliPreset::Codex => "codex",
            CliPreset::Claude => "claude",
            CliPreset::Custom => "",
        }
    }

    pub fn default_output_format(self) -> CliOutputFormat {
        match self {
            CliPreset::Codex => CliOutputFormat::CodexJsonl,
            CliPreset::Claude => CliOutputFormat::ClaudeJson,
            CliPreset::Custom => CliOutputFormat::Plain,
        }
    }
}

/// Output framing expected on the CLI's stdout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CliOutputFormat {
    #[default]
    CodexJsonl,
    ClaudeJson,
    Plain,
}

impl CliOutputFormat {
    pub const ALL: [&'static str; 3] = ["codex_jsonl", "claude_json", "plain"];

    pub fn as_str(self) -> &'static str {
        match self {
            CliOutputFormat::CodexJsonl => "codex_jsonl",
            CliOutputFormat::ClaudeJson => "claude_json",
            CliOutputFormat::Plain => "plain",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "codex_jsonl" => Some(CliOutputFormat::CodexJsonl),
            "claude_json" => Some(CliOutputFormat::ClaudeJson),
            "plain" => Some(CliOutputFormat::Plain),
            _ => None,
        }
    }
}

/// Reasoning effort preset for supported CLIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CliEffort {
    Minimal,
    #[default]
    Low,
    Medium,
    High,
}

impl CliEffort {
    pub const ALL: [&'static str; 4] = ["minimal", "low", "medium", "high"];

    pub fn as_str(self) -> &'static str {
        match self {
            CliEffort::Minimal => "minimal",
            CliEffort::Low => "low",
            CliEffort::Medium => "medium",
            CliEffort::High => "high",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "minimal" => Some(CliEffort::Minimal),
            "low" => Some(CliEffort::Low),
            "medium" => Some(CliEffort::Medium),
            "high" => Some(CliEffort::High),
            _ => None,
        }
    }
}

/// Persisted configuration for the experimental external CLI translator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliConfig {
    pub preset: CliPreset,
    pub executable: String,
    pub args: Vec<String>,
    pub model: String,
    pub effort: CliEffort,
    pub output_format: CliOutputFormat,
    pub timeout_secs: u64,
    pub consent_confirmed: bool,
}

impl Default for CliConfig {
    fn default() -> Self {
        Self {
            preset: CliPreset::Codex,
            executable: String::new(),
            args: Vec::new(),
            model: String::new(),
            effort: CliEffort::Low,
            output_format: CliOutputFormat::CodexJsonl,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            consent_confirmed: false,
        }
    }
}

impl CliConfig {
    /// Effective executable to invoke (falls back to the preset default when blank).
    pub fn effective_executable(&self) -> &str {
        let trimmed = self.executable.trim();
        if trimmed.is_empty() {
            self.preset.default_executable()
        } else {
            trimmed
        }
    }

    /// Effective output format: official presets enforce their structured parser, while `custom`
    /// uses the user-selected format.
    pub fn effective_output_format(&self) -> CliOutputFormat {
        match self.preset {
            CliPreset::Codex => CliOutputFormat::CodexJsonl,
            CliPreset::Claude => CliOutputFormat::ClaudeJson,
            CliPreset::Custom => self.output_format,
        }
    }

    pub fn clamped_timeout_secs(&self) -> u64 {
        self.timeout_secs.clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS)
    }
}

/// Fixed failure categories for external CLI translation. Never carries stdout, stderr, or user text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliError {
    Disabled,
    ConsentRequired,
    NotFound,
    SpawnFailed,
    AuthFailed,
    RateLimited,
    Timeout,
    Cancelled,
    Busy,
    ToolCallRejected,
    EmptyOutput,
    NonZeroExit,
    InvalidOutput,
}

impl CliError {
    pub fn reason(self) -> &'static str {
        match self {
            CliError::Disabled => "disabled",
            CliError::ConsentRequired => "consent_required",
            CliError::NotFound => "not_found",
            CliError::SpawnFailed => "spawn_failed",
            CliError::AuthFailed => "auth_failed",
            CliError::RateLimited => "rate_limited",
            CliError::Timeout => "timeout",
            CliError::Cancelled => "cancelled",
            CliError::Busy => "busy",
            CliError::ToolCallRejected => "tool_call_rejected",
            CliError::EmptyOutput => "empty_output",
            CliError::NonZeroExit => "non_zero_exit",
            CliError::InvalidOutput => "invalid_output",
        }
    }
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for CliError {}

/// Fully resolved process invocation ready to spawn in an isolated process group / Job Object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliInvocation {
    pub program: String,
    pub args: Vec<String>,
    pub stdin_prompt: String,
    pub output_format: CliOutputFormat,
    pub env: Vec<(String, String)>,
}

/// Minimal host environment allowlist passed to external CLI processes.
///
/// Explicitly excludes API keys (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, etc.) and ASTAROT
/// internal environment variables while preserving system paths, proxy settings, and the CLI's
/// own local login state directories (`HOME`, `XDG_*`, `CODEX_HOME`, `CLAUDE_CONFIG_DIR`).
#[cfg(not(windows))]
const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
];

#[cfg(windows)]
const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "Path",
    "PATHEXT",
    "SystemRoot",
    "ComSpec",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "HOMEDRIVE",
    "HOMEPATH",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
];

/// Filters an iterator of `(key, value)` environment pairs to [`ENV_ALLOWLIST`].
pub fn filter_env<I>(vars: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    vars.into_iter()
        .filter(|(key, _)| {
            #[cfg(windows)]
            {
                ENV_ALLOWLIST.iter().any(|allowed| allowed.eq_ignore_ascii_case(key))
            }
            #[cfg(not(windows))]
            {
                ENV_ALLOWLIST.iter().any(|allowed| *allowed == key)
            }
        })
        .collect()
}

/// Builds the complete command, arguments, stdin prompt, and filtered environment for one
/// translation invocation.
pub fn build_invocation(
    config: &CliConfig,
    empty_working_dir: &Path,
    source: Option<&str>,
    target: &str,
    text: &str,
    history: &[HistoryItem],
    custom_instructions: Option<&str>,
) -> Result<CliInvocation, CliError> {
    let program = config.effective_executable().to_string();
    if program.is_empty() {
        return Err(CliError::NotFound);
    }

    let model = config.model.trim();
    let mut args = Vec::new();
    match config.preset {
        CliPreset::Codex => {
            // Verified non-interactive, read-only, config-isolated Codex CLI invocation.
            args.push("exec".into());
            args.push("--ephemeral".into());
            args.push("--skip-git-repo-check".into());
            args.push("-s".into());
            args.push("read-only".into());
            args.push("-C".into());
            args.push(empty_working_dir.to_string_lossy().into_owned());
            args.push("--ignore-user-config".into());
            args.push("-c".into());
            args.push("approval_policy=\"never\"".into());
            args.push("-c".into());
            args.push(format!("model_reasoning_effort=\"{}\"", config.effort.as_str()));
            args.push("--color".into());
            args.push("never".into());
            args.push("--json".into());
            if !model.is_empty() {
                args.push("-m".into());
                args.push(model.into());
            }
            // Read prompt from stdin (`-`), never from command-line arguments.
            args.push("-".into());
        }
        CliPreset::Claude => {
            // Verified non-interactive Claude Code invocation without `--bare` (which would
            // disable subscription OAuth/keychain login).
            args.push("-p".into());
            args.push("--restricted".into());
            args.push("--tools".into());
            args.push(String::new());
            args.push("--strict-mcp-config".into());
            args.push("--disable-slash-commands".into());
            args.push("--no-session-persistence".into());
            args.push("--effort".into());
            args.push(config.effort.as_str().into());
            args.push("--output-format".into());
            args.push("json".into());
            if !model.is_empty() {
                args.push("--model".into());
                args.push(model.into());
            }
        }
        CliPreset::Custom => {
            args.extend(config.args.iter().cloned());
        }
    }

    let stdin_prompt = prompt::harness_prompt(
        text,
        source.unwrap_or("auto"),
        target,
        history,
        &[],
        custom_instructions.unwrap_or(""),
    )
    .combined();
    let env = filter_env(std::env::vars());
    Ok(CliInvocation {
        program,
        args,
        stdin_prompt,
        output_format: config.effective_output_format(),
        env,
    })
}

/// Outcome of parsing one JSONL event line emitted by `codex exec --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodexEvent {
    /// Final translation text from `agent_message`; caller may return immediately.
    Text(String),
    /// Any tool/command/MCP execution event; caller must abort the child process immediately.
    ToolCall,
    AuthError,
    RateLimited,
    Error,
    Ignore,
}

fn is_tool_item_type(item_type: &str) -> bool {
    matches!(
        item_type,
        "command_execution"
            | "mcp_tool_call"
            | "file_change"
            | "web_search"
            | "function_call"
            | "tool_use"
            | "tool_call"
            | "local_shell_call"
    )
}

/// Classifies a short error text into `AuthFailed`, `RateLimited`, or `None` without retaining it.
pub fn classify_error_hint(text: &str) -> Option<CliError> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("too many requests")
        || lower.contains("usage limit")
        || lower.contains("usage_limit")
        || lower.contains("quota")
    {
        return Some(CliError::RateLimited);
    }
    if lower.contains("401")
        || lower.contains("403")
        || lower.contains("unauthorized")
        || lower.contains("not logged in")
        || lower.contains("login required")
        || lower.contains("authentication")
        || lower.contains("invalid_token")
        || lower.contains("expired")
        || lower.contains("sign in")
    {
        return Some(CliError::AuthFailed);
    }
    None
}

/// Parses a single JSONL line from `codex exec --json`.
pub fn parse_codex_jsonl_line(line: &str) -> CodexEvent {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return CodexEvent::Ignore;
    }
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return CodexEvent::Ignore;
    };
    let event_type = val.get("type").and_then(Value::as_str).unwrap_or("");
    match event_type {
        "item.started" | "item.updated" | "item.completed" => {
            let item = val.get("item");
            let item_type = item.and_then(|i| i.get("type")).and_then(Value::as_str).unwrap_or("");
            if is_tool_item_type(item_type) {
                return CodexEvent::ToolCall;
            }
            if event_type == "item.completed" && matches!(item_type, "agent_message" | "message") {
                if let Some(text) = extract_codex_item_text(item.unwrap()) {
                    let clean = text.trim();
                    if !clean.is_empty() {
                        return CodexEvent::Text(clean.to_string());
                    }
                }
            }
            CodexEvent::Ignore
        }
        "error" | "turn.failed" => {
            let msg = val
                .get("message")
                .and_then(Value::as_str)
                .or_else(|| val.get("error").and_then(|e| e.get("message")).and_then(Value::as_str))
                .unwrap_or("");
            match classify_error_hint(msg) {
                Some(CliError::AuthFailed) => CodexEvent::AuthError,
                Some(CliError::RateLimited) => CodexEvent::RateLimited,
                _ => CodexEvent::Error,
            }
        }
        _ => CodexEvent::Ignore,
    }
}

fn extract_codex_item_text(item: &Value) -> Option<String> {
    if let Some(text) = item.get("text").and_then(Value::as_str) {
        return Some(text.to_string());
    }
    if let Some(parts) = item.get("content").and_then(Value::as_array) {
        let mut out = String::new();
        for part in parts {
            if let Some(t) = part.get("text").and_then(Value::as_str) {
                out.push_str(t);
            }
        }
        if !out.is_empty() {
            return Some(out);
        }
    }
    None
}

/// Parses stdout from `claude -p ... --output-format json`.
pub fn parse_claude_json(stdout: &[u8]) -> Result<String, CliError> {
    let text = std::str::from_utf8(stdout).map_err(|_| CliError::InvalidOutput)?.trim();
    if text.is_empty() {
        return Err(CliError::EmptyOutput);
    }
    let parsed: Value = serde_json::from_str(text).map_err(|_| CliError::InvalidOutput)?;
    // Reject if any tool calls or permission denials occurred.
    if let Some(denials) = parsed.get("permission_denials").and_then(Value::as_array) {
        if !denials.is_empty() {
            return Err(CliError::ToolCallRejected);
        }
    }
    if parsed.get("is_error").and_then(Value::as_bool) == Some(true) {
        let hint = parsed
            .get("result")
            .and_then(Value::as_str)
            .or_else(|| parsed.get("error").and_then(Value::as_str))
            .unwrap_or("");
        return Err(classify_error_hint(hint).unwrap_or(CliError::NonZeroExit));
    }
    let result = parsed
        .get("result")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(CliError::EmptyOutput)?;
    Ok(result.to_string())
}

/// Parses plain stdout from a custom CLI translator.
pub fn parse_plain(stdout: &[u8]) -> Result<String, CliError> {
    let text = std::str::from_utf8(stdout).map_err(|_| CliError::InvalidOutput)?.trim();
    if text.is_empty() {
        return Err(CliError::EmptyOutput);
    }
    Ok(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn official_presets_exclude_agy_and_validate_exact_names() {
        assert_eq!(CliPreset::parse("codex"), Some(CliPreset::Codex));
        assert_eq!(CliPreset::parse("claude"), Some(CliPreset::Claude));
        assert_eq!(CliPreset::parse("custom"), Some(CliPreset::Custom));
        assert_eq!(CliPreset::parse("agy"), None);
        assert_eq!(CliPreset::parse("antigravity"), None);
        assert!(!CliPreset::ALL.contains(&"agy"));
    }

    #[test]
    fn codex_preset_uses_verified_isolated_flags_and_passes_prompt_on_stdin_only() {
        let cfg = CliConfig {
            preset: CliPreset::Codex,
            model: "gpt-6.1-terra".into(),
            effort: CliEffort::Low,
            ..CliConfig::default()
        };
        let dir = PathBuf::from("/tmp/empty-test-dir");
        let inv = build_invocation(&cfg, &dir, Some("Japanese"), "English", "秘密の文", &[], Some("Keep casual")).unwrap();
        assert_eq!(inv.program, "codex");
        assert_eq!(inv.output_format, CliOutputFormat::CodexJsonl);
        assert!(inv.args.contains(&"exec".to_string()));
        assert!(inv.args.contains(&"--ephemeral".to_string()));
        assert!(inv.args.contains(&"--skip-git-repo-check".to_string()));
        assert!(inv.args.contains(&"read-only".to_string()));
        assert!(inv.args.contains(&"--ignore-user-config".to_string()));
        assert!(inv.args.contains(&"approval_policy=\"never\"".to_string()));
        assert!(inv.args.contains(&"model_reasoning_effort=\"low\"".to_string()));
        assert!(inv.args.contains(&"--json".to_string()));
        assert!(inv.args.contains(&"gpt-6.1-terra".to_string()));
        assert_eq!(inv.args.last().map(String::as_str), Some("-"));
        // User text must never appear in argv.
        assert!(!inv.args.iter().any(|a| a.contains("秘密の文")));
        assert!(inv.stdin_prompt.contains("Do NOT call any tools"));
        assert!(inv.stdin_prompt.contains("Keep casual"));
        assert!(inv.stdin_prompt.contains("<source_text>\n秘密の文\n</source_text>"));
    }

    #[test]
    fn claude_preset_disables_tools_and_never_passes_bare() {
        let cfg = CliConfig {
            preset: CliPreset::Claude,
            effort: CliEffort::Low,
            model: "sonnet".into(),
            ..CliConfig::default()
        };
        let dir = PathBuf::from("/tmp/empty-test-dir");
        let inv = build_invocation(&cfg, &dir, Some("Japanese"), "English", "こんにちは", &[], None).unwrap();
        assert_eq!(inv.program, "claude");
        assert_eq!(inv.output_format, CliOutputFormat::ClaudeJson);
        assert!(inv.args.contains(&"-p".to_string()));
        assert!(inv.args.contains(&"--restricted".to_string()));
        assert!(inv.args.contains(&"--tools".to_string()));
        assert!(inv.args.contains(&"--strict-mcp-config".to_string()));
        assert!(inv.args.contains(&"--disable-slash-commands".to_string()));
        assert!(inv.args.contains(&"--no-session-persistence".to_string()));
        assert!(inv.args.contains(&"--output-format".to_string()));
        assert!(inv.args.contains(&"json".to_string()));
        assert!(!inv.args.iter().any(|a| a == "--bare"), "--bare breaks subscription OAuth auth");
        assert!(!inv.args.iter().any(|a| a.contains("こんにちは")));
    }

    #[test]
    fn env_filter_strips_api_keys_and_keeps_minimal_allowlist() {
        let vars = vec![
            ("PATH".into(), "/usr/bin".into()),
            ("HOME".into(), "/home/test".into()),
            ("USERPROFILE".into(), "C:\\Users\\test".into()),
            ("CODEX_HOME".into(), "/home/test/.codex".into()),
            ("OPENAI_API_KEY".into(), "sk-secret".into()),
            ("ANTHROPIC_API_KEY".into(), "sk-ant-secret".into()),
            ("GEMINI_API_KEY".into(), "gem-secret".into()),
            ("DEEPL_API_KEY".into(), "deepl-secret".into()),
            ("ASTAROT_INTERNAL_SECRET".into(), "hidden".into()),
        ];
        let kept = filter_env(vars);
        let keys: Vec<&str> = kept.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"PATH"));
        #[cfg(windows)]
        assert!(keys.contains(&"USERPROFILE"));
        #[cfg(not(windows))]
        assert!(keys.contains(&"HOME"));
        assert!(keys.contains(&"CODEX_HOME"));
        assert!(!keys.contains(&"OPENAI_API_KEY"));
        assert!(!keys.contains(&"ANTHROPIC_API_KEY"));
        assert!(!keys.contains(&"GEMINI_API_KEY"));
        assert!(!keys.contains(&"DEEPL_API_KEY"));
        assert!(!keys.contains(&"ASTAROT_INTERNAL_SECRET"));
    }

    #[test]
    fn codex_jsonl_parser_extracts_agent_message_and_rejects_tool_calls() {
        assert_eq!(
            parse_codex_jsonl_line(r#"{"type":"thread.started","thread_id":"t1"}"#),
            CodexEvent::Ignore
        );
        assert_eq!(
            parse_codex_jsonl_line(r#"{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"Hello world"}}"#),
            CodexEvent::Text("Hello world".into())
        );
        assert_eq!(
            parse_codex_jsonl_line(r#"{"type":"item.started","item":{"id":"i2","type":"command_execution","command":"ls"}}"#),
            CodexEvent::ToolCall
        );
        assert_eq!(
            parse_codex_jsonl_line(r#"{"type":"item.completed","item":{"id":"i3","type":"mcp_tool_call"}}"#),
            CodexEvent::ToolCall
        );
        assert_eq!(
            parse_codex_jsonl_line(r#"{"type":"turn.failed","error":{"message":"HTTP 429 rate limit exceeded"}}"#),
            CodexEvent::RateLimited
        );
        assert_eq!(
            parse_codex_jsonl_line(r#"{"type":"error","message":"401 unauthorized: please sign in"}"#),
            CodexEvent::AuthError
        );
    }

    #[test]
    fn claude_json_parser_handles_success_tool_denial_and_errors() {
        assert_eq!(
            parse_claude_json(br#"{"type":"result","is_error":false,"result":"  Hi there  "}"#),
            Ok("Hi there".into())
        );
        assert_eq!(
            parse_claude_json(br#"{"type":"result","is_error":false,"result":"ok","permission_denials":[{"tool":"Bash"}]}"#),
            Err(CliError::ToolCallRejected)
        );
        assert_eq!(
            parse_claude_json(br#"{"type":"result","is_error":true,"result":"Not logged in. Please run claude login."}"#),
            Err(CliError::AuthFailed)
        );
        assert_eq!(
            parse_claude_json(br#"{"type":"result","is_error":true,"result":"Usage limit reached (429)"}"#),
            Err(CliError::RateLimited)
        );
    }
}
