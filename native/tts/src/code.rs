//! The codes of text to speech's own failures, in one table (#1350).
//!
//! A row gives the wire string a code goes by in the speech's status, the failure reports and the
//! logs. The macro builds [`Code`] and the lookup by wire string from the same rows, so a failure
//! cannot be raised by a code without a row, and two codes cannot share a wire string (the
//! lookup's `match` would get an unreachable arm, which the crate denies).
//!
//! A server's HTTP status (`http_503`) is not a row: it is the number the server answered with
//! ([`crate::SpeechError::http_status`]). The codes another crate reports through a speech (an
//! output device's, the voice changer's) are that crate's, carried as they are
//! ([`crate::SpeechError::from_code`]).

macro_rules! codes {
    ($($variant:ident = $wire:literal;)*) => {
        /// One of text to speech's failure codes. Codes never carry server bodies, text, voice
        /// data or OS messages.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Code {
            $($variant,)*
        }

        impl Code {
            /// Every code, in the order of the table.
            pub const ALL: &'static [Code] = &[$(Code::$variant,)*];

            /// The string the status, the reports and the logs know the code by.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Code::$variant => $wire,)*
                }
            }

            /// The code with this wire string: what another crate handed back, read against the
            /// table.
            pub fn from_wire(wire: &str) -> Option<Code> {
                match wire {
                    $($wire => Some(Code::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

codes! {
    // A request that is not sent: its text, seed or instructions, or the engine's voice or
    // language.
    InvalidText = "invalid_text";
    InvalidSeed = "invalid_seed";
    InvalidInstructions = "invalid_instructions";
    TtsSeedUnsupported = "tts_seed_unsupported";
    TtsSeedOutOfRange = "tts_seed_out_of_range";
    TtsInstructionsUnsupported = "tts_instructions_unsupported";
    TtsEngineVoiceUnset = "tts_engine_voice_unset";
    TtsEngineVoiceMissing = "tts_engine_voice_missing";
    TtsEngineLanguage = "tts_engine_language";

    // A server or an engine that cannot answer. `transport_error` carries how its answer failed
    // to arrive (`SpeechError::detail`).
    SpeechServerNotReady = "speech_server_not_ready";
    TransportError = "transport_error";
    FirstAudioTimeout = "first_audio_timeout";
    ResponseTooLarge = "response_too_large";
    TtsModelOptionsUnavailable = "tts_model_options_unavailable";
    TtsEngineNotReady = "tts_engine_not_ready";
    TtsEngineQueryFailed = "tts_engine_query_failed";
    TtsEngineSynthesisFailed = "tts_engine_synthesis_failed";

    // In-app VOICEVOX's worker (ADR-019) that could not be started, ended, or did not answer in
    // time. The worker's own codes (`astarot_voicevox::protocol::codes`) are reported as they are.
    VoicevoxWorkerFailed = "voicevox_worker_failed";
    VoicevoxWorkerExited = "voicevox_worker_exited";
    VoicevoxWorkerStalled = "voicevox_worker_stalled";

    // An answer that is not audio the app can play.
    ExpectedPcm = "expected_pcm";
    TruncatedPcm = "truncated_pcm";
    TruncatedHttp = "truncated_http";
    EmptyPcm = "empty_pcm";
    InvalidWav = "invalid_wav";
    UnsupportedWav = "unsupported_wav";
    InvalidSampleRate = "invalid_sample_rate";
    AudioDurationLimit = "audio_duration_limit";

    // Audio that could not be played: the output's format changed, a write the output refused,
    // or no conversion to speak through.
    FormatChanged = "format_changed";
    OutputWriteInvalid = "output_write_invalid";
    ConversionUnavailable = "conversion_unavailable";

    // Why an utterance was cancelled (`CancelToken::cancel_with`).
    Cancelled = "cancelled";
    RequestTimeout = "request_timeout";
    SpeechExpired = "speech_expired";
    ServerUnavailable = "server_unavailable";

    // The status's codes of the failures that are not speech errors (`TtsError`).
    LanguageOrTextUnavailable = "language_or_text_unavailable";
    AudioOutputError = "audio_output_error";
}

#[cfg(test)]
mod tests {
    use super::Code;

    #[test]
    fn every_code_is_found_by_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(Code::from_wire(code.as_str()), Some(code));
            assert_eq!(code.to_string(), code.as_str());
            assert!(!code.as_str().starts_with("http_"), "an HTTP status is not a row: {code}");
        }
        assert_eq!(Code::from_wire("http_503"), None);
        assert_eq!(Code::from_wire("anything"), None);
    }
}
