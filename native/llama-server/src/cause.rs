//! Why a server failed, for the diagnostic log (#1796).
//!
//! A run fails with one of the fixed codes of [`Code`], which its owner gets. Why it failed is an
//! [`astarot_error_codes::DiagnosticCause`]: where, as one of the origins below, and a fixed
//! reason, with the OS's error number, the server's exit status or the HTTP status it answered
//! with. The run keeps the two together (`Failure`) and writes them through the process-wide
//! sink of `astarot-error-codes`, which the core points at its `error.log`, as the last step of the
//! run's thread once the failure was told, so that a slow write neither holds a `close` up past its
//! time limit nor changes its answer (`docs/spec/error-convention.md`, "Causes"). A cause never
//! holds what the server printed, the model's path or the key.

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
pub(crate) type Failure = astarot_error_codes::Failure<Code>;
