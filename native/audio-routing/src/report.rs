//! Where diagnostics go.
//!
//! The Python backend writes `printLog` lines, `errorLogging` tracebacks and
//! `report_error_code` telemetry. Here the host application supplies a [`Reporter`];
//! the crate only ever passes it fixed messages and error codes, never device
//! payloads, text or audio. Why a failure happened goes through the process-wide sink of
//! `astarot-error-codes` ([`astarot_error_codes::report_cause`], #1796), as it does from every
//! crate below the core, unless the host's reporter sends it elsewhere ([`Reporter::diagnostic`]).

use crate::error::Error;
use astarot_error_codes::DiagnosticCause;
use std::sync::{Arc, OnceLock, RwLock};

pub trait Reporter: Send + Sync {
    /// A diagnostic line (`printLog`).
    fn log(&self, message: &str);
    /// An unexpected failure, by code (`errorLogging`).
    fn error(&self, code: &str) {
        self.log(code);
    }
    /// A telemetry error code (`report_error_code`).
    fn report_error_code(&self, code: &str) {
        let _ = code;
    }
    /// A user-visible feature failed (`report_failure`): feature and code only.
    fn report_failure(&self, feature: &str, code: &str) {
        let _ = (feature, code);
    }
    /// A failure shown by `code`, and why it happened (#1350): fixed names and numbers only. It
    /// goes through the process-wide sink of `astarot-error-codes` (#1796) unless the host's
    /// reporter sends it elsewhere.
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
        astarot_error_codes::report_cause(code, cause);
    }
}

/// Writes log lines to standard error.
#[derive(Debug, Default)]
pub struct StderrReporter;

impl Reporter for StderrReporter {
    fn log(&self, message: &str) {
        eprintln!("{message}");
    }
}

fn slot() -> &'static RwLock<Arc<dyn Reporter>> {
    static SLOT: OnceLock<RwLock<Arc<dyn Reporter>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(Arc::new(StderrReporter)))
}

/// Replace the process-wide reporter: the one a part made without a reporter of its own reports
/// through (the Windows source bridge of the voice changer).
pub fn set_reporter(reporter: Arc<dyn Reporter>) {
    *slot().write().unwrap_or_else(|e| e.into_inner()) = reporter;
}

/// The process-wide reporter.
pub fn reporter() -> Arc<dyn Reporter> {
    slot().read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Tells the diagnostic log that `error` is shown as `shown`, a code of the caller's own, and
/// why: the error's own code under `origin`, with the number its cause holds. Without this the
/// error's code was lost when a caller showed its own (#1350). It is written through the
/// process-wide sink of `astarot-error-codes` (#1796).
pub fn shown_as(origin: &'static str, shown: &str, error: &Error) {
    astarot_error_codes::report_cause(shown, &cause_of(origin, error));
}

/// The cause [`shown_as`] logs: `origin: <the error's code>`, and the number of the error's own
/// cause. Another crate's speech code is named `reported_speech`, since only this crate's codes
/// are fixed names.
pub fn cause_of(origin: &'static str, error: &Error) -> DiagnosticCause {
    let cause = DiagnosticCause::new(origin, error.own().map_or("reported_speech", |code| code.as_str()));
    match error.cause().and_then(DiagnosticCause::detail) {
        Some(detail) => cause.with(detail),
        None => cause,
    }
}
