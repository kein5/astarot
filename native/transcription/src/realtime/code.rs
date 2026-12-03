//! The codes of realtime recognition's own failures, in one table (#1350).
//!
//! A row gives the wire string a code goes by in the session's state, the failure reports and the
//! logs. The macro builds [`Code`] and the lookup by wire string from the same rows, so a session
//! or a delivery cannot fail with a code that has no row, and two codes cannot share a wire string
//! (the lookup's `match` would get an unreachable arm, which the crate denies).
//!
//! Why a session failed (the server's error, a broken connection, a capture's own code) is not a
//! code: it goes to the diagnostic log as a [`astarot_error_codes::DiagnosticCause`], and the
//! state says only the code. `asr_capture_start_timeout` and `asr_capture_stream_create_failed`
//! are in the audio route's table too (`astarot_audio_routing::Code`): a capture raises them, and
//! a session reports them as its own, since the screens have words for both (#1300).

macro_rules! codes {
    ($($variant:ident = $wire:literal;)*) => {
        /// One of realtime recognition's failure codes. Codes never carry the server's words,
        /// text, audio, a device name or an address.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Code {
            $($variant,)*
        }

        impl Code {
            /// Every code, in the order of the table.
            pub const ALL: &'static [Code] = &[$(Code::$variant,)*];

            /// The string the state, the reports and the logs know the code by.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Code::$variant => $wire,)*
                }
            }

            /// The code with this wire string, read against the table.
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
    // A start that is refused or cannot begin: a session or a delivery started twice or whose
    // thread could not be made, and a language the model does not take.
    RealtimeSessionSingleUse = "realtime_session_single_use";
    RealtimeStartFailed = "realtime_start_failed";
    RealtimeLanguageAutoUnsupported = "realtime_language_auto_unsupported";
    RealtimeLanguageUnsupported = "realtime_language_unsupported";

    // A running session that ends: the server or the connection to it, an utterance the server
    // does not finish in time, and a mailbox the delivery does not empty.
    RealtimeSessionFailed = "realtime_session_failed";
    RealtimeAsrTimeout = "realtime_asr_timeout";
    RealtimeUpdatesOverflow = "realtime_updates_overflow";

    // The capture: one that failed or stopped delivering, one that did not stop, and the two
    // failed opens the screens tell apart (#1300).
    RealtimeCaptureFailed = "realtime_capture_failed";
    RealtimeCaptureStopFailed = "realtime_capture_stop_failed";
    AsrCaptureStartTimeout = "asr_capture_start_timeout";
    AsrCaptureStreamCreateFailed = "asr_capture_stream_create_failed";

    // The delivery of the finals: a queue that is full, and a final whose processing failed.
    RealtimeFinalQueueFull = "realtime_final_queue_full";
    RealtimeFinalFailed = "realtime_final_failed";
}

#[cfg(test)]
mod tests {
    use super::Code;
    use astarot_error_codes::{Area, UiErrorCode};

    #[test]
    fn every_code_is_found_by_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(Code::from_wire(code.as_str()), Some(code));
            assert_eq!(code.to_string(), code.as_str());
        }
        assert_eq!(Code::from_wire("anything"), None);
    }

    #[test]
    fn the_codes_reported_as_their_own_are_the_realtime_areas() {
        // The core's table (`astarot-error-codes`) reports these by their own code under the
        // realtime area; the others as `realtime_failed_other`. A new code is one of the others
        // until the core's table gets a row for it.
        let own: Vec<&str> = Code::ALL
            .iter()
            .filter(|code| {
                UiErrorCode::from_wire(code.as_str()).is_some_and(|known| known.area() == Some(Area::Realtime))
            })
            .map(|code| code.as_str())
            .collect();
        assert_eq!(
            own,
            [
                "realtime_session_failed",
                "realtime_asr_timeout",
                "realtime_capture_failed",
                "realtime_capture_stop_failed",
                "asr_capture_start_timeout",
                "asr_capture_stream_create_failed",
            ]
        );
        for &code in Code::ALL {
            let known = UiErrorCode::from_wire(code.as_str());
            assert!(known.is_none_or(|known| known.area() == Some(Area::Realtime)), "{code} is another area's");
        }
    }

    #[test]
    fn the_two_failed_opens_are_the_audio_routes_codes_too() {
        for code in [Code::AsrCaptureStartTimeout, Code::AsrCaptureStreamCreateFailed] {
            assert!(astarot_audio_routing::Code::from_wire(code.as_str()).is_some(), "{code}");
        }
    }
}
