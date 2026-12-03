//! Why a server failed, for the diagnostic log (#1796).
//!
//! A run fails with one of the fixed codes of [`Code`], which its owner gets. Why it failed is a
//! [`DiagnosticCause`]: where, as one of the origins below, and a fixed reason, with the OS's error
//! number, the server's exit status or the HTTP status it answered with. The run writes it through
//! the process-wide sink of `astarot-error-codes`, which the core points at its `error.log`, as the
//! last step of the run's thread: after the failure was told, so that a slow write holds up no one
//! (`docs/spec/error-convention.md`, "Causes"). A cause never holds what the server printed, the
//! model's path or the key.

use astarot_error_codes::DiagnosticCause;

use crate::Code;

/// The server's process and the threads that watch it: their start, the wait for the process,
/// and how it ended (its exit status).
pub(crate) const LAUNCH: &str = "llama_server.launch";
/// What the server printed: a line over the limit, or a listening line whose port is not one.
pub(crate) const OUTPUT: &str = "llama_server.output";
/// The start's deadline, and the checks once the server listens.
pub(crate) const READY: &str = "llama_server.ready";
/// The end of a run that was not seen through: the child did not end in time.
pub(crate) const CLEANUP: &str = "llama_server.cleanup";

/// A failed run: the code its owner is told, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub code: Code,
    pub cause: DiagnosticCause,
}

impl Failure {
    pub(crate) const fn new(code: Code, origin: &'static str, reason: &'static str) -> Failure {
        Failure { code, cause: DiagnosticCause::new(origin, reason) }
    }

    /// A failure of an I/O call: its OS number or kind, never its message.
    pub(crate) fn io(code: Code, origin: &'static str, reason: &'static str, error: &std::io::Error) -> Failure {
        Failure { code, cause: DiagnosticCause::io(origin, reason, error) }
    }

    /// Writes the failure to the diagnostic log: `CODE: origin: reason (detail)`.
    pub(crate) fn report(self) {
        astarot_error_codes::report_cause(self.code.as_str(), &self.cause);
    }
}
