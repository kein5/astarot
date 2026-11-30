//! Bounded diagnostics for repeated OCR failures, and the per-stage retry schedule
//! ([`ocr_failure.py`]).
//!
//! A failure streak logs the first occurrence in full, then at most one summary a minute,
//! and one line on recovery. Only why it failed is kept, as fixed names and numbers
//! ([`DiagnosticCause`], #1350), never frames, text or a library's message.
//!
//! [`ocr_failure.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_failure.py

use astarot_error_codes::{Detail, DiagnosticCause};
use std::fmt;
use std::sync::Arc;

/// Seconds between summaries of a repeating failure.
pub const FAILURE_SUMMARY_INTERVAL_SEC: f64 = 60.0;

/// Where diagnostics go. `error` stands for Python's `errorLogging()` (a traceback),
/// `info` for `printLog`. Neither ever receives recognised text or pixels.
pub trait Log: Send + Sync {
    fn error(&self, message: &str);
    fn info(&self, message: &str);
}

/// Writes to standard error.
pub struct StderrLog;

impl Log for StderrLog {
    fn error(&self, message: &str) {
        eprintln!("{message}");
    }
    fn info(&self, message: &str) {
        eprintln!("{message}");
    }
}

/// Seconds on a monotonic clock. Tests use a fake one.
pub trait Clock: Send + Sync {
    fn now(&self) -> f64;
}

pub struct MonotonicClock {
    start: std::time::Instant,
}

impl Default for MonotonicClock {
    fn default() -> Self {
        MonotonicClock { start: std::time::Instant::now() }
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> f64 {
        // Offset so that 0.0 keeps meaning "never" for the timestamps derived from it.
        1000.0 + self.start.elapsed().as_secs_f64()
    }
}

/// An error as the failure log keeps it: where it happened and why, as fixed names, and at most
/// one number ([`DiagnosticCause`]). Two failures are the same streak when their causes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure(DiagnosticCause);

impl Failure {
    /// `origin` names where (`ocr.capture.x11`), `reason` what failed (`get_image_failed`).
    pub const fn new(origin: &'static str, reason: &'static str) -> Self {
        Failure(DiagnosticCause::new(origin, reason))
    }

    pub const fn with(self, detail: Detail) -> Self {
        Failure(self.0.with(detail))
    }

    pub const fn cause(&self) -> &DiagnosticCause {
        &self.0
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl From<&crate::Error> for Failure {
    /// The variant and the kind of file, and an I/O error's number or kind: never the detail,
    /// which may quote a library's message with a path in it.
    fn from(error: &crate::Error) -> Self {
        match error {
            crate::Error::Io(error) => Failure(DiagnosticCause::io("ocr", "io", error)),
            crate::Error::Format { kind, .. } => Failure::new("ocr.format", name_of(kind)),
            crate::Error::Unsupported { kind, .. } => Failure::new("ocr.unsupported", name_of(kind)),
            crate::Error::Invalid(_) => Failure::new("ocr", "invalid_input"),
            crate::Error::Backend(_) => Failure::new("ocr", "backend"),
            crate::Error::ModelsMissing(_) => Failure::new("ocr", "models_missing"),
            crate::Error::ModelsInvalid(_) => Failure::new("ocr", "models_invalid"),
            crate::Error::Capture(_) => Failure::new("ocr", "capture_failed"),
        }
    }
}

/// The kind of a file as a name a log may hold.
fn name_of(kind: &'static str) -> &'static str {
    match kind {
        "ONNX model" => "onnx_model",
        "PNG" => "png",
        other => other,
    }
}

/// One operation's failure streak (`OcrFailureLog`).
pub struct FailureLog {
    origin: String,
    log: Arc<dyn Log>,
    clock: Arc<dyn Clock>,
    kind: Option<Failure>,
    count: u64,
    suppressed: u64,
    last_report: f64,
}

impl FailureLog {
    pub fn new(origin: impl Into<String>, log: Arc<dyn Log>, clock: Arc<dyn Clock>) -> Self {
        FailureLog { origin: origin.into(), log, clock, kind: None, count: 0, suppressed: 0, last_report: 0.0 }
    }

    pub fn reset(&mut self) {
        self.kind = None;
        self.count = 0;
        self.suppressed = 0;
        self.last_report = 0.0;
    }

    /// A failure stays unresolved until the owner sees a success.
    pub fn active(&self) -> bool {
        self.kind.is_some()
    }

    pub fn failure(&mut self, failure: &Failure) {
        let now = self.clock.now();
        if self.kind.as_ref() != Some(failure) {
            self.kind = Some(*failure);
            self.count = 1;
            self.suppressed = 0;
            self.last_report = now;
            self.log.error(&format!("{}: {failure}", self.origin));
            return;
        }
        self.count += 1;
        self.suppressed += 1;
        self.report(now);
    }

    pub fn report(&mut self, now: f64) {
        if self.suppressed > 0 && now - self.last_report >= FAILURE_SUMMARY_INTERVAL_SEC {
            let kind = self.kind.as_ref().map(|k| k.cause().reason()).unwrap_or("?");
            self.log.info(&format!("{}: suppressed {} repeated failures in {:.0}s ({}, total={})", self.origin, self.suppressed, now - self.last_report, kind, self.count));
            self.suppressed = 0;
            self.last_report = now;
        }
    }

    pub fn success(&mut self) {
        if self.kind.is_some() {
            self.log.info(&format!("{}: recovered after {} failures ({} repeats since last summary)", self.origin, self.count, self.suppressed));
            self.reset();
        }
    }
}

/// One stage's retry schedule: 1, 2, 4 … 30 seconds (`OcrRetry`).
pub struct Retry {
    pub log: FailureLog,
    pub delay: f64,
    pub retry_at: f64,
}

impl Retry {
    pub fn new(log: FailureLog) -> Self {
        Retry { log, delay: 0.0, retry_at: 0.0 }
    }

    pub fn reset(&mut self) {
        self.delay = 0.0;
        self.retry_at = 0.0;
        self.log.reset();
    }

    /// `failure` is `None` when a capture wrapper already logged it.
    pub fn failure(&mut self, failure: Option<&Failure>) {
        if let Some(failure) = failure {
            self.log.failure(failure);
        }
        self.delay = (self.delay * 2.0).clamp(1.0, 30.0);
        self.retry_at = self.log.clock.now() + self.delay;
    }

    pub fn success(&mut self) {
        self.log.success();
        self.delay = 0.0;
        self.retry_at = 0.0;
    }
}

/// `readtext_bgr`: a read that never fails. A failure is logged (boundedly) and gives
/// no words; a success ends the streak. The pipeline uses the failing variant instead.
pub fn read_or_empty<T>(read: impl FnOnce() -> Result<Vec<T>, Failure>, log: &mut FailureLog) -> Vec<T> {
    match read() {
        Ok(words) => {
            log.success();
            words
        }
        Err(failure) => {
            log.failure(&failure);
            Vec::new()
        }
    }
}
