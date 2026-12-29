//! Experimental external CLI translation provider (`External_CLI`).
//!
//! Security and isolation boundaries:
//! - Gated behind `EXPERIMENTAL_FEATURES.external_cli_translation` (default `false`) AND explicit
//!   `EXTERNAL_CLI_TRANSLATION.consent_confirmed` (`false` by default).
//! - Own speech only (`TextSource::Mic` / `TextSource::Chat`); `Speaker` and `Ocr` return
//!   `Attempt::OwnSpeechOnly` without ever spawning a child process.
//! - 1 translation = 1 short-lived isolated process:
//!   - Fresh empty temporary working directory (`0o700` on Unix), deleted on completion.
//!   - Minimal allowlisted environment (`env_clear()` + allowlist); never passes API keys and
//!     never reads, stores, or proxies CLI OAuth tokens.
//!   - Linux: new process group (`setpgid(0, 0)`), `PR_SET_PDEATHSIG(SIGKILL)`,
//!     `PR_SET_NO_NEW_PRIVS`, best-effort seccomp denying `setsid`/`setpgid`, and group `SIGKILL`.
//!   - Windows: `astarot_ops::process::OwnedChild` (kill-on-close Job Object, no console window).
//! - Fixed safety-wrapped prompt on stdin only (never in argv).
//! - Concurrency capped at [`MAX_CONCURRENT`] (2), timeout 5–60 s (default 15 s), Stop All
//!   cancels and kills active child processes immediately (CT-17), zero auto-retry, and never logs
//!   user text, prompt, stdout, or stderr.

use crate::config::keys;
use crate::controller::messages::plan::node_values::TextSource;
use crate::controller::routes::{Builder, OPEN, WAIT};
use crate::controller::translation::Attempt;
use crate::controller::{Core, error, ok};
use crate::errors::{DiagnosticCause, UiErrorCode};
use crate::protocol::Reply;
use astarot_translation::cli::{
    self, CliConfig, CliError, CliInvocation, CliOutputFormat, CodexEvent,
};
use astarot_translation::http::Cancel;
use astarot_translation::prompt::HistoryItem;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

/// Engine identifier in `SELECTABLE_TRANSLATION_ENGINE_LIST` and `SELECTED_TRANSLATION_ENGINES`.
pub const EXTERNAL_CLI_ENGINE: &str = "External_CLI";

const MAX_CONCURRENT: usize = 2;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const KILL_REAP_WAIT: Duration = Duration::from_millis(500);
const MAX_JSON_STDOUT_BYTES: usize = 1024 * 1024;
const MAX_PLAIN_STDOUT_BYTES: usize = 64 * 1024;
const MAX_STDERR_BYTES: usize = 16 * 1024;

/// Shared runtime state for the external CLI provider.
pub(crate) struct CliState {
    active: AtomicUsize,
    cancel: Mutex<Cancel>,
}

impl CliState {
    pub(crate) fn new() -> Self {
        Self {
            active: AtomicUsize::new(0),
            cancel: Mutex::new(Cancel::new()),
        }
    }

    pub(crate) fn cancel_all(&self) {
        let mut guard = self.cancel.lock().unwrap_or_else(|e| e.into_inner());
        guard.cancel();
        *guard = Cancel::new();
    }

    pub(crate) fn stop_with(&self, stop_generation: &std::sync::atomic::AtomicU64) {
        let mut guard = self.cancel.lock().unwrap_or_else(|e| e.into_inner());
        stop_generation.fetch_add(1, Ordering::AcqRel);
        guard.cancel();
        *guard = Cancel::new();
    }

    fn cancel_for_generation(&self, stop_generation: &std::sync::atomic::AtomicU64, expected: u64) -> Option<Cancel> {
        let guard = self.cancel.lock().unwrap_or_else(|e| e.into_inner());
        (stop_generation.load(Ordering::Acquire) == expected).then(|| guard.clone())
    }

    fn current_cancel(&self) -> Cancel {
        self.cancel.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn try_acquire(&self) -> Option<ConcurrencyGuard<'_>> {
        let mut cur = self.active.load(Ordering::Acquire);
        loop {
            if cur >= MAX_CONCURRENT {
                return None;
            }
            match self.active.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(ConcurrencyGuard { state: self }),
                Err(next) => cur = next,
            }
        }
    }
}

struct ConcurrencyGuard<'a> {
    state: &'a CliState,
}

impl Drop for ConcurrencyGuard<'_> {
    fn drop(&mut self) {
        self.state.active.fetch_sub(1, Ordering::AcqRel);
    }
}

struct TempEmptyDir {
    path: PathBuf,
}

impl TempEmptyDir {
    fn create() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!("astarot-cli-{}", uuid::Uuid::new_v4()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempEmptyDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Platform-isolated child handle that kills the entire process group / Job Object on abort.
struct IsolatedChild {
    #[cfg(unix)]
    child: std::process::Child,
    #[cfg(windows)]
    child: astarot_ops::process::OwnedChild,
}

impl IsolatedChild {
    fn spawn(inv: &CliInvocation, empty_dir: &Path) -> Result<Self, CliError> {
        let mut cmd = Command::new(&inv.program);
        cmd.args(&inv.args)
            .current_dir(empty_dir)
            .env_clear()
            .envs(inv.env.iter().map(|(k, v)| (k, v)));
        // Under Linux AppImage, restore the host PATH without re-introducing GUI/AppImage vars.
        for (name, value) in astarot_app_identity::appimage::host_environment(|n| std::env::var(n).ok()) {
            if name == "PATH" {
                match value {
                    Some(v) => {
                        cmd.env("PATH", v);
                    }
                    None => {
                        cmd.env_remove("PATH");
                    }
                }
            }
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let parent_pid = std::process::id() as libc::pid_t;
            // Runs between fork and exec: only async-signal-safe calls.
            unsafe {
                cmd.pre_exec(move || {
                    // Own process group so `kill(-pid, SIGKILL)` terminates all grandchildren.
                    if libc::setpgid(0, 0) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    #[cfg(target_os = "linux")]
                    {
                        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                            return Err(io::Error::last_os_error());
                        }
                        if libc::getppid() != parent_pid {
                            return Err(io::Error::from_raw_os_error(libc::ESRCH));
                        }
                        // Prevent privilege escalation and enable unprivileged seccomp.
                        let _ = libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                        install_process_group_seccomp();
                    }
                    #[cfg(not(target_os = "linux"))]
                    let _ = parent_pid;
                    Ok(())
                });
            }
            match cmd.spawn() {
                Ok(child) => Ok(Self { child }),
                Err(err) if err.kind() == io::ErrorKind::NotFound => Err(CliError::NotFound),
                Err(_) => Err(CliError::SpawnFailed),
            }
        }

        #[cfg(windows)]
        {
            match astarot_ops::process::OwnedChild::spawn(cmd) {
                Ok(child) => Ok(Self { child }),
                Err(err) if err.kind() == io::ErrorKind::NotFound => Err(CliError::NotFound),
                Err(_) => Err(CliError::SpawnFailed),
            }
        }
    }

    fn take_stdin(&mut self) -> Option<std::process::ChildStdin> {
        #[cfg(unix)]
        {
            self.child.stdin.take()
        }
        #[cfg(windows)]
        {
            self.child.take_stdin()
        }
    }

    fn take_stdout(&mut self) -> Option<std::process::ChildStdout> {
        #[cfg(unix)]
        {
            self.child.stdout.take()
        }
        #[cfg(windows)]
        {
            self.child.take_stdout()
        }
    }

    fn take_stderr(&mut self) -> Option<std::process::ChildStderr> {
        #[cfg(unix)]
        {
            self.child.stderr.take()
        }
        #[cfg(windows)]
        {
            self.child.take_stderr()
        }
    }

    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    fn kill_and_reap(&mut self) {
        #[cfg(unix)]
        {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            let pid = self.child.id() as libc::pid_t;
            if pid > 0 {
                unsafe {
                    // Kill entire process group first so grandchildren cannot survive.
                    libc::kill(-pid, libc::SIGKILL);
                }
            }
            let _ = self.child.kill();
            let deadline = Instant::now() + KILL_REAP_WAIT;
            while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(POLL_INTERVAL);
            }
        }
        #[cfg(windows)]
        {
            self.child.kill_and_reap(KILL_REAP_WAIT);
        }
    }
}

impl Drop for IsolatedChild {
    fn drop(&mut self) {
        self.kill_and_reap();
    }
}

/// Best-effort Linux BPF seccomp filter returning `EPERM` on `setsid` and `setpgid` so the child
/// cannot escape the process group that [`IsolatedChild::kill_and_reap`] terminates.
#[cfg(target_os = "linux")]
unsafe fn install_process_group_seccomp() {
    #[cfg(target_arch = "x86_64")]
    const AUDIT_ARCH: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const AUDIT_ARCH: u32 = 0xC000_00B7;

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        #[repr(C)]
        struct SockFilter {
            code: u16,
            jt: u8,
            jf: u8,
            k: u32,
        }
        #[repr(C)]
        struct SockFprog {
            len: u16,
            filter: *const SockFilter,
        }

        const BPF_LD_W_ABS: u16 = 0x20;
        const BPF_JMP_JEQ_K: u16 = 0x15;
        const BPF_RET_K: u16 = 0x06;
        const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
        const SECCOMP_RET_ERRNO_EPERM: u32 = 0x0005_0000 | (libc::EPERM as u32);
        const OFFSET_NR: u32 = 0;
        const OFFSET_ARCH: u32 = 4;

        let filter = [
            SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: OFFSET_ARCH },
            SockFilter { code: BPF_JMP_JEQ_K, jt: 1, jf: 0, k: AUDIT_ARCH },
            SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW },
            SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: OFFSET_NR },
            SockFilter { code: BPF_JMP_JEQ_K, jt: 2, jf: 0, k: libc::SYS_setsid as u32 },
            SockFilter { code: BPF_JMP_JEQ_K, jt: 1, jf: 0, k: libc::SYS_setpgid as u32 },
            SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW },
            SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ERRNO_EPERM },
        ];
        let prog = SockFprog {
            len: filter.len() as u16,
            filter: filter.as_ptr(),
        };
        // Best-effort: restricted containers may return EINVAL/EPERM; `setpgid` + `PR_SET_PDEATHSIG`
        // + group SIGKILL remain active regardless.
        let _ = unsafe {
            libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER as libc::c_ulong,
                &prog as *const SockFprog as libc::c_ulong,
                0,
                0,
            )
        };
    }
}

fn read_capped(mut reader: impl Read, limit: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = reader.read(&mut buf) {
        if n == 0 {
            break;
        }
        let room = limit.saturating_sub(out.len());
        if room > 0 {
            out.extend_from_slice(&buf[..n.min(room)]);
        }
    }
    out
}

/// Runs a single isolated external CLI process and returns the translated text or a fixed
/// [`CliError`]. Zero auto-retry; never logs user text, stdout, or stderr.
pub(crate) fn run_cli_translation(
    config: &CliConfig,
    source: Option<&str>,
    target: &str,
    text: &str,
    history: &[HistoryItem],
    custom_instructions: Option<&str>,
    cancel: &Cancel,
) -> Result<String, CliError> {
    if cancel.is_cancelled() {
        return Err(CliError::Cancelled);
    }
    let empty_dir = TempEmptyDir::create().map_err(|_| CliError::SpawnFailed)?;
    let inv = cli::build_invocation(
        config,
        empty_dir.path(),
        source,
        target,
        text,
        history,
        custom_instructions,
    )?;
    let timeout = Duration::from_secs(config.clamped_timeout_secs());
    let deadline = Instant::now() + timeout;

    let mut child = IsolatedChild::spawn(&inv, empty_dir.path())?;

    // Write prompt to stdin on a helper thread so large prompts cannot deadlock the pipe.
    if let Some(mut stdin) = child.take_stdin() {
        let payload = inv.stdin_prompt.into_bytes();
        let _ = std::thread::Builder::new()
            .name("astarot-cli-stdin".into())
            .spawn(move || {
                let _ = stdin.write_all(&payload);
                drop(stdin);
            });
    }

    // Drain stderr capped at MAX_STDERR_BYTES (used only for fixed error classification, never logged).
    let (stderr_tx, stderr_rx) = mpsc::channel();
    if let Some(stderr) = child.take_stderr() {
        let _ = std::thread::Builder::new()
            .name("astarot-cli-stderr".into())
            .spawn(move || {
                let bytes = read_capped(stderr, MAX_STDERR_BYTES);
                let _ = stderr_tx.send(bytes);
            });
    } else {
        let _ = stderr_tx.send(Vec::new());
    }

    let stdout = child.take_stdout().ok_or(CliError::SpawnFailed)?;

    match inv.output_format {
        CliOutputFormat::CodexJsonl => {
            let (ev_tx, ev_rx) = mpsc::channel::<Option<CodexEvent>>();
            let _ = std::thread::Builder::new()
                .name("astarot-cli-stdout".into())
                .spawn(move || {
                    let reader = BufReader::new(stdout);
                    for line in reader.lines() {
                        match line {
                            Ok(l) => {
                                let ev = cli::parse_codex_jsonl_line(&l);
                                if !matches!(ev, CodexEvent::Ignore) && ev_tx.send(Some(ev)).is_err() {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let _ = ev_tx.send(None);
                });

            let mut last_error: Option<CliError> = None;
            loop {
                if cancel.is_cancelled() {
                    child.kill_and_reap();
                    return Err(CliError::Cancelled);
                }
                let now = Instant::now();
                if now >= deadline {
                    child.kill_and_reap();
                    return Err(CliError::Timeout);
                }
                let wait = (deadline - now).min(POLL_INTERVAL);
                match ev_rx.recv_timeout(wait) {
                    Ok(Some(CodexEvent::Text(translated))) => {
                        // Return immediately upon `item.completed` (`agent_message`) and clean up
                        // the remaining exit tail cleanly.
                        child.kill_and_reap();
                        return Ok(translated);
                    }
                    Ok(Some(CodexEvent::ToolCall)) => {
                        child.kill_and_reap();
                        return Err(CliError::ToolCallRejected);
                    }
                    Ok(Some(CodexEvent::AuthError)) => {
                        last_error = Some(CliError::AuthFailed);
                    }
                    Ok(Some(CodexEvent::RateLimited)) => {
                        last_error = Some(CliError::RateLimited);
                    }
                    Ok(Some(CodexEvent::Error)) => {
                        last_error.get_or_insert(CliError::NonZeroExit);
                    }
                    Ok(Some(CodexEvent::Ignore)) => {}
                    Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }

            // Stream ended without an `agent_message`: wait briefly for exit status and classify.
            let status = wait_exit_until(&mut child, deadline, cancel)?;
            if let Some(err) = last_error {
                return Err(err);
            }
            let stderr_bytes = stderr_rx.recv_timeout(Duration::from_millis(100)).unwrap_or_default();
            if let Some(classified) = classify_stderr(&stderr_bytes) {
                return Err(classified);
            }
            if !status.success() {
                return Err(CliError::NonZeroExit);
            }
            Err(CliError::EmptyOutput)
        }
        CliOutputFormat::ClaudeJson | CliOutputFormat::Plain => {
            let limit = if inv.output_format == CliOutputFormat::ClaudeJson {
                MAX_JSON_STDOUT_BYTES
            } else {
                MAX_PLAIN_STDOUT_BYTES
            };
            let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
            let _ = std::thread::Builder::new()
                .name("astarot-cli-stdout".into())
                .spawn(move || {
                    let bytes = read_capped(stdout, limit);
                    let _ = out_tx.send(bytes);
                });

            let status = wait_exit_until(&mut child, deadline, cancel)?;
            let stdout_bytes = out_rx.recv_timeout(Duration::from_millis(250)).unwrap_or_default();
            let stderr_bytes = stderr_rx.recv_timeout(Duration::from_millis(100)).unwrap_or_default();

            if inv.output_format == CliOutputFormat::ClaudeJson {
                // Claude Code may emit structured JSON (`is_error: true`) even on non-zero exit.
                return match cli::parse_claude_json(&stdout_bytes) {
                    Ok(text) if status.success() => Ok(text),
                    Err(err @ (CliError::AuthFailed | CliError::RateLimited | CliError::ToolCallRejected)) => {
                        Err(err)
                    }
                    _ if !status.success() => {
                        Err(classify_stderr(&stderr_bytes).unwrap_or(CliError::NonZeroExit))
                    }
                    Ok(text) => Ok(text),
                    Err(err) => Err(err),
                };
            }

            if !status.success() {
                if let Some(classified) = classify_stderr(&stderr_bytes) {
                    return Err(classified);
                }
                return Err(CliError::NonZeroExit);
            }
            cli::parse_plain(&stdout_bytes)
        }
    }
}

fn wait_exit_until(
    child: &mut IsolatedChild,
    deadline: Instant,
    cancel: &Cancel,
) -> Result<ExitStatus, CliError> {
    loop {
        if cancel.is_cancelled() {
            child.kill_and_reap();
            return Err(CliError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    child.kill_and_reap();
                    return Err(CliError::Timeout);
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(_) => {
                child.kill_and_reap();
                return Err(CliError::NonZeroExit);
            }
        }
    }
}

fn classify_stderr(stderr: &[u8]) -> Option<CliError> {
    let text = String::from_utf8_lossy(stderr);
    cli::classify_error_hint(&text)
}

fn cli_cause(err: CliError) -> DiagnosticCause {
    DiagnosticCause::new("translation.external_cli", err.reason())
}

fn map_cli_error_to_ui_code(err: CliError) -> UiErrorCode {
    match err {
        CliError::Disabled => UiErrorCode::ExternalCliDisabled,
        CliError::ConsentRequired => UiErrorCode::ExternalCliConsentRequired,
        CliError::NotFound => UiErrorCode::ExternalCliNotFound,
        CliError::AuthFailed => UiErrorCode::ExternalCliAuthFailed,
        CliError::RateLimited => UiErrorCode::ExternalCliRateLimited,
        CliError::Timeout => UiErrorCode::ExternalCliTimeout,
        CliError::ToolCallRejected => UiErrorCode::ExternalCliToolCallRejected,
        CliError::SpawnFailed
        | CliError::Cancelled
        | CliError::Busy
        | CliError::EmptyOutput
        | CliError::NonZeroExit
        | CliError::InvalidOutput => UiErrorCode::ExternalCliFailed,
    }
}

impl Core {
    /// Whether the experimental external CLI translator is enabled, consented, and has an executable.
    pub(crate) fn external_cli_configured(&self) -> bool {
        if !self.config().read(keys::EXPERIMENTAL_FEATURES).external_cli_translation_enabled() {
            return false;
        }
        let cfg = self.config().read(keys::EXTERNAL_CLI_TRANSLATION).0;
        cfg.consent_confirmed && !cfg.effective_executable().is_empty()
    }

    pub(crate) fn sync_external_cli_availability(&self) {
        let available = self.external_cli_configured();
        if !available {
            self.translation.cli.cancel_all();
        }
        self.set_engine_status(EXTERNAL_CLI_ENGINE, available);
        self.update_translation_engine_and_list();
    }

    /// Executes one external CLI translation for own speech (`Mic` / `Chat`) only.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attempt_external_cli(
        &self,
        source_kind: TextSource,
        source: &str,
        target: &str,
        text: &str,
        history: &[HistoryItem],
        custom_instructions: Option<&str>,
        stop_generation: u64,
    ) -> Attempt {
        // Hard guard: external CLI translation is strictly limited to own speech (Mic / Chat).
        if !source_kind.is_own_speech() {
            return Attempt::OwnSpeechOnly;
        }
        if !self.config().read(keys::EXPERIMENTAL_FEATURES).external_cli_translation_enabled() {
            self.log().diagnostic(UiErrorCode::ExternalCliDisabled, &cli_cause(CliError::Disabled));
            return Attempt::Failed;
        }
        let cfg = self.config().read(keys::EXTERNAL_CLI_TRANSLATION).0;
        if !cfg.consent_confirmed {
            self.log().diagnostic(UiErrorCode::ExternalCliConsentRequired, &cli_cause(CliError::ConsentRequired));
            return Attempt::Failed;
        }
        let Some(_slot) = self.translation.cli.try_acquire() else {
            self.step("External CLI: concurrency limit reached; skipping without retry");
            self.log().diagnostic(UiErrorCode::ExternalCliFailed, &cli_cause(CliError::Busy));
            return Attempt::Failed;
        };

        let Some(cancel) = self.translation.cli.cancel_for_generation(&self.translation.stop_generation, stop_generation) else {
            return Attempt::Failed;
        };
        let own_history: Vec<HistoryItem> = history
            .iter()
            .filter(|item| matches!(item.source.as_str(), "mic" | "chat"))
            .cloned()
            .collect();
        let started = Instant::now();
        match run_cli_translation(&cfg, Some(source), target, text, &own_history, custom_instructions, &cancel) {
            Ok(translated) => {
                self.step_with(
                    "External CLI: translation succeeded",
                    &json!({
                        "preset": cfg.preset.as_str(),
                        "elapsed_ms": started.elapsed().as_millis() as u64,
                    }),
                );
                Attempt::Text(translated)
            }
            Err(CliError::Cancelled) => {
                self.step("External CLI: cancelled");
                Attempt::Failed
            }
            Err(err) => {
                let code = map_cli_error_to_ui_code(err);
                self.step_with(
                    "External CLI: translation failed",
                    &json!({
                        "preset": cfg.preset.as_str(),
                        "reason": err.reason(),
                        "elapsed_ms": started.elapsed().as_millis() as u64,
                    }),
                );
                self.log().diagnostic(code, &cli_cause(err));
                Attempt::Failed
            }
        }
    }

    fn external_cli_status_json(&self) -> Value {
        let experimental_enabled = self.config().read(keys::EXPERIMENTAL_FEATURES).external_cli_translation_enabled();
        let cfg = self.config().read(keys::EXTERNAL_CLI_TRANSLATION).0;
        let configured = experimental_enabled && cfg.consent_confirmed && !cfg.effective_executable().is_empty();
        json!({
            "experimental_enabled": experimental_enabled,
            "consent_confirmed": cfg.consent_confirmed,
            "configured": configured,
            "preset": cfg.preset.as_str(),
            "executable": cfg.effective_executable(),
            "output_format": cfg.effective_output_format().as_str(),
            "timeout_secs": cfg.clamped_timeout_secs(),
            "own_speech_only": true,
        })
    }

    pub(crate) fn set_external_cli_translation(&self, request: crate::protocol::input::settings_objects::ExternalCliTranslationRequest) -> Reply {
        use crate::protocol::input::settings_objects::ExternalCliTranslationRequest;
        let ExternalCliTranslationRequest::Valid(change) = request else {
            let ExternalCliTranslationRequest::Invalid(raw) = request else { unreachable!() };
            return error(UiErrorCode::ValidationConfigValueInvalid, raw);
        };
        let value = change.to_value();
        match self.config().set("EXTERNAL_CLI_TRANSLATION", value.clone()) {
            Ok(stored) => {
                self.sync_external_cli_availability();
                ok(stored)
            }
            Err(_) => error(UiErrorCode::ValidationConfigValueInvalid, value),
        }
    }

    pub(crate) fn test_external_cli_translation(&self) -> Reply {
        if !self.config().read(keys::EXPERIMENTAL_FEATURES).external_cli_translation_enabled() {
            return error(UiErrorCode::ExternalCliDisabled, Value::Null);
        }
        let cfg = self.config().read(keys::EXTERNAL_CLI_TRANSLATION).0;
        if !cfg.consent_confirmed {
            return error(UiErrorCode::ExternalCliConsentRequired, Value::Null);
        }
        let Some(_slot) = self.translation.cli.try_acquire() else {
            return error(UiErrorCode::ExternalCliFailed, Value::Null);
        };
        let cancel = self.translation.cli.current_cancel();
        let started = Instant::now();
        match run_cli_translation(&cfg, Some("English"), "Japanese", "Hello", &[], None, &cancel) {
            Ok(_) => ok(json!({
                "ok": true,
                "elapsed_ms": started.elapsed().as_millis() as u64,
                "preset": cfg.preset.as_str(),
            })),
            Err(err) => {
                let code = map_cli_error_to_ui_code(err);
                self.log().diagnostic(code, &cli_cause(err));
                error(code, json!({ "reason": err.reason() }))
            }
        }
    }
}

pub(crate) fn add_cli_routes(b: &mut Builder) {
    b.get("/get/data/external_cli_translation", OPEN, keys::EXTERNAL_CLI_TRANSLATION);
    b.command("/set/data/external_cli_translation", WAIT, |core, request| core.set_external_cli_translation(request));
    b.with("/get/data/external_cli_status", OPEN, |core, _| ok(core.external_cli_status_json()));
    b.with("/run/test_external_cli_translation", WAIT, |core, _| core.test_external_cli_translation());
}
