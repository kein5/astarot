//! Why a server failed, for the diagnostic log (#1796).
//!
//! A run fails with one of the fixed codes of [`Code`], which its owner and the UI get. Why it
//! failed is a [`DiagnosticCause`]: where, as one of the origins below, and a fixed reason, with
//! the OS's error number, the server's exit status or the HTTP status it answered with. The run
//! writes it through the process-wide sink of `astarot-error-codes`, which the core points at its
//! `error.log`, as the last step of the run's thread: after the failure was told, so that a slow
//! write holds up no one (`docs/spec/error-convention.md`, "Causes").
//!
//! A cause never holds what the server printed. When speech.cpp printed a failure line before it
//! ended, the line's category is read against [`EngineCode`], and only the row's name leaves.

use astarot_error_codes::DiagnosticCause;

use crate::Code;

/// The bundle: no build of it passed its check.
pub(crate) const BUNDLE: &str = "speech_server.bundle";
/// The server's process and the threads that watch it: their start, the wait for the process,
/// and how it ended (its exit status, and speech.cpp's own code when it printed one).
pub(crate) const LAUNCH: &str = "speech_server.launch";
/// What the server printed: a line over the limit, or a ready line whose port is not one.
pub(crate) const OUTPUT: &str = "speech_server.output";
/// The start's deadline, and the checks once the server listens.
pub(crate) const READY: &str = "speech_server.ready";
/// The end of a run that was not seen through: the child or the standby did not end in time.
pub(crate) const CLEANUP: &str = "speech_server.cleanup";
/// The owner's hook for the end.
pub(crate) const HOOKS: &str = "speech_server.hooks";
/// The low-latency standby's requests.
pub(crate) const STANDBY: &str = "speech_server.standby";

astarot_error_codes::code_table! {
    /// speech.cpp's own code for a failure: the category of the line it prints before it ends
    /// (`speech: <category>: ...` or `speech: <category> (<option>): ...`), which is the name of
    /// its C API's status (`speech_status_name`, speech.cpp 0.11).
    pub enum EngineCode {
        Internal = "internal";
        Io = "io";
        OutOfMemory = "out_of_memory";
        Device = "device";
        ModelFile = "model_file";
        OutOfRange = "out_of_range";
        Unsupported = "unsupported";
        InvalidArgument = "invalid_argument";
    }
}

impl EngineCode {
    /// The server's code for a failure of this kind, for the three that have a next step of their
    /// own for the user; a server that fails with another ends as [`Code::SpeechServerExited`].
    /// `model_file` is a model file it cannot read, which a download again fixes (#517).
    pub fn code(self) -> Option<Code> {
        match self {
            EngineCode::OutOfMemory => Some(Code::SpeechServerOutOfMemory),
            EngineCode::Device => Some(Code::SpeechServerDeviceFailed),
            EngineCode::ModelFile => Some(Code::SpeechServerModelUnreadable),
            _ => None,
        }
    }

    /// speech.cpp's code in one line it printed, with colour codes removed; None for any other
    /// line. Nothing of the line but the row's name leaves.
    pub fn of_line(line: &[u8]) -> Option<EngineCode> {
        let rest = line.strip_prefix(b"speech: ")?;
        let length = rest.iter().take_while(|byte| byte.is_ascii_lowercase() || **byte == b'_').count();
        let (category, after) = rest.split_at(length);
        if !(after.starts_with(b":") || after.starts_with(b" (")) {
            return None;
        }
        EngineCode::from_wire(std::str::from_utf8(category).ok()?)
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_code_comes_back_from_its_wire_string() {
        for &code in EngineCode::ALL {
            assert_eq!(EngineCode::from_wire(code.as_str()), Some(code), "{code}");
        }
        // speech.cpp names these two as statuses too, but never prints them as a failure.
        assert_eq!((EngineCode::from_wire("ok"), EngineCode::from_wire("cancelled")), (None, None));
    }

    #[test]
    fn a_failure_line_gives_speech_cpp_s_code_and_nothing_else_does() {
        assert_eq!(EngineCode::of_line(b"speech: io: cannot open /m/asr.gguf; check the path"), Some(EngineCode::Io));
        assert_eq!(EngineCode::of_line(b"speech: device (--device): no device"), Some(EngineCode::Device));
        assert_eq!(EngineCode::of_line(b"speech: invalid_argument (--speed): 9 is out of range"), Some(EngineCode::InvalidArgument));
        // Not a failure line: another word, the update notice, a line that only holds one.
        assert_eq!(EngineCode::of_line(b"speech: devices: x"), None);
        assert_eq!(EngineCode::of_line(b"speech: io"), None);
        assert_eq!(EngineCode::of_line(b"speech: 0.11.3 is out; run speech update to install it"), None);
        assert_eq!(EngineCode::of_line(b"speech: error while loading shared libraries: libvulkan.so.1"), None);
        assert_eq!(EngineCode::of_line(b"note speech: io: x"), None);
        assert_eq!(EngineCode::of_line(b""), None);
    }

    #[test]
    fn only_three_engine_codes_have_a_code_of_their_own() {
        let mapped: Vec<_> = EngineCode::ALL.iter().filter_map(|code| code.code().map(|told| (*code, told))).collect();
        assert_eq!(
            mapped,
            [
                (EngineCode::OutOfMemory, Code::SpeechServerOutOfMemory),
                (EngineCode::Device, Code::SpeechServerDeviceFailed),
                (EngineCode::ModelFile, Code::SpeechServerModelUnreadable),
            ]
        );
    }
}
