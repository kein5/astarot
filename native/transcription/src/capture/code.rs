//! The codes a capture of this crate fails with, in one table (#1796).
//!
//! A row gives the wire string a code goes by in a refused start's reason, the realtime settings'
//! endpoint list and the logs. The convention's macro (`astarot_error_codes::code_table!`) builds
//! [`Code`] and the lookup by wire string from the same rows, so an open or a list cannot fail
//! with a code that has no row, and two codes cannot share a wire string.
//!
//! A capture also fails with the audio route's own codes (`astarot_audio_routing::Code`), carried
//! as the route's error ([`super::CaptureError::Route`]). The codes this crate raises itself that the
//! route raises too have a row in both tables, with the same wire string: the route raises them
//! when it opens a device, this crate when it checks an endpoint before the route is asked.

astarot_error_codes::code_table! {
    /// One of the codes a capture of this crate fails with. Codes never carry a device's or an
    /// endpoint's name, or what the system said.
    pub enum Code {
        // The endpoint asked for: one this crate never opens (one of ASTAROT's own nodes, or a
        // name with a NUL or longer than 512 bytes), one that carries ASTAROT's own output, one
        // that is no longer the node it was chosen as, and a device row with no endpoint.
        AsrCaptureEndpointInvalid = "asr_capture_endpoint_invalid";
        AsrCaptureFeedbackEndpoint = "asr_capture_feedback_endpoint";
        AsrCaptureEndpointChanged = "asr_capture_endpoint_changed";
        AsrCaptureEndpointMissing = "asr_capture_endpoint_missing";

        // The open: a stream that could not be made, a capture that gave no audio in time, and a
        // receiver that refused the audio.
        AsrCaptureStreamCreateFailed = "asr_capture_stream_create_failed";
        AsrCaptureAppLoopbackUnsupported = "asr_capture_app_loopback_unsupported";
        AsrCaptureStartTimeout = "asr_capture_start_timeout";
        AsrCaptureConsumerClosed = "asr_capture_consumer_closed";

        // The platform: the recorder's device rows, which only Windows opens, and a system with
        // no capture at all.
        AsrCaptureWindowsOnly = "asr_capture_windows_only";
        RealtimePlatformUnsupported = "realtime_platform_unsupported";

        // The endpoints: a graph that could not be read, and the system's default.
        RealtimeGraphUnavailable = "realtime_graph_unavailable";
        RealtimeDefaultEndpointMissing = "realtime_default_endpoint_missing";
        RealtimeDefaultEndpointFeedback = "realtime_default_endpoint_feedback";
    }
}

#[cfg(test)]
mod tests {
    use super::Code;
    use astarot_error_codes::{Family, UiErrorCode};

    #[test]
    fn every_code_is_found_by_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(Code::from_wire(code.as_str()), Some(code));
            assert_eq!(code.to_string(), code.as_str());
        }
        assert_eq!(Code::from_wire("anything"), None);
    }

    #[test]
    fn the_codes_the_audio_route_raises_too_are_rows_of_its_table() {
        // The route raises these when it opens a device (WASAPI, PipeWire) or reads the system's
        // default; this crate when it checks an endpoint first. The others are this crate's alone.
        let shared: Vec<&str> = Code::ALL
            .iter()
            .filter(|code| astarot_audio_routing::Code::from_wire(code.as_str()).is_some())
            .map(|code| code.as_str())
            .collect();
        assert_eq!(
            shared,
            [
                "asr_capture_endpoint_changed",
                "asr_capture_endpoint_missing",
                "asr_capture_stream_create_failed",
                "asr_capture_app_loopback_unsupported",
                "asr_capture_start_timeout",
                "asr_capture_consumer_closed",
                "realtime_default_endpoint_missing",
                "realtime_default_endpoint_feedback",
            ]
        );
    }

    #[test]
    fn the_list_codes_the_core_answers_are_states_of_its_table() {
        // The core answers the realtime settings' endpoint list with one of these beside an empty
        // list (`getRealtimeASREndpoints`): a state, not a failure of the request.
        for code in [Code::RealtimePlatformUnsupported, Code::RealtimeGraphUnavailable] {
            let row = UiErrorCode::from_wire(code.as_str()).unwrap_or_else(|| panic!("{code} has no row in the core's table"));
            assert_eq!(row.metadata().family, Family::State, "{code}");
        }
    }
}
