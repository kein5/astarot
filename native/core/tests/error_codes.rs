//! The error codes the core answers with are those of the specification
//! (`docs/spec/reference/error-codes.md`), with the same category, default message, severity
//! and need for the user to act. The UI branches on these codes.

use astarot_core::errors::{self, Area, ErrorReply, UiErrorCode};

struct Row {
    code: String,
    category: String,
    message: String,
    severity: String,
    action: bool,
}

fn spec_rows() -> Vec<Row> {
    let text = include_str!("../../../docs/spec/reference/error-codes.md");
    // The English version, which comes first; the Japanese version after the divider repeats the table.
    let english = text.split("\n---\n").next().unwrap();
    english
        .lines()
        .filter(|line| line.starts_with("| `"))
        .map(|line| {
            let cells: Vec<&str> = line.trim_matches('|').split(" | ").map(str::trim).collect();
            Row {
                code: cells[0].trim_matches('`').to_string(),
                category: cells[1].to_string(),
                message: cells[2].replace("\\|", "|"),
                severity: cells[3].to_string(),
                action: cells[4] == "required",
            }
        })
        .collect()
}

#[test]
fn every_code_matches_the_specification() {
    let rows = spec_rows();
    let codes: Vec<UiErrorCode> = errors::codes().collect();
    assert_eq!(rows.len(), codes.len(), "the specification and the core list different numbers of codes");
    for (row, code) in rows.iter().zip(&codes) {
        let body = code.body().expect("a code of the specification has the full body");
        assert_eq!(row.code, code.as_str(), "codes are listed in the same order");
        assert_eq!(row.category, body.category.as_str(), "{code}");
        assert_eq!(row.message, body.default_message, "{code}");
        assert_eq!(row.severity, body.severity.as_str(), "{code}");
        assert_eq!(row.action, body.user_action_required, "{code}");
    }
}

#[test]
fn the_error_body_has_the_documented_shape() {
    let body = ErrorReply::new(UiErrorCode::ValidationOscPortInvalid, serde_json::json!(9000)).body();
    assert_eq!(
        body,
        serde_json::json!({
            "error_code": "VALIDATION_OSC_PORT_INVALID",
            "message": "OSC port must be a number",
            "data": 9000,
            "details": {},
            "category": "validation",
            "severity": "warning",
        })
    );
    let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["error_code", "message", "data", "details", "category", "severity"], "the key order of Python's body");
}

#[test]
fn a_code_without_the_full_body_is_described_as_general_unknown() {
    // As Python described a code it did not know: the code stays, the rest is GENERAL_UNKNOWN's.
    let body = ErrorReply::new(UiErrorCode::SpeechServerExited, serde_json::Value::Null).body();
    assert_eq!(body["error_code"], "speech_server_exited");
    assert_eq!(body["message"], "Unknown error");
    assert_eq!(body["category"], "general");
}

#[test]
fn an_expected_state_is_not_reported_as_a_usage_event() {
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&seen);
    errors::register_report_hook(Arc::new(move |code| sink.lock().unwrap().push(code.to_string())));
    let _ = ErrorReply::new(UiErrorCode::TranslationModelMissing, serde_json::Value::Null).into_body();
    let _ = ErrorReply::new(UiErrorCode::AuthDeeplFailed, serde_json::Value::Null).into_body();
    errors::report_failure(Area::SpeechServer, "speech_server_exited");
    errors::report_failure(Area::Tts, "free text");
    errors::clear_report_hooks();
    let seen = seen.lock().unwrap();
    assert!(seen.contains(&"AUTH_DEEPL_FAILED".to_string()));
    assert!(seen.contains(&"speech_server_exited".to_string()), "a voice failure of its own area");
    assert!(!seen.contains(&"TRANSLATION_MODEL_MISSING".to_string()));
}

#[test]
fn voice_failures_are_reported_only_by_listed_codes() {
    let reported = |area, code| errors::reported_failure(area, code).map(UiErrorCode::as_str);
    assert_eq!(reported(Area::SpeechServer, "speech_server_exited"), Some("speech_server_exited"));
    assert_eq!(reported(Area::SpeechServer, "free text"), Some("speech_server_failed_other"));
    assert_eq!(reported(Area::Tts, "free text"), None);
    // A code of another feature is not this feature's own.
    assert_eq!(reported(Area::SpeechServer, "speech_server_not_ready"), Some("speech_server_failed_other"));
    assert_eq!(reported(Area::Tts, "speech_server_not_ready"), Some("speech_server_not_ready"));
    assert_eq!(reported(Area::Realtime, "vc_worker_failed"), Some("realtime_failed_other"));
    assert_eq!(reported(Area::VoiceConversion, "AUTH_DEEPL_FAILED"), Some("voice_conversion_failed_other"));
}

#[test]
fn every_voice_areas_reported_failures_are_codes_their_crates_raise() {
    // Each code the core reports under a voice area is in the table of the crate that raises it
    // (#1350, #1796): the speech server's, the voice changer's, text to speech's or realtime
    // recognition's, or the audio route's for an output, the source bridge or a capture. A typo in
    // either table leaves a failure reported as another.
    let raised = |area: Area, wire: &str| {
        let route = astarot_audio_routing::Code::from_wire(wire).is_some();
        match area {
            Area::SpeechServer => astarot_speech_server::Code::from_wire(wire).is_some(),
            Area::VoiceConversion => route || astarot_voice_conversion::Code::from_wire(wire).is_some(),
            Area::Tts => route || astarot_tts::Code::from_wire(wire).is_some(),
            Area::Realtime => astarot_transcription::realtime::Code::from_wire(wire).is_some(),
        }
    };
    for area in Area::ALL {
        let own: Vec<UiErrorCode> = UiErrorCode::ALL.iter().copied().filter(|code| code.area() == Some(area) && Some(*code) != area.other()).collect();
        assert!(!own.is_empty(), "{area:?}");
        for code in own {
            assert!(raised(area, code.as_str()), "{area:?}: {code}");
        }
    }
}

/// The lists the core held by hand until #1350 (Python's `REPORTED_FAILURES`), kept here to show
/// that the table reports every failure as they did.
fn listed_before(area: &str, code: &str) -> Option<&'static str> {
    let (codes, other): (&[&'static str], Option<&'static str>) = match area {
        "speech_server" => (
            &[
                "speech_server_out_of_memory", "speech_server_device_failed", "speech_server_vulkan_missing",
                "speech_server_start_timeout", "speech_server_exited", "speech_server_launch_failed",
                "speech_server_protocol", "speech_server_readiness", "speech_server_model_tasks",
                // #517, after #1350: a model file speech.cpp could not read.
                "speech_server_model_unreadable",
                // #2006: a model file a later speech.cpp reads, or of a kind it does not run.
                "speech_server_model_too_new", "speech_server_model_unsupported",
                "speech_bundle_missing_or_invalid",
                "speech_server_cleanup_unconfirmed",
            ],
            Some("speech_server_failed_other"),
        ),
        // `vc_capture_invalid` was listed too. No code has raised it since the Python worker, and
        // its row is gone (decided on 2026-12-04, #1796): should it arrive, it is the area's other.
        "voice_conversion" => (
            &[
                "vc_capture_overrun", "vc_capture_failed", "vc_worker_eof", "vc_worker_failed",
                "vc_gpu_unavailable", "vc_sink_changed", "vc_output_failed", "source_bridge_output_failed",
                "source_bridge_capture_failed",
            ],
            Some("voice_conversion_failed_other"),
        ),
        "realtime" => (
            &[
                "realtime_session_failed", "realtime_capture_failed", "realtime_capture_stop_failed", "realtime_asr_timeout",
                "asr_capture_start_timeout", "asr_capture_stream_create_failed",
                // Per-app speaker capture on an unsupported OS (e.g., Windows prior to 10 2004).
                "asr_capture_app_loopback_unsupported",
                // Its own code since 2026-12-24: it was `realtime_session_failed`.
                "realtime_audio_late",
            ],
            Some("realtime_failed_other"),
        ),
        "tts" => (
            &[
                "first_audio_timeout", "request_timeout", "transport_error", "audio_output_error", "output_missing",
                "output_disconnected", "output_stalled", "output_failed", "output_drain_timeout", "truncated_pcm",
                "truncated_http", "empty_pcm", "speech_server_not_ready",
            ],
            None,
        ),
        _ => return None,
    };
    codes.iter().find(|listed| **listed == code).copied().or(other)
}

#[test]
fn the_table_reports_every_failure_as_the_lists_did() {
    let mut codes: Vec<&str> = UiErrorCode::ALL.iter().map(|code| code.as_str()).collect();
    codes.extend(["", "free text", "vc_", "output_", "monitor_output_failed", "vc_capture_invalid"]);
    for area in Area::ALL {
        for code in &codes {
            assert_eq!(errors::reported_failure(area, code).map(UiErrorCode::as_str), listed_before(area.as_str(), code), "{} {code}", area.as_str());
        }
    }
}

/// Codes the Python backend answered with outside its `ErrorCode` table; the core keeps them.
const OUTSIDE_THE_TABLE: &[&str] = &["VOICE_SETTINGS_INVALID"];

/// Each `.rs` file under `dir`, by its path under `root` with `/` between the parts.
fn sources(root: &std::path::Path, dir: &std::path::Path, files: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(root, &path, files);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let relative = path.strip_prefix(root).unwrap().components();
            let parts: Vec<String> = relative.map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
            files.push((parts.join("/"), std::fs::read_to_string(&path).unwrap()));
        }
    }
}

/// A file without its inline tests, which compare the wire strings on purpose.
fn without_tests(text: &str) -> &str {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim() == "#[cfg(test)]" && text[at + line.len()..].trim_start().starts_with("mod ") {
            return &text[..at];
        }
        at += line.len();
    }
    text
}

/// The files of `src/` that still write a code of the core's table, other than the full error
/// body's, as a string: files whose own codes are not all rows yet (#1796). A pull request that
/// moves a file's codes into the table takes the file out.
const STILL_STRINGS: &[&str] = &[];

#[test]
fn the_core_names_every_code_of_the_table_by_its_variant() {
    // Written as a `UiErrorCode`, a code is checked against the table when the core builds; written
    // as a string it is not, and an answer could name a code that the UI and the specification do
    // not know. The one code the core answers with outside the table stays a string. The codes of
    // the full error body are checked in every file, the other codes outside `STILL_STRINGS`.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &src, &mut files);
    let mut strings = Vec::new();
    let mut still = std::collections::BTreeSet::new();
    let mut outside = 0;
    let mut variants = 0;
    for (path, text) in &files {
        let code = without_tests(text);
        let pending = STILL_STRINGS.contains(&path.as_str());
        variants += code.matches("UiErrorCode::").count();
        for (at, _) in code.match_indices('"') {
            let rest = &code[at + 1..];
            let Some(end) = rest.find('"') else { continue };
            let literal = &rest[..end];
            if OUTSIDE_THE_TABLE.contains(&literal) {
                outside += 1;
            } else if let Some(known) = UiErrorCode::from_wire(literal) {
                if known.body().is_none() && pending {
                    still.insert(path.as_str());
                } else {
                    strings.push(format!("{literal} ({path})"));
                }
            }
        }
    }
    assert!(variants > 150, "the scan finds the codes ({variants})");
    assert!(outside > 0, "the scan finds the code outside the table");
    assert!(strings.is_empty(), "codes of the table written as strings: {strings:?}");
    let listed: std::collections::BTreeSet<&str> = STILL_STRINGS.iter().copied().collect();
    assert_eq!(still, listed, "STILL_STRINGS lists the files that still write a code of the table as a string");
}
