use std::fmt;

use astarot_error_codes::DiagnosticCause;

use crate::code::Code;

/// A failure of the voice changer, as a stable code the UI and the logs may show, and, when one is
/// known, why it happened for the diagnostic log ([`Error::cause`]).
///
/// The code is one of this crate's ([`Code`]) or one of the audio route's
/// ([`astarot_audio_routing::Error`]: a device, the managed route, the source bridge, a capture,
/// a cancellation), carried with its own cause. Codes never carry paths, device names, a worker's
/// output, text or audio, and a cause only fixed names and numbers.
#[derive(Debug, Clone)]
pub struct Error {
    failure: Failure,
    cause: Option<DiagnosticCause>,
}

#[derive(Debug, Clone)]
enum Failure {
    Own(Code),
    Route(astarot_audio_routing::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub const fn new(code: Code) -> Self {
        Self { failure: Failure::Own(code), cause: None }
    }

    /// A failure and why it happened, for the diagnostic log.
    pub const fn caused(code: Code, cause: DiagnosticCause) -> Self {
        Self { failure: Failure::Own(code), cause: Some(cause) }
    }

    /// The code as the UI and the logs know it.
    pub fn code(&self) -> &str {
        match &self.failure {
            Failure::Own(code) => code.as_str(),
            Failure::Route(error) => error.code(),
        }
    }

    /// The code, when it is one of this crate's.
    pub fn own(&self) -> Option<Code> {
        match self.failure {
            Failure::Own(code) => Some(code),
            Failure::Route(_) => None,
        }
    }

    /// The audio route's failure, when it is one.
    pub fn route(&self) -> Option<&astarot_audio_routing::Error> {
        match &self.failure {
            Failure::Own(_) => None,
            Failure::Route(error) => Some(error),
        }
    }

    pub fn is(&self, code: Code) -> bool {
        self.own() == Some(code)
    }

    /// Why the failure happened, when the code alone does not say: fixed names and numbers only.
    pub fn cause(&self) -> Option<&DiagnosticCause> {
        match &self.failure {
            Failure::Own(_) => self.cause.as_ref(),
            Failure::Route(error) => error.cause(),
        }
    }

    /// The cause a caller logs when it shows this failure by a code of its own: `origin: <this
    /// failure's code>`, with the number its cause holds.
    pub fn cause_as(&self, origin: &'static str) -> DiagnosticCause {
        match &self.failure {
            Failure::Own(code) => {
                let cause = DiagnosticCause::new(origin, code.as_str());
                match self.cause.and_then(|cause| cause.detail()) {
                    Some(detail) => cause.with(detail),
                    None => cause,
                }
            }
            Failure::Route(error) => astarot_audio_routing::report::cause_of(origin, error),
        }
    }

    /// The failure as a playback token reports it to an output: the audio route's as it is, this
    /// crate's as a speech failure by its code (`vc_block_expired`).
    pub fn into_speech(self) -> astarot_audio_routing::Error {
        match self.failure {
            Failure::Own(code) => astarot_audio_routing::Error::reported_speech(code.as_str()),
            Failure::Route(error) => error,
        }
    }
}

/// Tells the diagnostic log that `error` is shown as `shown`, a code of the caller's own, and why
/// (#1350): before, the error's own code was lost.
pub fn shown_as(origin: &'static str, shown: Code, error: &Error) {
    astarot_audio_routing::report::reporter().diagnostic(shown.as_str(), &error.cause_as(origin));
}

/// Leaves why `error` happened in the diagnostic log, under its own code, when its cause says
/// more than the code.
pub fn log_cause(error: &Error) {
    if let Some(cause) = error.cause() {
        astarot_audio_routing::report::reporter().diagnostic(error.code(), cause);
    }
}

impl From<Code> for Error {
    fn from(code: Code) -> Self {
        Self::new(code)
    }
}

impl From<astarot_audio_routing::Error> for Error {
    fn from(error: astarot_audio_routing::Error) -> Self {
        Self { failure: Failure::Route(error), cause: None }
    }
}

impl From<astarot_audio_routing::Code> for Error {
    fn from(code: astarot_audio_routing::Code) -> Self {
        astarot_audio_routing::Error::new(code).into()
    }
}

/// Two errors are the same failure when their codes say the same: the cause is only for the log.
impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        self.code() == other.code()
    }
}

impl Eq for Error {}

impl PartialEq<Code> for Error {
    fn eq(&self, code: &Code) -> bool {
        self.is(*code)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for Error {}

/// The process-wide reporter, recording the diagnostic lines it is told, for the tests of the
/// causes.
#[cfg(test)]
pub(crate) mod recorded {
    use std::sync::{Arc, Mutex, OnceLock};

    use astarot_audio_routing::report::Reporter;
    use astarot_error_codes::DiagnosticCause;

    #[derive(Default)]
    struct Lines(Mutex<Vec<String>>);

    impl Reporter for Lines {
        fn log(&self, _: &str) {}
        fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
            self.0.lock().unwrap().push(format!("{code}: {cause}"));
        }
    }

    fn lines() -> &'static Arc<Lines> {
        static LINES: OnceLock<Arc<Lines>> = OnceLock::new();
        LINES.get_or_init(|| {
            let lines = Arc::new(Lines::default());
            astarot_audio_routing::report::set_reporter(lines.clone());
            lines
        })
    }

    /// Records from now on.
    pub(crate) fn start() {
        lines();
    }

    /// The lines recorded so far whose cause is from `origin`. The tests run at once, so each
    /// names an origin of its own.
    pub(crate) fn from(origin: &str) -> Vec<String> {
        let marker = format!(": {origin}: ");
        lines().0.lock().unwrap().iter().filter(|line| line.contains(&marker)).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Code, Error, recorded};
    use astarot_error_codes::{DiagnosticCause, Detail};

    #[test]
    fn an_error_is_its_code_and_keeps_the_routes_as_they_are() {
        let own = Error::new(Code::VcSinkChanged);
        assert_eq!((own.code(), own.own(), own.route().is_none()), ("vc_sink_changed", Some(Code::VcSinkChanged), true));
        assert!(own.is(Code::VcSinkChanged) && !own.is(Code::VcWorkerEof));
        assert_eq!(own, Code::VcSinkChanged);
        assert!(own != Code::VcWorkerEof);
        assert_eq!(own.to_string(), "vc_sink_changed");

        let caused = astarot_audio_routing::Error::caused(astarot_audio_routing::Code::OutputFailed, DiagnosticCause::new("audio.wasapi", "write_failed").with(Detail::OsError(5)));
        let route = Error::from(caused);
        assert_eq!((route.code(), route.own()), ("output_failed", None));
        assert_eq!(route.route().map(astarot_audio_routing::Error::code), Some("output_failed"));
        assert_eq!(route.cause().map(DiagnosticCause::reason), Some("write_failed"), "the route's own cause is kept");
        assert!(!route.is(Code::VcOutputInvalid) && route != Code::VcOutputInvalid, "a route's code is not one of the crate's");
        // The same code is the same failure, whatever the cause.
        assert_eq!(route, Error::from(astarot_audio_routing::Code::OutputFailed));
        assert_ne!(route, own);
    }

    #[test]
    fn a_failure_shown_by_another_code_names_its_own_and_keeps_its_number() {
        let own = Error::caused(Code::VcWorkerFailed, DiagnosticCause::io("voice_conversion.worker", "spawn_failed", &std::io::Error::from_raw_os_error(2)));
        assert_eq!(own.cause_as("voice_conversion.direct").to_string(), "voice_conversion.direct: vc_worker_failed (os error 2)");
        assert_eq!(Error::new(Code::VcEngineUnavailable).cause_as("voice_conversion.direct").to_string(), "voice_conversion.direct: vc_engine_unavailable");
        let route = Error::from(astarot_audio_routing::Error::caused(astarot_audio_routing::Code::WasapiUnavailable, DiagnosticCause::new("audio.wasapi", "init").with(Detail::OsError(-1))));
        assert_eq!(route.cause_as("voice_conversion.direct").to_string(), "voice_conversion.direct: wasapi_unavailable (os error -1)");
    }

    #[test]
    fn a_cause_and_a_failure_shown_by_another_code_reach_the_diagnostic_log() {
        recorded::start();
        let spawn = DiagnosticCause::new("voice_conversion.test_logged", "spawn_failed").with(Detail::OsError(2));
        super::log_cause(&Error::caused(Code::VcWorkerFailed, spawn));
        // Without a cause, the code says all there is.
        super::log_cause(&Error::new(Code::VcSinkChanged));
        assert_eq!(recorded::from("voice_conversion.test_logged"), ["vc_worker_failed: voice_conversion.test_logged: spawn_failed (os error 2)"]);
        super::shown_as("voice_conversion.test_shown", Code::VcStartFailed, &Error::new(Code::VcEngineUnavailable));
        assert_eq!(recorded::from("voice_conversion.test_shown"), ["vc_start_failed: voice_conversion.test_shown: vc_engine_unavailable"]);
    }

    #[test]
    fn a_playback_token_reports_the_routes_code_or_this_crates_as_speech() {
        let expired = Error::new(Code::VcBlockExpired).into_speech();
        assert_eq!((expired.code(), expired.kind(), expired.group()), ("vc_block_expired", astarot_audio_routing::Kind::Speech, astarot_audio_routing::Group::Conversion));
        let cancelled = Error::from(astarot_audio_routing::Code::Cancelled).into_speech();
        assert_eq!(cancelled.own(), Some(astarot_audio_routing::Code::Cancelled));
    }
}
