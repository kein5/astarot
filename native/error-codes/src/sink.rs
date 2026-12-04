//! Where the crates below the core write why a failure happened (#1350, #1796).
//!
//! A crate that sees a failure on a thread of its own has no log to hand the cause to. It writes
//! the cause through the process-wide [`CauseSink`] instead, which the host points at its
//! diagnostic log when it starts (the core's `error.log`). The sink is here, in the crate with no
//! dependencies, so that every crate may write a cause, not only those that depend on the audio
//! route.

use crate::DiagnosticCause;
use std::sync::{Arc, OnceLock, RwLock};

/// What writes a cause for the process.
pub trait CauseSink: Send + Sync {
    /// A failure shown by `code`, and why it happened: `CODE: origin: reason (detail)`.
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause);
}

/// Writes each cause to standard error, until the host sets a sink of its own.
#[derive(Debug, Default)]
pub struct StderrSink;

impl CauseSink for StderrSink {
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
        eprintln!("{code}: {cause}");
    }
}

fn slot() -> &'static RwLock<Arc<dyn CauseSink>> {
    static SLOT: OnceLock<RwLock<Arc<dyn CauseSink>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(Arc::new(StderrSink)))
}

/// Points the process-wide sink at `sink`.
pub fn set_cause_sink(sink: Arc<dyn CauseSink>) {
    *slot().write().unwrap_or_else(|poisoned| poisoned.into_inner()) = sink;
}

/// Writes why the failure shown by `code` happened through the process-wide sink.
///
/// The sink may write to a file in place, so a slow write holds up the caller: write a cause
/// after the failure has been told and after anything others wait for
/// (`docs/spec/error-convention.md`, "Causes").
pub fn report_cause(code: &str, cause: &DiagnosticCause) {
    let sink = Arc::clone(&slot().read().unwrap_or_else(|poisoned| poisoned.into_inner()));
    sink.diagnostic(code, cause);
}
