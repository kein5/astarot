use astarot_error_codes::DiagnosticCause;
use std::fmt;

/// What can go wrong while loading models or converting audio.
///
/// Messages never include audio samples or user text; paths are left to the caller.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not what its format says it should be.
    #[error("malformed {kind}: {detail}")]
    Format { kind: &'static str, detail: String },
    /// The file is well-formed but uses something this runtime does not implement.
    #[error("unsupported {kind}: {detail}")]
    Unsupported { kind: &'static str, detail: String },
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("inference backend error: {0}")]
    Backend(String),
    /// The requested device (the GPU) could not be used. Nothing falls back to the CPU.
    #[error("device unavailable: {0}")]
    DeviceUnavailable(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn format(kind: &'static str, detail: impl fmt::Display) -> Self {
        Error::Format { kind, detail: detail.to_string() }
    }

    pub(crate) fn unsupported(kind: &'static str, detail: impl fmt::Display) -> Self {
        Error::Unsupported { kind, detail: detail.to_string() }
    }

    pub(crate) fn invalid(detail: impl fmt::Display) -> Self {
        Error::Invalid(detail.to_string())
    }

    /// Why loading or converting failed, for a diagnostic log (#1350): the variant and the kind of
    /// file, and an I/O error's number or kind. Never the detail, which may quote a library's
    /// message with a path in it.
    pub fn cause(&self) -> DiagnosticCause {
        match self {
            Error::Io(error) => DiagnosticCause::io("rvc_runtime", "io", error),
            Error::Format { kind, .. } => DiagnosticCause::new("rvc_runtime.format", name_of(kind)),
            Error::Unsupported { kind, .. } => DiagnosticCause::new("rvc_runtime.unsupported", name_of(kind)),
            Error::Invalid(_) => DiagnosticCause::new("rvc_runtime", "invalid_input"),
            Error::Backend(_) => DiagnosticCause::new("rvc_runtime", "backend"),
            Error::DeviceUnavailable(_) => DiagnosticCause::new("rvc_runtime", "device_unavailable"),
        }
    }
}

/// The kind of a file as a name a log may hold.
fn name_of(kind: &'static str) -> &'static str {
    match kind {
        "audio file" => "audio_file",
        "checkpoint" => "checkpoint",
        "feature extractor" => "feature_extractor",
        "feature extractor checkpoint" => "feature_extractor_checkpoint",
        "index" => "index",
        "pitch extractor" => "pitch_extractor",
        "voice model" => "voice_model",
        other => other,
    }
}

impl From<ort::Error> for Error {
    fn from(error: ort::Error) -> Self {
        Error::Backend(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cause_names_the_failure_and_never_its_detail() {
        let private = "/home/taro/voices/secret.pth: what I said";
        let errors = [
            Error::Io(std::io::Error::other(private)),
            Error::format("voice model", private),
            Error::unsupported("feature extractor checkpoint", private),
            Error::invalid(private),
            Error::Backend(private.into()),
            Error::DeviceUnavailable(private.into()),
        ];
        let causes: Vec<String> = errors.iter().map(|error| error.cause().to_string()).collect();
        assert_eq!(
            causes,
            [
                "rvc_runtime: io (io Other)",
                "rvc_runtime.format: voice_model",
                "rvc_runtime.unsupported: feature_extractor_checkpoint",
                "rvc_runtime: invalid_input",
                "rvc_runtime: backend",
                "rvc_runtime: device_unavailable",
            ]
        );
        for cause in &causes {
            assert!(!cause.contains("taro") && !cause.contains('/'), "{cause}");
        }
    }
}
