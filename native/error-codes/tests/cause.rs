//! A diagnostic cause holds fixed names and numbers only: nothing private reaches its Display or
//! Debug, whatever it was made from.

use astarot_error_codes::{Detail, DiagnosticCause, Failure, MAX_NAME, UNNAMED, is_name};

/// What a log line of a cause may contain: the characters of a name, the separators of the
/// format and digits.
fn only_names_and_numbers(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_alphanumeric() || " _.-:()\"{},".contains(c))
}

#[test]
fn a_cause_reads_origin_reason_and_its_number() {
    assert_eq!(DiagnosticCause::new("voice_conversion.worker", "managed_setup_timeout").to_string(), "voice_conversion.worker: managed_setup_timeout");
    let cause = DiagnosticCause::new("ops.secret_store", "write_failed");
    assert_eq!(cause.with(Detail::OsError(5)).to_string(), "ops.secret_store: write_failed (os error 5)");
    assert_eq!(cause.with(Detail::ExitStatus(-1)).to_string(), "ops.secret_store: write_failed (exit status -1)");
    assert_eq!(cause.with(Detail::Signal(9)).to_string(), "ops.secret_store: write_failed (signal 9)");
    assert_eq!(cause.with(Detail::HttpStatus(503)).to_string(), "ops.secret_store: write_failed (http 503)");
    assert_eq!(cause.with(Detail::Io(std::io::ErrorKind::NotFound)).to_string(), "ops.secret_store: write_failed (io NotFound)");
    assert_eq!(cause.origin(), "ops.secret_store");
    assert_eq!(cause.reason(), "write_failed");
    assert_eq!(cause.detail(), None);
}

#[test]
fn a_name_that_is_not_a_name_is_held_as_unnamed() {
    for text in [
        "",
        "/home/taro/.config/astarot/config.json",
        r"C:\Users\Taro\AppData",
        "~/models",
        "hello, this is what I said",
        "こんにちは",
        "taro@example.com",
        "https://api.example.com/v1?key=abc",
        "a b",
        "line\nbreak",
        "key=value",
    ] {
        assert!(!is_name(text), "{text:?}");
        let cause = DiagnosticCause::new(text, text);
        assert_eq!((cause.origin(), cause.reason()), (UNNAMED, UNNAMED), "{text:?}");
        assert_eq!(cause.to_string(), format!("{UNNAMED}: {UNNAMED}"));
    }
    let long: &'static str = Box::leak("a".repeat(MAX_NAME + 1).into_boxed_str());
    assert_eq!(DiagnosticCause::new(long, "x").origin(), UNNAMED);
    let longest: &'static str = Box::leak("a".repeat(MAX_NAME).into_boxed_str());
    assert_eq!(DiagnosticCause::new(longest, "x").origin(), longest);
    for name in ["vc_worker_failed", "OCR_DISABLED_MODEL_MISSING", "audio_routing::windows_route", "speech-server.v2"] {
        assert!(is_name(name), "{name}");
    }
}

#[test]
fn an_io_error_gives_its_number_or_kind_never_its_message() {
    let private = "/home/taro/secret notes.txt: the text I wrote";
    let without_number = std::io::Error::other(private);
    let cause = DiagnosticCause::io("core.files", "read_failed", &without_number);
    assert_eq!(cause.detail(), Some(Detail::Io(std::io::ErrorKind::Other)));
    let from_os = std::io::Error::from_raw_os_error(2);
    assert_eq!(DiagnosticCause::io("core.files", "read_failed", &from_os).detail(), Some(Detail::OsError(2)));
    for text in [cause.to_string(), format!("{cause:?}")] {
        assert!(!text.contains("taro") && !text.contains("secret") && !text.contains('/'), "{text}");
        assert!(only_names_and_numbers(&text), "{text}");
    }
}

#[test]
fn a_failure_keeps_its_code_beside_a_cause_made_the_same_way() {
    let failure = Failure::new(7_u8, "speech_server.ready", "tasks_mismatch");
    assert_eq!((failure.code, failure.cause), (7, DiagnosticCause::new("speech_server.ready", "tasks_mismatch")));
    let error = std::io::Error::other("/home/taro/model.gguf");
    let failure = Failure::io('x', "speech_server.launch", "spawn_failed", &error);
    assert_eq!((failure.code, failure.cause), ('x', DiagnosticCause::io("speech_server.launch", "spawn_failed", &error)));
    assert!(!format!("{failure:?}").contains("taro"), "{failure:?}");
}

#[test]
fn a_child_s_end_gives_its_exit_status_or_the_signal_that_ended_it() {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        // The wait status of a child that exited with 3, and of one that SIGKILL ended.
        let exited = DiagnosticCause::exit("speech_server.launch", "exited", std::process::ExitStatus::from_raw(3 << 8));
        assert_eq!(exited.to_string(), "speech_server.launch: exited (exit status 3)");
        let killed = DiagnosticCause::exit("speech_server.launch", "exited", std::process::ExitStatus::from_raw(9));
        assert_eq!(killed.detail(), Some(Detail::Signal(9)));
        assert_eq!(killed.to_string(), "speech_server.launch: exited (signal 9)");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::ExitStatusExt;
        // STATUS_DLL_NOT_FOUND: an NTSTATUS is the exit status, as a negative number.
        let cause = DiagnosticCause::exit("speech_server.launch", "exited", std::process::ExitStatus::from_raw(0xC000_0135));
        assert_eq!(cause.to_string(), "speech_server.launch: exited (exit status -1073741515)");
    }
}

#[test]
fn display_and_debug_hold_only_names_and_numbers() {
    let details = [
        None,
        Some(Detail::OsError(-2147024891)),
        Some(Detail::Io(std::io::ErrorKind::PermissionDenied)),
        Some(Detail::ExitStatus(137)),
        Some(Detail::Signal(11)),
        Some(Detail::HttpStatus(429)),
    ];
    for (origin, reason) in [("speech_server.launch", "speech_server_exited"), ("/tmp/x", "a b"), ("transcription.providers", "TRANSCRIPTION_API_TIMEOUT")] {
        for detail in details {
            let mut cause = DiagnosticCause::new(origin, reason);
            if let Some(detail) = detail {
                cause = cause.with(detail);
            }
            for text in [cause.to_string(), format!("{cause:?}")] {
                assert!(only_names_and_numbers(&text), "{text}");
                assert!(!text.contains('/') && !text.contains('\\') && !text.contains('@') && !text.contains('='), "{text}");
            }
        }
    }
}
