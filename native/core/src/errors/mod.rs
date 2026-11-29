//! The error codes the backend answers and reports with ([`src-python/errors.py`]).
//!
//! The codes and what is known of each are one table, [`UiErrorCode`] of `astarot-error-codes`
//! (`native/error-codes`, #1350); this module answers and reports with them. An expected failure
//! answers with status 400 and a body built here:
//! `{"error_code", "message", "data", "details", "category", "severity"}`. `data` is the value
//! the UI rolls back to. The codes, their default English messages and their categories are a
//! contract with the UI (`src-ui/logics/_useBackendErrorHandling.ts`) and with
//! `docs/spec/reference/error-codes.md`; their wire strings never change. Why a failure happened
//! goes to the diagnostic log alone, as a [`DiagnosticCause`] ([`crate::log::Log::diagnostic`]).
//!
//! [`src-python/errors.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/errors.py

pub use astarot_error_codes::{Area, Body, Category, Detail, DiagnosticCause, Family, Metadata, Severity, StatusClass, UiErrorCode};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

/// The codes answered with the full error body, in the order of the specification's table.
pub fn codes() -> impl Iterator<Item = UiErrorCode> {
    UiErrorCode::ALL.iter().copied().filter(|code| code.body().is_some())
}

/// Where usage events learn of an error code (`register_error_report_hook`).
pub type ReportHook = Arc<dyn Fn(&str) + Send + Sync>;

/// The registered hooks, each with the number [`register_report_hook`] gave it.
static HOOKS: Mutex<Vec<(u64, ReportHook)>> = Mutex::new(Vec::new());
static NEXT_HOOK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Adds a hook; the number removes it again ([`unregister_report_hook`]).
pub fn register_report_hook(hook: ReportHook) -> u64 {
    let id = NEXT_HOOK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    HOOKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((id, hook));
    id
}

/// Removes a hook: a run that ends takes its own away, so that a run started again does not
/// leave the old one's behind.
pub fn unregister_report_hook(id: u64) {
    HOOKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|(hook, _)| *hook != id);
}

/// How many hooks are registered (tests).
pub fn report_hook_count() -> usize {
    HOOKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).len()
}

pub fn clear_report_hooks() {
    HOOKS.lock().unwrap().clear();
}

/// Tells the hooks, without answering the UI (`report_error_code`).
pub fn report(code: UiErrorCode) {
    let hooks: Vec<ReportHook> = HOOKS.lock().unwrap().iter().map(|(_, hook)| Arc::clone(hook)).collect();
    for hook in hooks {
        hook(code.as_str());
    }
}

/// A 400 answer: `VRCTError.create_error_response`.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorReply {
    pub code: UiErrorCode,
    pub data: Value,
    pub details: Map<String, Value>,
    pub message: Option<String>,
}

impl ErrorReply {
    pub fn new(code: UiErrorCode, data: Value) -> Self {
        Self { code, data, details: Map::new(), message: None }
    }

    pub fn details(mut self, details: Value) -> Self {
        if let Value::Object(map) = details {
            self.details = map;
        }
        self
    }

    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// The body of the answer. A code without the full body's fields (a voice failure) is
    /// described as `GENERAL_UNKNOWN`, as Python described a code it did not know.
    pub fn body(&self) -> Value {
        let body = self.code.body().or_else(|| UiErrorCode::GeneralUnknown.body()).expect("GENERAL_UNKNOWN has the full body");
        json!({
            "error_code": self.code.as_str(),
            "message": self.message.clone().unwrap_or_else(|| body.default_message.to_string()),
            "data": self.data,
            "details": Value::Object(self.details.clone()),
            "category": body.category.as_str(),
            "severity": body.severity.as_str(),
        })
    }

    /// Builds the body and reports the code to the hooks, unless the code is an expected state.
    pub fn into_body(self) -> Value {
        if self.code.metadata().reported_to_telemetry {
            report(self.code);
        }
        self.body()
    }
}

/// The code a voice feature reports a failure by (`REPORTED_FAILURES`): its own code when it is
/// one of the area's ([`UiErrorCode::area`]), else the area's code for other failures
/// ([`Area::other`]). `None` for an area that does not report, and for speech's other failures.
pub fn reported_failure(area: &str, code: &str) -> Option<UiErrorCode> {
    let area = Area::from_name(area)?;
    UiErrorCode::from_wire(code).filter(|known| known.area() == Some(area)).or(area.other())
}

pub fn report_failure(area: &str, code: &str) {
    if let Some(reported) = reported_failure(area, code) {
        report(reported);
    }
}

/// The status of an answer that names only its code (`{"error_code"}`): 409 for a refusal the
/// table holds ([`Family::Refusal`]: the request may pass once the state changes), 400 for any
/// other.
pub fn refusal_status(code: &str) -> u16 {
    UiErrorCode::from_wire(code)
        .filter(|known| known.metadata().family == Family::Refusal)
        .and_then(|known| known.metadata().status_class.http_status())
        .unwrap_or(400)
}
