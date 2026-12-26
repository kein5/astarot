//! The table of the crate's codes: every code has its kind and group, one wire string of its
//! own, and the groups say what the prefixes and the list of capture codes said before (#1350).

use astarot_audio_routing::report::cause_of;
use astarot_audio_routing::windows_route::capture_code;
use astarot_audio_routing::{Code, Error, Group, Kind};
use astarot_error_codes::{Detail, DiagnosticCause};
use std::collections::HashSet;

#[test]
fn every_code_comes_back_from_its_wire_string_and_none_shares_one() {
    let mut seen = HashSet::new();
    for code in Code::ALL {
        assert!(seen.insert(code.as_str()), "{code} is listed twice");
        assert_eq!(Code::from_wire(code.as_str()), Some(*code));
        assert_eq!(code.to_string(), code.as_str());
        assert!(code.as_str().chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{code}");
    }
    assert_eq!(Code::from_wire("C:\\private\\path"), None);
}

#[test]
fn the_groups_are_those_the_prefixes_gave() {
    for code in Code::ALL {
        let wire = code.as_str();
        let by_prefix = if wire.starts_with("vc_") {
            Some(Group::Conversion)
        } else if wire.starts_with("source_bridge_") {
            Some(Group::SourceBridge)
        } else if wire.starts_with("output_") {
            Some(Group::Output)
        } else {
            None
        };
        match by_prefix {
            Some(group) => assert_eq!(code.group(), group, "{wire}"),
            None => assert!(matches!(code.group(), Group::Capture | Group::Other), "{wire}"),
        }
        if code.group() == Group::Capture {
            assert!(wire.starts_with("asr_capture_"), "{wire}");
        }
    }
}

#[test]
fn a_capture_says_only_its_fixed_codes() {
    assert_eq!(capture_code("asr_capture_start_timeout"), "asr_capture_start_timeout");
    assert_eq!(capture_code("asr_capture_stalled"), "asr_capture_stalled");
    assert_eq!(capture_code("asr_capture_app_loopback_unsupported"), "asr_capture_app_loopback_unsupported");
    // A code of the crate that is not a capture's, and any other text, is the generic one.
    assert_eq!(capture_code("asr_capture_endpoint_invalid"), "asr_capture_failed");
    assert_eq!(capture_code("vc_source_changed"), "asr_capture_failed");
    assert_eq!(capture_code("the driver said: device \\\\?\\USB#1 is gone"), "asr_capture_failed");
    let captures = Code::ALL.iter().filter(|code| code.group() == Group::Capture).count();
    assert_eq!(captures, 37, "the 36 codes of `_ERRORS` kept from 0.5.x plus `asr_capture_app_loopback_unsupported`");
}

#[test]
fn an_error_has_the_kind_and_group_of_its_code() {
    let error = Error::new(Code::SourceBridgeLaunchFailed);
    assert_eq!((error.kind(), error.group(), error.code()), (Kind::Control, Group::SourceBridge, "source_bridge_launch_failed"));
    assert!(error.is(Code::SourceBridgeLaunchFailed));
    assert_eq!(error.own(), Some(Code::SourceBridgeLaunchFailed));
    assert_eq!(Error::new(Code::OutputMissing).kind(), Kind::Speech);
    assert_eq!(Error::new(Code::InvalidMuteState).kind(), Kind::Request);
}

#[test]
fn another_crate_s_speech_code_is_carried_as_it_is() {
    let reported = Error::reported_speech("request_timeout");
    assert_eq!((reported.kind(), reported.group(), reported.code(), reported.own()), (Kind::Speech, Group::Other, "request_timeout", None));
    // Its group is the one its wire string has in the table, as the prefixes gave before.
    assert_eq!(Error::reported_speech("vc_block_expired").group(), Group::Conversion);
    assert_eq!(Error::reported_speech("output_missing").group(), Group::Output);
    // The same code is the same failure, whoever reported it, and a cause does not change it.
    assert_eq!(Error::reported_speech("cancelled"), Error::new(Code::Cancelled));
    let caused = Error::caused(Code::MuteStateUnavailable, DiagnosticCause::new("test", "file_failed"));
    assert_eq!(caused, Error::new(Code::MuteStateUnavailable));
}

#[test]
fn the_cause_shown_with_another_code_names_the_error_s_code_and_its_number_only() {
    let error = Error::caused(Code::WasapiUnavailable, DiagnosticCause::new("audio_routing.wasapi", "com_call_failed").with(Detail::OsError(-2147024891)));
    assert_eq!(cause_of("voice_conversion.output", &error).to_string(), "voice_conversion.output: wasapi_unavailable (os error -2147024891)");
    assert_eq!(cause_of("voice_conversion.output", &Error::new(Code::ManagedSetupTimeout)).to_string(), "voice_conversion.output: managed_setup_timeout");
    // Another crate's code is not a fixed name of this crate's, so it is not written.
    let reported = cause_of("audio_routing.source_bridge", &Error::reported_speech("C:\\Users\\Taro\\voice.wav"));
    assert_eq!(reported.to_string(), "audio_routing.source_bridge: reported_speech");
}

#[test]
fn errors_of_different_codes_are_different_failures_and_read_as_their_codes() {
    let error = Error::new(Code::SourceBridgeLaunchFailed);
    assert!(!error.is(Code::SourceBridgeLaunchTimeout));
    assert_ne!(error, Error::new(Code::SourceBridgeLaunchTimeout));
    assert_ne!(Error::reported_speech("request_timeout"), Error::reported_speech("first_audio_timeout"));
    assert_eq!(error.to_string(), "source_bridge_launch_failed");
    assert_eq!(Error::reported_speech("request_timeout").to_string(), "request_timeout");
}

/// What the sink for causes is told, as its lines.
#[derive(Default)]
struct Lines(std::sync::Mutex<Vec<String>>);

impl astarot_error_codes::CauseSink for Lines {
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
        self.0.lock().unwrap().push(format!("{code}: {cause}"));
    }
}

#[test]
fn a_failure_shown_as_another_code_tells_the_process_wide_sink_why() {
    // The only test of this binary that uses the process-wide sink (#1796).
    use astarot_audio_routing::report::{Reporter, StderrReporter};
    let lines = std::sync::Arc::new(Lines::default());
    astarot_error_codes::set_cause_sink(lines.clone());
    let cause = DiagnosticCause::new("audio_routing.wasapi", "com_call_failed").with(Detail::OsError(5));
    let error = Error::caused(Code::WasapiUnavailable, cause);
    astarot_audio_routing::report::shown_as("voice_conversion.output", "vc_worker_failed", &error);
    // A reporter that does not send causes elsewhere writes them through the same sink.
    StderrReporter.diagnostic("wasapi_unavailable", &cause);
    assert_eq!(*lines.0.lock().unwrap(), [
        "vc_worker_failed: voice_conversion.output: wasapi_unavailable (os error 5)",
        "wasapi_unavailable: audio_routing.wasapi: com_call_failed (os error 5)",
    ]);
}
