//! A crate's failure: its own code and why it happened, kept together (#1350, #1796).

use std::fmt;

use crate::DiagnosticCause;

/// The two halves of a failure that a crate below the core sees on a thread of its own: the code
/// of its own table that its owner is told (`C`, a type `code_table!` makes), and the cause that
/// only the diagnostic log gets. [`Failure::report`] writes the pair through the process-wide sink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure<C> {
    pub code: C,
    pub cause: DiagnosticCause,
}

impl<C> Failure<C> {
    /// A failure shown by `code`, which happened at `origin` for `reason`.
    pub const fn new(code: C, origin: &'static str, reason: &'static str) -> Self {
        Failure { code, cause: DiagnosticCause::new(origin, reason) }
    }

    /// A failure of an I/O call: its OS number or kind, never its message
    /// ([`DiagnosticCause::io`]).
    pub fn io(code: C, origin: &'static str, reason: &'static str, error: &std::io::Error) -> Self {
        Failure { code, cause: DiagnosticCause::io(origin, reason, error) }
    }
}

impl<C: fmt::Display> Failure<C> {
    /// Writes the failure to the diagnostic log through the process-wide sink:
    /// `CODE: origin: reason (detail)` ([`crate::report_cause`]).
    pub fn report(&self) {
        crate::report_cause(&self.code.to_string(), &self.cause);
    }
}
