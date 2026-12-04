//! The error convention of the ASTAROT crates (#1350).
//!
//! A failure has two halves, kept apart:
//!
//! - Its [`UiErrorCode`]: the stable code the UI branches on and the usage events count. Its wire
//!   string never changes (`docs/spec/reference/error-codes.md`), and one table ([`codes`]) gives
//!   every code its [`Metadata`] at compile time: how it reaches the UI ([`StatusClass`]), whether
//!   it is a usage event, and, for a code answered with the full error body, its category,
//!   severity, whether the user must act and its default English message.
//! - Its [`DiagnosticCause`]: why it happened, for the diagnostic log only, made of fixed names
//!   and numbers so that nothing private can reach a log through it.
//!
//! A crate with codes of its own makes its table with [`code_table!`]. A crate that sees a
//! failure on a thread of its own writes the cause through the process-wide sink
//! ([`report_cause`]), which the host points at its log ([`set_cause_sink`]); [`Failure`] keeps
//! such a crate's code and its cause together until then.
//!
//! No dependencies: every crate of the app may depend on this one.

// Two rows with the same wire string make an arm of `UiErrorCode::from_wire` unreachable.
#![deny(unreachable_patterns)]

mod cause;
pub mod codes;
mod failure;
mod metadata;
mod sink;
mod table;

pub use cause::{Detail, DiagnosticCause, MAX_NAME, UNNAMED, is_name};
pub use codes::UiErrorCode;
pub use failure::Failure;
pub use metadata::{Area, Body, Category, Family, Metadata, Severity, StatusClass};
pub use sink::{CauseSink, StderrSink, report_cause, set_cause_sink};
