//! The codes of the voice changer's own failures, in one table (#1350).
//!
//! A row gives the wire string a code goes by in the UI and the logs, and its [`Stage`]. The macro
//! builds [`Code`], its stage and the lookup by wire string from the same rows, so a code cannot
//! be raised without a row, and two codes cannot share a wire string (the lookup's `match` would
//! get an unreachable arm, which the crate denies). The stages replace the lists of what a worker
//! may say (`WORKER_FAILURES` and `RUN_FAILURES` of the pipe's contract).
//!
//! The failures of the audio route the voice changer captures and plays on (a device, the managed
//! route, the source bridge, a capture) are `astarot-audio-routing`'s codes, carried as they are
//! ([`crate::Error`]). `vc_block_expired` is in both tables: this crate raises it (a block too old
//! to play), and the audio route's table knows it as the code the voice changer's playback token
//! reports.

/// Where a code is raised. A worker's `failed` packet is read back against it: a worker may say
/// only the codes of [`Stage::WorkerReady`] in place of `ready`, and only those of
/// [`Stage::WorkerRun`] in place of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// A start that is refused or cannot begin: the options, the files, the state of the voice.
    Start,
    /// What a worker says in place of `ready`: it cannot convert on this PC, with this model.
    WorkerReady,
    /// What a running worker stops with in place of an answer; the owner stops with it too.
    WorkerRun,
    /// The pipe to the worker: a packet that breaks its contract, or a pipe that closed or stalled.
    Pipe,
    /// A running conversion ended.
    Session,
    /// A setup of a runtime: a refused request, a failed setup, or a warning of a finished one.
    Setup,
    /// The voice audition's sample (#415).
    Audition,
}

macro_rules! codes {
    ($($variant:ident = $wire:literal => $stage:ident;)*) => {
        /// One of the voice changer's failure codes. Codes never carry paths, device names, a
        /// worker's output, text or audio.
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

            pub const fn stage(self) -> Stage {
                match self {
                    $(Code::$variant => Stage::$stage,)*
                }
            }

            /// The code with this wire string: what a worker said, read back against the table.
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
    // A conversion's start (`process::prepare_rvc`, `VcProcess::start`) and direct voice's
    // (`DirectVoice::start`, and the core's checks of the settings and the route before it).
    VcOptionsInvalid = "vc_options_invalid" => Start;
    VcEngineUnavailable = "vc_engine_unavailable" => Start;
    VcRuntimeMissing = "vc_runtime_missing" => Start;
    VcDirectmlMissing = "vc_directml_missing" => Start;
    VcSingleUse = "vc_single_use" => Start;
    VcStartFailed = "vc_start_failed" => Start;
    VcStopRequired = "vc_stop_required" => Start;
    VcSettingsInvalid = "vc_settings_invalid" => Start;
    SourceBridgeClosed = "source_bridge_closed" => Start;
    SourceBridgeManagedRequired = "source_bridge_managed_required" => Start;
    SourceBridgeOutputRequired = "source_bridge_output_required" => Start;

    // What a worker says in place of `ready`.
    VcGpuUnavailable = "vc_gpu_unavailable" => WorkerReady;
    VcDirectmlUnavailable = "vc_directml_unavailable" => WorkerReady;
    VcCpuTooSlow = "vc_cpu_too_slow" => WorkerReady;
    VcModelMissing = "vc_model_missing" => WorkerReady;
    VcRuntimeVersionUnsupported = "vc_runtime_version_unsupported" => WorkerReady;
    VcCheckpointIncomplete = "vc_checkpoint_incomplete" => WorkerReady;
    VcIndexFailed = "vc_index_failed" => WorkerReady;
    VcEngineFormatInvalid = "vc_engine_format_invalid" => WorkerReady;
    VcRuntimeIncomplete = "vc_runtime_incomplete" => WorkerReady;

    // What a running worker stops with: the microphone came faster than it converts.
    VcCaptureOverrun = "vc_capture_overrun" => WorkerRun;

    // The pipe's contract ("VVC1", `protocol`) and the worker's end of it.
    VcSessionInvalid = "vc_session_invalid" => Pipe;
    VcEngineInvalid = "vc_engine_invalid" => Pipe;
    VcReadyInvalid = "vc_ready_invalid" => Pipe;
    VcInputInvalid = "vc_input_invalid" => Pipe;
    VcOutputInvalid = "vc_output_invalid" => Pipe;
    VcSilenceInvalid = "vc_silence_invalid" => Pipe;
    VcPassthroughForbidden = "vc_passthrough_forbidden" => Pipe;
    VcPacketInvalid = "vc_packet_invalid" => Pipe;
    VcBlockExpired = "vc_block_expired" => Pipe;
    VcWorkerEof = "vc_worker_eof" => Pipe;
    VcWorkerStalled = "vc_worker_stalled" => Pipe;

    // A running conversion's end.
    VcSinkChanged = "vc_sink_changed" => Session;
    VcCaptureFailed = "vc_capture_failed" => Session;
    VcWorkerFailed = "vc_worker_failed" => Session;
    VcCleanupFailed = "vc_cleanup_failed" => Session;

    // The setup of a runtime (`runtime::RuntimeSetup`): the refused requests, then the failed
    // setups (a job's `error_code`), then the warnings of a finished one (its `warning_code`).
    VcRuntimeRequestInvalid = "vc_runtime_request_invalid" => Setup;
    ConsentRequired = "consent_required" => Setup;
    VcRuntimeChanged = "vc_runtime_changed" => Setup;
    VcRuntimeClosed = "vc_runtime_closed" => Setup;
    VcRuntimeBusy = "vc_runtime_busy" => Setup;
    VcRuntimeFailed = "vc_runtime_failed" => Setup;
    StaleJob = "stale_job" => Setup;
    VcRuntimeSpace = "vc_runtime_space" => Setup;
    VcRuntimeInUse = "vc_runtime_in_use" => Setup;
    VcRuntimeLibrariesFailed = "vc_runtime_libraries_failed" => Setup;
    VcRuntimeAssetsFailed = "vc_runtime_assets_failed" => Setup;
    VcRuntimeCheckFailed = "vc_runtime_check_failed" => Setup;
    VcRuntimeGpuUnusableCpu = "vc_runtime_gpu_unusable_cpu" => Setup;
    OnnxRuntimeGpuUnusable = "onnx_runtime_gpu_unusable" => Setup;
    OnnxRuntimeDirectmlUnusable = "onnx_runtime_directml_unusable" => Setup;
    LlamacppNoGpu = "llamacpp_no_gpu" => Setup;

    // The voice audition's sample (`audition`).
    VoiceAuditionSampleInvalid = "voice_audition_sample_invalid" => Audition;
}

#[cfg(test)]
mod tests {
    use super::{Code, Stage};

    #[test]
    fn every_code_is_found_by_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(Code::from_wire(code.as_str()), Some(code));
            assert_eq!(code.to_string(), code.as_str());
        }
        assert_eq!(Code::from_wire("anything"), None);
    }

    #[test]
    fn a_worker_may_say_what_the_pipe_listed() {
        // `protocol::WORKER_FAILURES` and `RUN_FAILURES`, held until #1350.
        let ready: Vec<&str> = Code::ALL.iter().filter(|code| code.stage() == Stage::WorkerReady).map(|code| code.as_str()).collect();
        assert_eq!(
            ready,
            [
                "vc_gpu_unavailable",
                "vc_directml_unavailable",
                "vc_cpu_too_slow",
                "vc_model_missing",
                "vc_runtime_version_unsupported",
                "vc_checkpoint_incomplete",
                "vc_index_failed",
                "vc_engine_format_invalid",
                "vc_runtime_incomplete",
            ]
        );
        let run: Vec<&str> = Code::ALL.iter().filter(|code| code.stage() == Stage::WorkerRun).map(|code| code.as_str()).collect();
        assert_eq!(run, ["vc_capture_overrun"]);
    }
}
