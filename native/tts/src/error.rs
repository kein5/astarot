//! Fixed failure codes. Never server bodies, text, voice data or OS messages.

use std::fmt;

use crate::code::Code;

/// A safe speech failure code, such as `transport_error` or `http_503`.
///
/// The code is one of this crate's ([`Code`]), the HTTP status a server answered with, or a fixed
/// code another crate reported through the speech (an output device's, the voice changer's, a
/// caller's reason for a cancellation), carried as it is.
///
/// A `transport_error` also carries how the server's answer failed to arrive, as one fixed word
/// ([`SpeechError::detail`]; #861). Two errors are the same when their codes are: the detail only
/// tells failures of one code apart in the speech's status.
#[derive(Debug, Clone)]
pub struct SpeechError {
    failure: Failure,
    detail: Option<&'static str>,
}

#[derive(Debug, Clone)]
enum Failure {
    Own(Code),
    /// `http_<status>`, kept as the status and its wire string.
    Http { status: u16, wire: Box<str> },
    Reported(Box<str>),
}

impl PartialEq for SpeechError {
    fn eq(&self, other: &Self) -> bool {
        self.code() == other.code()
    }
}

impl Eq for SpeechError {}

impl PartialEq<Code> for SpeechError {
    fn eq(&self, code: &Code) -> bool {
        self.own() == Some(*code)
    }
}

impl SpeechError {
    pub const fn new(code: Code) -> Self {
        Self { failure: Failure::Own(code), detail: None }
    }

    /// `transport_error`, and how the answer failed: `socket`, `ended_early`, `malformed`,
    /// `stalled` (a send or a receive passed its time limit) or `interrupted`.
    pub const fn transport(detail: &'static str) -> Self {
        Self { failure: Failure::Own(Code::TransportError), detail: Some(detail) }
    }

    /// `http_<status>`. The status is a number the server chose, never its body.
    pub fn http_status(status: u16) -> Self {
        Self { failure: Failure::Http { status, wire: format!("http_{status}").into() }, detail: None }
    }

    /// A fixed code another crate reported (an output device's, the conversion's, a caller's
    /// reason for a cancellation). One of this crate's codes, handed back, is read as such.
    pub fn from_code(code: &str) -> Self {
        match Code::from_wire(code) {
            Some(own) => Self::new(own),
            None => Self { failure: Failure::Reported(code.into()), detail: None },
        }
    }

    pub fn code(&self) -> &str {
        match &self.failure {
            Failure::Own(code) => code.as_str(),
            Failure::Http { wire, .. } => wire,
            Failure::Reported(code) => code,
        }
    }

    /// The code, when it is one of this crate's.
    pub fn own(&self) -> Option<Code> {
        match self.failure {
            Failure::Own(code) => Some(code),
            Failure::Http { .. } | Failure::Reported(_) => None,
        }
    }

    /// The status a server answered with, for an `http_<status>`.
    pub fn http(&self) -> Option<u16> {
        match self.failure {
            Failure::Http { status, .. } => Some(status),
            Failure::Own(_) | Failure::Reported(_) => None,
        }
    }

    /// One fixed word that says more about the code, when there is one (only `transport_error`
    /// has one). Never a server body, text, voice data or an OS message.
    pub fn detail(&self) -> Option<&'static str> {
        self.detail
    }
}

impl From<Code> for SpeechError {
    fn from(code: Code) -> Self {
        Self::new(code)
    }
}

impl fmt::Display for SpeechError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for SpeechError {}

/// Why one utterance failed, in the three classes the status reports.
///
/// The Python worker distinguished `SpeechError` (its code is safe to show),
/// `ValueError` (settings or language; its message may quote input, so only
/// `language_or_text_unavailable` is shown) and anything else (an output or
/// driver failure, shown as `audio_output_error`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TtsError {
    Speech(SpeechError),
    /// The selected mode has no text, the language is unknown, or the server
    /// selection is invalid. The message is for developers and is never shown.
    Unavailable(&'static str),
    /// An output device, conversion or other dependency failed.
    Output,
}

impl TtsError {
    /// The code put into status and failure reports.
    pub fn failure_code(&self) -> &str {
        match self {
            TtsError::Speech(error) => error.code(),
            TtsError::Unavailable(_) => Code::LanguageOrTextUnavailable.as_str(),
            TtsError::Output => Code::AudioOutputError.as_str(),
        }
    }

    /// The fixed word the status keeps beside the code ([`SpeechError::detail`]).
    pub fn failure_detail(&self) -> Option<&'static str> {
        match self {
            TtsError::Speech(error) => error.detail(),
            TtsError::Unavailable(_) | TtsError::Output => None,
        }
    }
}

impl From<SpeechError> for TtsError {
    fn from(error: SpeechError) -> Self {
        TtsError::Speech(error)
    }
}

impl fmt::Display for TtsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.failure_code())
    }
}

impl std::error::Error for TtsError {}

#[cfg(test)]
mod tests {
    use super::{Code, SpeechError, TtsError};

    #[test]
    fn a_speech_error_is_a_code_of_the_table_a_status_or_another_crates_code() {
        let own = SpeechError::new(Code::EmptyPcm);
        assert_eq!((own.code(), own.own(), own.http(), own.detail()), ("empty_pcm", Some(Code::EmptyPcm), None, None));
        assert_eq!(own, Code::EmptyPcm);
        let status = SpeechError::http_status(503);
        assert_eq!((status.code(), status.own(), status.http()), ("http_503", None, Some(503)));
        assert_eq!(status.to_string(), "http_503");
        let transport = SpeechError::transport("stalled");
        assert_eq!((transport.code(), transport.detail()), ("transport_error", Some("stalled")));
        // The detail does not make it another failure.
        assert_eq!(transport, SpeechError::transport("socket"));
        // Another crate's code is carried as it is; one of this crate's, handed back, is its own.
        let output = SpeechError::from_code("output_disconnected");
        assert_eq!((output.code(), output.own()), ("output_disconnected", None));
        assert_eq!(SpeechError::from_code("cancelled").own(), Some(Code::Cancelled));
        assert_ne!(output, own);
    }

    #[test]
    fn the_status_names_the_classes_of_failure_by_their_codes() {
        assert_eq!(TtsError::Speech(SpeechError::http_status(500)).failure_code(), "http_500");
        assert_eq!(TtsError::Unavailable("no language").failure_code(), "language_or_text_unavailable");
        assert_eq!(TtsError::Output.failure_code(), "audio_output_error");
        assert_eq!(TtsError::Speech(SpeechError::transport("socket")).failure_detail(), Some("socket"));
    }
}
