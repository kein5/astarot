//! Every code has its metadata, one wire string of its own, and the status and usage-event rules
//! of its family.

use astarot_error_codes::{Area, Family, StatusClass, UiErrorCode};
use std::collections::HashSet;

#[test]
fn every_code_has_its_row_and_comes_back_from_its_wire_string() {
    for (row, code) in UiErrorCode::ALL.iter().enumerate() {
        assert_eq!(*code as usize, row, "{code:?} is row {row} of the table");
        let metadata = code.metadata();
        assert!(!metadata.wire.is_empty(), "{code:?}");
        assert_eq!(code.as_str(), metadata.wire);
        assert_eq!(code.to_string(), metadata.wire, "Display is the wire string");
        assert_eq!(UiErrorCode::from_wire(metadata.wire), Some(*code), "{code:?}");
    }
    assert_eq!(UiErrorCode::from_wire("NOT_A_CODE"), None);
    assert_eq!(UiErrorCode::from_wire(""), None);
}

#[test]
fn no_two_codes_share_a_wire_string() {
    let mut seen = HashSet::new();
    for code in UiErrorCode::ALL {
        assert!(seen.insert(code.as_str()), "{} is listed twice", code.as_str());
    }
}

#[test]
fn a_wire_string_is_written_as_its_family_writes_them() {
    for code in UiErrorCode::ALL {
        let wire = code.as_str();
        let (upper, ok) = match code.metadata().family {
            Family::Reply(_) => (true, wire.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')),
            Family::Failure(_) | Family::Refusal | Family::State => (false, wire.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')),
        };
        assert!(ok, "{wire}: the codes of the full error body are upper case ({upper}), the others lower case");
    }
}

#[test]
fn the_full_error_body_is_answered_with_400_and_a_failure_or_a_state_is_no_answer() {
    for code in UiErrorCode::ALL {
        let metadata = code.metadata();
        match metadata.family {
            Family::Reply(body) => {
                assert_eq!(metadata.status_class, StatusClass::BadRequest, "{code}");
                assert_eq!(metadata.status_class.http_status(), Some(400));
                assert!(!body.default_message.trim().is_empty(), "{code} has a default message");
                assert_eq!(code.body(), Some(&body));
                assert_eq!((code.area(), metadata.feature), (None, None));
            }
            Family::Failure(area) => {
                assert_eq!(metadata.status_class, StatusClass::Event, "{code}");
                assert_eq!(metadata.status_class.http_status(), None);
                assert_eq!(code.body(), None);
                assert_eq!((code.area(), metadata.feature), (Some(area), Some(area)));
            }
            Family::Refusal => {
                // 409 when the request may pass once the state changes, 400 when it cannot be done
                // as asked, 403 when the window that sent it may not ask for it (#1796).
                let status = metadata.status_class.http_status();
                assert!(
                    matches!(metadata.status_class, StatusClass::Conflict | StatusClass::BadRequest | StatusClass::Forbidden),
                    "{code}: a refusal is an answer"
                );
                assert!(matches!(status, Some(409 | 400 | 403)), "{code}");
                assert!(!metadata.reported_to_telemetry, "{code}");
                assert_eq!((code.body(), code.area()), (None, None));
            }
            Family::State => {
                // Said in a feature's state or beside a successful answer: no answer of its own,
                // and no usage event (#1796).
                assert_eq!(metadata.status_class, StatusClass::Event, "{code}");
                assert_eq!(metadata.status_class.http_status(), None);
                assert!(!metadata.reported_to_telemetry, "{code}");
                assert_eq!((code.body(), code.area()), (None, None));
            }
        }
    }
}

#[test]
fn only_the_expected_states_are_kept_out_of_the_usage_events() {
    let unreported: HashSet<&str> = UiErrorCode::ALL
        .iter()
        .filter(|code| !code.metadata().reported_to_telemetry && matches!(code.metadata().family, Family::Reply(_) | Family::Failure(_)))
        .map(|code| code.as_str())
        .collect();
    assert_eq!(
        unreported,
        HashSet::from([
            "STEAMVR_AUTO_LAUNCH_UNAVAILABLE",
            "TRANSLATION_MODEL_MISSING",
            "WEIGHT_CTRANSLATE2_RETIRED",
            "VAD_UNAVAILABLE",
            "VALIDATION_CONFIG_VALUE_CHANGED",
            "CHATGPT_PLAN_CONSENT_REQUIRED",
            "AUTH_CHATGPT_PLAN_SCOPE_MISSING",
            "CHATGPT_PLAN_RATE_LIMITED",
            "EXTERNAL_CLI_DISABLED",
            "EXTERNAL_CLI_CONSENT_REQUIRED",
            "EXTERNAL_CLI_NOT_FOUND",
            "EXTERNAL_CLI_AUTH_FAILED",
            "EXTERNAL_CLI_RATE_LIMITED",
            "EXTERNAL_CLI_TIMEOUT",
            "EXTERNAL_CLI_TOOL_CALL_REJECTED",
            "EXTERNAL_CLI_FAILED",
        ]),
        "a code that answers an expected state rather than a failure is not sent; every voice failure is"
    );
}

#[test]
fn every_area_but_speech_has_a_code_for_its_other_failures() {
    for area in Area::ALL {
        assert_eq!(Area::from_name(area.as_str()), Some(area));
        match area.other() {
            Some(other) => assert_eq!(other.area(), Some(area), "{other} belongs to {}", area.as_str()),
            None => assert_eq!(area, Area::Tts),
        }
    }
    assert_eq!(Area::from_name("unknown_area"), None);
    for area in Area::ALL {
        assert!(UiErrorCode::ALL.iter().any(|code| code.area() == Some(area) && Some(*code) != area.other()), "{} lists its own failures", area.as_str());
    }
}

#[test]
fn the_specification_s_codes_come_first_in_its_order() {
    let families: Vec<bool> = UiErrorCode::ALL.iter().map(|code| matches!(code.metadata().family, Family::Reply(_))).collect();
    let replies = families.iter().take_while(|reply| **reply).count();
    assert_eq!(replies, 127, "the 127 codes of docs/spec/reference/error-codes.md");
    assert!(families[replies..].iter().all(|reply| !reply), "no code of the full error body after the others");
    assert_eq!(UiErrorCode::ALL[0].as_str(), "OVERLAY_RUNTIME_FAILED");
}

#[test]
fn the_categories_and_severities_have_the_names_of_the_specification() {
    use astarot_error_codes::{Category, Severity};
    let categories = [
        (Category::Auth, "auth"),
        (Category::Connection, "connection"),
        (Category::Device, "device"),
        (Category::General, "general"),
        (Category::Model, "model"),
        (Category::ObsBrowserSource, "obs_browser_source"),
        (Category::Ocr, "ocr"),
        (Category::Transcription, "transcription"),
        (Category::Translation, "translation"),
        (Category::Validation, "validation"),
        (Category::Vrc, "vrc"),
        (Category::Websocket, "websocket"),
        (Category::Weight, "weight"),
    ];
    for (category, name) in categories {
        assert_eq!(category.as_str(), name);
    }
    for (severity, name) in [(Severity::Warning, "warning"), (Severity::Error, "error"), (Severity::Critical, "critical")] {
        assert_eq!(severity.as_str(), name);
    }
}
