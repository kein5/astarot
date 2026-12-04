use crate::code::{Code, Group};
use astarot_error_codes::DiagnosticCause;
use std::fmt;

/// What kind of failure a code is. Each code has one ([`Code::kind`]): some callers act on it,
/// for example a monitor reports `monitor_<code>` only for speech output failures, and the voice
/// routes show a control failure's own code but their own for the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Speech could not be played: the output, or the playback the speech was cancelled from.
    Speech,
    /// A route, a device or a helper could not be controlled.
    Control,
    /// The request itself was not one the crate can act on.
    Request,
}

/// A failure, as a stable code that the UI and logs may show, and, when one is known, why it
/// happened for the diagnostic log ([`Error::cause`]).
///
/// The code is one of this crate's ([`Code`]) or a speech failure another crate reports through
/// a playback token by its own fixed code ([`Error::reported_speech`]). Codes never carry device
/// names, driver messages, text or audio, and a cause only fixed names and numbers.
#[derive(Debug, Clone)]
pub struct Error {
    code: Failure,
    cause: Option<DiagnosticCause>,
}

#[derive(Debug, Clone)]
enum Failure {
    Own(Code),
    /// Another crate's speech failure code, carried as it is.
    Reported(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub const fn new(code: Code) -> Self {
        Self { code: Failure::Own(code), cause: None }
    }

    /// A failure and why it happened, for the diagnostic log.
    pub const fn caused(code: Code, cause: DiagnosticCause) -> Self {
        Self { code: Failure::Own(code), cause: Some(cause) }
    }

    /// A speech failure another crate reported by its own fixed code: a playback token's, or the
    /// reason a playback was cancelled with. It is a [`Kind::Speech`] failure.
    pub fn reported_speech(code: impl Into<String>) -> Self {
        Self { code: Failure::Reported(code.into()), cause: None }
    }

    /// The code as the UI and the logs know it.
    pub fn code(&self) -> &str {
        match &self.code {
            Failure::Own(code) => code.as_str(),
            Failure::Reported(code) => code,
        }
    }

    /// The code, when it is one of this crate's.
    pub fn own(&self) -> Option<Code> {
        match self.code {
            Failure::Own(code) => Some(code),
            Failure::Reported(_) => None,
        }
    }

    pub fn kind(&self) -> Kind {
        self.own().map_or(Kind::Speech, Code::kind)
    }

    /// The group of the code. Another crate's code is of the group its wire string has in the
    /// table, and [`Group::Other`] when the table does not list it.
    pub fn group(&self) -> Group {
        match &self.code {
            Failure::Own(code) => code.group(),
            Failure::Reported(code) => Code::from_wire(code).map_or(Group::Other, Code::group),
        }
    }

    /// Why the failure happened, when the code alone does not say: fixed names and numbers only.
    pub fn cause(&self) -> Option<&DiagnosticCause> {
        self.cause.as_ref()
    }

    pub fn is(&self, code: Code) -> bool {
        self.code() == code.as_str()
    }
}

impl From<Code> for Error {
    fn from(code: Code) -> Self {
        Self::new(code)
    }
}

/// Two errors are the same failure when their codes say the same: the cause is only for the log.
impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        self.code() == other.code()
    }
}

impl Eq for Error {}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for Error {}
