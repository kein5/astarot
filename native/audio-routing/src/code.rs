//! The codes of this crate's failures, in one table (#1350).
//!
//! A row gives the wire string a code goes by in the UI and the logs, its [`Kind`] and its
//! [`Group`]. The macro builds [`Code`], its metadata and the lookup by wire string from the same
//! rows, so a code cannot be raised without saying what kind of failure it is and which group it
//! belongs to; two codes cannot share a wire string (the lookup's `match` would get an
//! unreachable arm, which the crate denies). The groups replace the prefixes (`vc_`,
//! `source_bridge_`, `output_`) and the list of capture codes the callers matched before.

use crate::error::Kind;

/// Which part of the audio a code is about, for the callers that keep a failure's own code only
/// when it is of their part, and show their own code otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// The voice changer's own failures (`vc_*`).
    Conversion,
    /// The source bridge the voice changer plays through (`source_bridge_*`).
    SourceBridge,
    /// The speech output devices (`output_*`).
    Output,
    /// What a capture for speech recognition may say ([`crate::windows_route::capture_code`]).
    Capture,
    /// The rest.
    Other,
}

macro_rules! codes {
    ($($variant:ident = $wire:literal => $kind:ident, $group:ident;)*) => {
        /// One of this crate's failure codes. Codes never carry device names, driver messages,
        /// text or audio.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Code {
            $($variant,)*
        }

        impl Code {
            /// Every code, in the order of the table.
            pub const ALL: &'static [Code] = &[$(Code::$variant,)*];

            /// The string the UI and the logs know the code by.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Code::$variant => $wire,)*
                }
            }

            pub const fn kind(self) -> Kind {
                match self {
                    $(Code::$variant => Kind::$kind,)*
                }
            }

            pub const fn group(self) -> Group {
                match self {
                    $(Code::$variant => Group::$group,)*
                }
            }

            /// The code with this wire string: what a helper program or another crate said, read
            /// back against the table.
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
    // The voice changer's own failures (`vc_*`): a conversion shows them as they are.
    // A block of the conversion that came too late to play: the voice changer's playback
    // token reports it (`require_fresh`).
    VcBlockExpired = "vc_block_expired" => Speech, Conversion;
    VcFeedbackBlocked = "vc_feedback_blocked" => Control, Conversion;
    VcMonitorInvalid = "vc_monitor_invalid" => Request, Conversion;
    VcOutputFailed = "vc_output_failed" => Speech, Conversion;
    VcOutputMissing = "vc_output_missing" => Control, Conversion;
    VcSourceChanged = "vc_source_changed" => Control, Conversion;

    // The source bridge the voice changer plays through (`source_bridge_*`).
    SourceBridgeAlreadyRunning = "source_bridge_already_running" => Control, SourceBridge;
    SourceBridgeCaptureFailed = "source_bridge_capture_failed" => Control, SourceBridge;
    SourceBridgeControlFailed = "source_bridge_control_failed" => Control, SourceBridge;
    SourceBridgeEndpointChanged = "source_bridge_endpoint_changed" => Control, SourceBridge;
    SourceBridgeEndpointInvalid = "source_bridge_endpoint_invalid" => Control, SourceBridge;
    SourceBridgeEndpointMissingOrAmbiguous = "source_bridge_endpoint_missing_or_ambiguous" => Control, SourceBridge;
    SourceBridgeFeedbackSource = "source_bridge_feedback_source" => Control, SourceBridge;
    SourceBridgeGateFailed = "source_bridge_gate_failed" => Control, SourceBridge;
    SourceBridgeGraphUnavailable = "source_bridge_graph_unavailable" => Control, SourceBridge;
    SourceBridgeLaunchFailed = "source_bridge_launch_failed" => Control, SourceBridge;
    SourceBridgeLaunchTimeout = "source_bridge_launch_timeout" => Control, SourceBridge;
    SourceBridgeLinksInvalid = "source_bridge_links_invalid" => Control, SourceBridge;
    SourceBridgeLinksMissing = "source_bridge_links_missing" => Control, SourceBridge;
    SourceBridgeLinuxOnly = "source_bridge_linux_only" => Control, SourceBridge;
    SourceBridgeMuteUnconfirmed = "source_bridge_mute_unconfirmed" => Control, SourceBridge;
    SourceBridgeOutputFailed = "source_bridge_output_failed" => Control, SourceBridge;
    SourceBridgeProcessExited = "source_bridge_process_exited" => Control, SourceBridge;
    SourceBridgeSinkInvalid = "source_bridge_sink_invalid" => Control, SourceBridge;
    SourceBridgeSourceChanged = "source_bridge_source_changed" => Control, SourceBridge;
    SourceBridgeSourceInvalid = "source_bridge_source_invalid" => Request, SourceBridge;
    SourceBridgeSourceRequired = "source_bridge_source_required" => Control, SourceBridge;
    SourceBridgeStaleStart = "source_bridge_stale_start" => Control, SourceBridge;
    SourceBridgeStopping = "source_bridge_stopping" => Control, SourceBridge;
    SourceBridgeStreamOwnerInvalid = "source_bridge_stream_owner_invalid" => Control, SourceBridge;
    SourceBridgeThreadWatchUnavailable = "source_bridge_thread_watch_unavailable" => Control, SourceBridge;

    // The speech output devices (`output_*`).
    OutputDisconnected = "output_disconnected" => Speech, Output;
    OutputDrainTimeout = "output_drain_timeout" => Speech, Output;
    OutputFailed = "output_failed" => Speech, Output;
    OutputFormatInvalid = "output_format_invalid" => Speech, Output;
    OutputFormatUnsupported = "output_format_unsupported" => Speech, Output;
    OutputIdentityChanged = "output_identity_changed" => Speech, Output;
    OutputMissing = "output_missing" => Speech, Output;
    OutputMissingOrAmbiguous = "output_missing_or_ambiguous" => Speech, Output;
    OutputNotSelected = "output_not_selected" => Speech, Output;
    OutputStalled = "output_stalled" => Speech, Output;
    OutputUnavailable = "output_unavailable" => Speech, Output;
    OutputUnderflow = "output_underflow" => Speech, Output;
    OutputWriteInvalid = "output_write_invalid" => Speech, Output;

    // What a capture for speech recognition may say (`capture_error_code`); anything else it says is `asr_capture_failed`.
    AsrCaptureAppLoopbackUnsupported = "asr_capture_app_loopback_unsupported" => Control, Capture;
    AsrCaptureBufferCorrupted = "asr_capture_buffer_corrupted" => Control, Capture;
    AsrCaptureBufferInvalid = "asr_capture_buffer_invalid" => Control, Capture;
    AsrCaptureClockChanged = "asr_capture_clock_changed" => Control, Capture;
    AsrCaptureClockInvalid = "asr_capture_clock_invalid" => Control, Capture;
    AsrCaptureClockPositionMissing = "asr_capture_clock_position_missing" => Control, Capture;
    AsrCaptureClockSnapshotInconsistent = "asr_capture_clock_snapshot_inconsistent" => Control, Capture;
    AsrCaptureConsumerBusy = "asr_capture_consumer_busy" => Control, Capture;
    AsrCaptureConsumerClosed = "asr_capture_consumer_closed" => Control, Capture;
    AsrCaptureCoreChanged = "asr_capture_core_changed" => Control, Capture;
    AsrCaptureCoreError = "asr_capture_core_error" => Control, Capture;
    AsrCaptureDiscontinuity = "asr_capture_discontinuity" => Control, Capture;
    AsrCaptureEndpointChanged = "asr_capture_endpoint_changed" => Control, Capture;
    AsrCaptureEndpointMissing = "asr_capture_endpoint_missing" => Control, Capture;
    AsrCaptureEndpointRemoved = "asr_capture_endpoint_removed" => Control, Capture;
    AsrCaptureFailed = "asr_capture_failed" => Control, Capture;
    AsrCaptureFormatInvalid = "asr_capture_format_invalid" => Control, Capture;
    AsrCaptureFormatRemoved = "asr_capture_format_removed" => Control, Capture;
    AsrCaptureHelperClosed = "asr_capture_helper_closed" => Control, Capture;
    AsrCaptureLatencyChanged = "asr_capture_latency_changed" => Control, Capture;
    AsrCaptureLatencyInvalid = "asr_capture_latency_invalid" => Control, Capture;
    AsrCaptureLatencyRemoved = "asr_capture_latency_removed" => Control, Capture;
    AsrCaptureLinkRemoved = "asr_capture_link_removed" => Control, Capture;
    AsrCaptureOwnerGone = "asr_capture_owner_gone" => Control, Capture;
    AsrCapturePipeBlocked = "asr_capture_pipe_blocked" => Control, Capture;
    AsrCapturePipewireVersionUnsupported = "asr_capture_pipewire_version_unsupported" => Control, Capture;
    AsrCaptureSingleUse = "asr_capture_single_use" => Control, Capture;
    AsrCaptureStaleBuffer = "asr_capture_stale_buffer" => Control, Capture;
    AsrCaptureStalled = "asr_capture_stalled" => Control, Capture;
    AsrCaptureStartTimeout = "asr_capture_start_timeout" => Control, Capture;
    AsrCaptureStopped = "asr_capture_stopped" => Control, Capture;
    AsrCaptureStreamConnectFailed = "asr_capture_stream_connect_failed" => Control, Capture;
    AsrCaptureStreamCreateFailed = "asr_capture_stream_create_failed" => Control, Capture;
    AsrCaptureStreamDisconnected = "asr_capture_stream_disconnected" => Control, Capture;
    AsrCaptureStreamIdentityInvalid = "asr_capture_stream_identity_invalid" => Control, Capture;
    AsrCaptureTimestampInvalid = "asr_capture_timestamp_invalid" => Control, Capture;
    AsrCaptureUnexpectedLink = "asr_capture_unexpected_link" => Control, Capture;

    // The rest: the managed route, the gates, the virtual microphone, the devices and the speech outputs' other states.
    Cancelled = "cancelled" => Speech, Other;
    ComUnavailable = "com_unavailable" => Control, Other;
    ConfirmationLostAfterUnmute = "confirmation_lost_after_unmute" => Control, Other;
    DirectEndpointChanged = "direct_endpoint_changed" => Control, Other;
    DirectEndpointMissing = "direct_endpoint_missing" => Control, Other;
    DirectGateChangeUnconfirmed = "direct_gate_change_unconfirmed" => Control, Other;
    DirectGateControlFailed = "direct_gate_control_failed" => Control, Other;
    DirectGateIdentityChanged = "direct_gate_identity_changed" => Control, Other;
    EndpointMissing = "endpoint_missing" => Control, Other;
    FeedbackBlocked = "feedback_blocked" => Speech, Other;
    FormatChanged = "format_changed" => Speech, Other;
    GateChangeUnconfirmed = "gate_change_unconfirmed" => Control, Other;
    GateControlFailed = "gate_control_failed" => Control, Other;
    GateIdentityOrControlFailed = "gate_identity_or_control_failed" => Control, Other;
    InvalidMuteState = "invalid_mute_state" => Request, Other;
    ManagedEndpointChanged = "managed_endpoint_changed" => Control, Other;
    ManagedEndpointMissing = "managed_endpoint_missing" => Control, Other;
    ManagedEndpointMissingOrInvalid = "managed_endpoint_missing_or_invalid" => Control, Other;
    ManagedGraphUnavailable = "managed_graph_unavailable" => Control, Other;
    ManagedMuteUnconfirmed = "managed_mute_unconfirmed" => Control, Other;
    ManagedSetupBusy = "managed_setup_busy" => Control, Other;
    ManagedSetupConflict = "managed_setup_conflict" => Control, Other;
    ManagedSetupCustomRemote = "managed_setup_custom_remote" => Control, Other;
    ManagedSetupFilesUnavailable = "managed_setup_files_unavailable" => Control, Other;
    ManagedSetupManualConfigLegacy = "managed_setup_manual_config_legacy" => Control, Other;
    ManagedSetupManualConfigPending = "managed_setup_manual_config_pending" => Control, Other;
    ManagedSetupServiceFailed = "managed_setup_service_failed" => Control, Other;
    ManagedSetupSessionUnavailable = "managed_setup_session_unavailable" => Control, Other;
    ManagedSetupTimeout = "managed_setup_timeout" => Control, Other;
    ManagedSetupToolsMissing = "managed_setup_tools_missing" => Control, Other;
    MuteStateUnavailable = "mute_state_unavailable" => Request, Other;
    PipewireUnavailable = "pipewire_unavailable" => Speech, Other;
    RealtimeDefaultEndpointFeedback = "realtime_default_endpoint_feedback" => Request, Other;
    RealtimeDefaultEndpointMissing = "realtime_default_endpoint_missing" => Request, Other;
    SpeechExpired = "speech_expired" => Speech, Other;
    UnsupportedPlatform = "unsupported_platform" => Speech, Other;
    VirtualMicCheckBusy = "virtual_mic_check_busy" => Control, Other;
    VirtualMicPlaybackUnavailable = "virtual_mic_playback_unavailable" => Control, Other;
    VirtualMicRecordingUnavailable = "virtual_mic_recording_unavailable" => Control, Other;
    VoiceGateHelperMissing = "voice_gate_helper_missing" => Control, Other;
    VoiceRouteClosed = "voice_route_closed" => Control, Other;
    VoiceRouteNotReady = "voice_route_not_ready" => Control, Other;
    VoiceRouteUnavailable = "voice_route_unavailable" => Control, Other;
    WasapiUnavailable = "wasapi_unavailable" => Control, Other;
}
