//! Why a failure happened, for the diagnostic log.

use std::fmt;

/// Why a failure happened: where, the lower layer's own reason, and at most one number from the
/// OS or the other end. Only the diagnostic log holds the detail. The local summary counts
/// the two fixed names by [`crate::UiErrorCode`]. Usage events get the code alone.
///
/// It cannot carry anything private. The two names are `&'static str`, written in the code,
/// never text made at run time, and a name with anything but ASCII letters, digits and `_`, `.`,
/// `-`, `:` (a path, an address, a sentence) is held as [`UNNAMED`] instead. The detail is a
/// number or an I/O error's kind, never its message. So no text the user wrote, said or read, no
/// device, user or file name, no address and no key reaches a log through a cause, whatever
/// failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiagnosticCause {
    origin: &'static str,
    reason: &'static str,
    detail: Option<Detail>,
}

/// The one number a cause may add.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Detail {
    /// The OS's error number (`errno`, `GetLastError`, an `HRESULT`).
    OsError(i32),
    /// The kind of an I/O error that has no OS number, without its message.
    Io(std::io::ErrorKind),
    /// The exit status of a child process.
    ExitStatus(i32),
    /// The signal that ended a child process, which then has no exit status (Unix).
    Signal(i32),
    /// The HTTP status a server answered with.
    HttpStatus(u16),
}

/// What a name that a log may not hold is written as.
pub const UNNAMED: &str = "unnamed";
/// The longest name a cause keeps.
pub const MAX_NAME: usize = 64;

impl DiagnosticCause {
    /// A cause: `origin` names where it happened (`voice_conversion.worker`), `reason` the lower
    /// layer's own code (`managed_setup_timeout`).
    pub const fn new(origin: &'static str, reason: &'static str) -> Self {
        Self { origin: name(origin), reason: name(reason), detail: None }
    }

    /// The cause of an I/O error: its OS number, else its kind. The message is left out, since
    /// it may name a file.
    pub fn io(origin: &'static str, reason: &'static str, error: &std::io::Error) -> Self {
        let detail = match error.raw_os_error() {
            Some(number) => Detail::OsError(number),
            None => Detail::Io(error.kind()),
        };
        Self::new(origin, reason).with(detail)
    }

    /// The cause of a child process's end: its exit status, else the signal that ended it (Unix),
    /// else no number.
    pub fn exit(origin: &'static str, reason: &'static str, status: std::process::ExitStatus) -> Self {
        let cause = Self::new(origin, reason);
        if let Some(code) = status.code() {
            return cause.with(Detail::ExitStatus(code));
        }
        #[cfg(unix)]
        if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
            return cause.with(Detail::Signal(signal));
        }
        cause
    }

    pub const fn with(mut self, detail: Detail) -> Self {
        self.detail = Some(detail);
        self
    }

    pub const fn origin(&self) -> &'static str {
        self.origin
    }

    pub const fn reason(&self) -> &'static str {
        self.reason
    }

    pub const fn detail(&self) -> Option<Detail> {
        self.detail
    }
}

impl fmt::Display for DiagnosticCause {
    /// `origin: reason`, then the detail: `(os error 5)`, `(io NotFound)`, `(exit status 1)`,
    /// `(signal 9)`, `(http 503)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.origin, self.reason)?;
        match self.detail {
            None => Ok(()),
            Some(Detail::OsError(number)) => write!(f, " (os error {number})"),
            Some(Detail::Io(kind)) => write!(f, " (io {kind:?})"),
            Some(Detail::ExitStatus(status)) => write!(f, " (exit status {status})"),
            Some(Detail::Signal(signal)) => write!(f, " (signal {signal})"),
            Some(Detail::HttpStatus(status)) => write!(f, " (http {status})"),
        }
    }
}

/// Whether a log may hold `text` as a name: 1 to [`MAX_NAME`] ASCII letters, digits, `_`, `.`,
/// `-` or `:`.
pub const fn is_name(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_NAME {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !(b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-' || b == b':') {
            return false;
        }
        i += 1;
    }
    true
}

const fn name(text: &'static str) -> &'static str {
    if is_name(text) { text } else { UNNAMED }
}
