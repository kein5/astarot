//! The error codes the backend answers and reports with ([`src-python/errors.py`]).
//!
//! The codes and what is known of each are one table, [`UiErrorCode`] of `astarot-error-codes`
//! (`native/error-codes`, #1350); this module answers and reports with them. An expected failure
//! answers with status 400 and a body built here:
//! `{"error_code", "message", "data", "details", "category", "severity"}`. `data` is the value
//! the UI rolls back to. The codes, their default English messages and their categories are a
//! contract with the UI (`native/ui/src/notices.rs`) and with
//! `docs/spec/reference/error-codes.md`; their wire strings never change. Why a failure happened
//! goes in full only to the diagnostic log, as a [`DiagnosticCause`] ([`crate::log::Log::diagnostic`]).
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
/// ([`Area::other`]). `None` for speech's other failures, which are not reported.
pub fn reported_failure(area: Area, code: &str) -> Option<UiErrorCode> {
    UiErrorCode::from_wire(code).filter(|known| known.area() == Some(area)).or(area.other())
}

pub fn report_failure(area: Area, code: &str) {
    if let Some(reported) = reported_failure(area, code) {
        report(reported);
    }
}

/// The voice feature a code is about: the one its row names in the core's table, or that of the
/// crate whose table holds it. `None` for a code no table holds, a reply (its category says the
/// part of the app), a code more than one feature may answer with, such as an output device's, and
/// a voice changer's setup or audition, whose codes the other setups and text to speech use too.
pub fn feature_of(code: &str) -> Option<Area> {
    use astarot_audio_routing::Group;
    use astarot_voice_conversion::Stage;
    if let Some(known) = UiErrorCode::from_wire(code) {
        return known.metadata().feature;
    }
    if let Some(known) = astarot_audio_routing::Code::from_wire(code) {
        return matches!(known.group(), Group::Conversion | Group::SourceBridge).then_some(Area::VoiceConversion);
    }
    if let Some(known) = astarot_voice_conversion::Code::from_wire(code) {
        return (!matches!(known.stage(), Stage::Setup | Stage::Audition)).then_some(Area::VoiceConversion);
    }
    if astarot_speech_server::Code::from_wire(code).is_some() {
        return Some(Area::SpeechServer);
    }
    if astarot_transcription::realtime::Code::from_wire(code).is_some() {
        return Some(Area::Realtime);
    }
    astarot_tts::Code::from_wire(code).map(|_| Area::Tts)
}

/// Whether a code says that the device the speech plays on failed or is not there, by the group of
/// the audio route's table.
pub fn is_output_failure(code: &str) -> bool {
    astarot_audio_routing::Code::from_wire(code).is_some_and(|known| known.group() == astarot_audio_routing::Group::Output)
}

/// The status of an answer that names only its code (`{"error_code"}`): the status its row gives
/// a refusal the table holds ([`Family::Refusal`]: 409 when the request may pass once the state
/// changes, 400 when it cannot be done as asked, 403 when the window that sent it may not ask for
/// it), 400 for any other.
pub fn refusal_status(code: &str) -> u16 {
    UiErrorCode::from_wire(code)
        .filter(|known| known.metadata().family == Family::Refusal)
        .and_then(|known| known.metadata().status_class.http_status())
        .unwrap_or(400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_of_the_full_body_are_those_of_the_table_in_its_order() {
        let listed: Vec<UiErrorCode> = codes().collect();
        assert_eq!(listed.len(), 127, "the codes of docs/spec/reference/error-codes.md");
        assert_eq!(listed[0], UiErrorCode::OverlayRuntimeFailed);
        assert!(listed.iter().all(|code| code.body().is_some()));
        assert!(listed.windows(2).all(|pair| (pair[0] as usize) < (pair[1] as usize)), "in the table's order");
    }

    #[test]
    fn a_reply_has_its_code_s_body_and_only_a_failure_is_a_usage_event() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&seen);
        // Its own hook, taken away again: the other tests of this binary may report too.
        let id = register_report_hook(Arc::new(move |code| sink.lock().unwrap().push(code.to_string())));
        let expected = ErrorReply::new(UiErrorCode::VadUnavailable, json!(false)).details(json!({ "reason": "x" })).message("custom").into_body();
        let failed = ErrorReply::new(UiErrorCode::AuthDeeplFailed, Value::Null).into_body();
        report_failure(Area::Tts, "output_failed");
        report_failure(Area::Tts, "free text");
        unregister_report_hook(id);
        assert_eq!(
            expected,
            json!({ "error_code": "VAD_UNAVAILABLE", "message": "custom", "data": false, "details": { "reason": "x" }, "category": "transcription", "severity": "warning" })
        );
        let body = UiErrorCode::AuthDeeplFailed.body().unwrap();
        assert_eq!(failed["message"], body.default_message);
        assert_eq!((failed["category"].as_str(), failed["severity"].as_str()), (Some(body.category.as_str()), Some(body.severity.as_str())));
        let seen = seen.lock().unwrap();
        assert!(seen.contains(&"AUTH_DEEPL_FAILED".to_string()) && seen.contains(&"output_failed".to_string()), "{seen:?}");
        assert!(!seen.iter().any(|code| code == "VAD_UNAVAILABLE" || code == "free text"), "{seen:?}");
    }

    #[test]
    fn a_failure_is_reported_by_its_own_code_only_in_its_own_area() {
        assert_eq!(reported_failure(Area::Realtime, "realtime_asr_timeout"), Some(UiErrorCode::RealtimeAsrTimeout));
        assert_eq!(reported_failure(Area::Realtime, "speech_server_exited"), Some(UiErrorCode::RealtimeFailedOther));
        assert_eq!(reported_failure(Area::Tts, "speech_server_exited"), None);
    }

    #[test]
    fn a_code_is_about_the_feature_its_row_or_its_crate_names() {
        for (code, feature) in [
            // The core's table: a failure, a refusal and a state.
            ("realtime_asr_timeout", Some(Area::Realtime)),
            ("realtime_model_required", Some(Area::Realtime)),
            ("speech_server_start_failed", Some(Area::SpeechServer)),
            ("speech_server_or_settings_not_ready", Some(Area::Tts)),
            ("source_bridge_output_required", Some(Area::VoiceConversion)),
            // The crates' tables.
            ("source_bridge_launch_failed", Some(Area::VoiceConversion)),
            ("vc_block_expired", Some(Area::VoiceConversion)),
            ("vc_options_invalid", Some(Area::VoiceConversion)),
            ("speech_server_model_invalid", Some(Area::SpeechServer)),
            ("realtime_language_unsupported", Some(Area::Realtime)),
            ("tts_engine_voice_unset", Some(Area::Tts)),
            // No one feature's.
            ("download_busy", None),
            ("TRANSLATION_MODEL_MISSING", None),
            ("output_identity_changed", None),
            ("asr_capture_stalled", None),
            ("consent_required", None),
            ("voice_audition_sample_invalid", None),
            ("vc_", None),
            ("realtime_made_up", None),
            ("", None),
        ] {
            assert_eq!(feature_of(code), feature, "{code}");
        }
    }

    #[test]
    fn an_output_failure_is_told_by_the_group_of_its_code() {
        for code in ["output_missing", "output_disconnected", "output_identity_changed"] {
            assert!(is_output_failure(code), "{code}");
        }
        for code in ["output_made_up", "output_", "vc_output_failed", "tts_output_missing", "audio_output_error", ""] {
            assert!(!is_output_failure(code), "{code}");
        }
    }

    #[test]
    fn a_refusal_of_the_table_is_answered_with_its_row_s_status_and_any_other_code_with_400() {
        assert_eq!(refusal_status("download_busy"), 409);
        assert_eq!(refusal_status("translation_catalog_in_use"), 409);
        assert_eq!(refusal_status(UiErrorCode::SpeechServerStartFailed.as_str()), 409);
        assert_eq!(refusal_status(UiErrorCode::SpeechServerRequestInvalid.as_str()), 400);
        assert_eq!(refusal_status(UiErrorCode::RequestOriginRefused.as_str()), 403);
        for code in ["download_request_invalid", "TRANSLATION_MODEL_MISSING", "speech_server_exited", ""] {
            assert_eq!(refusal_status(code), 400, "{code}");
        }
    }
}
