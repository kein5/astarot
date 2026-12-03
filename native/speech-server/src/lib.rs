//! Owns the bundled speech.cpp server processes: start, stop, restart and liveness. llama.cpp's
//! server for a translation LLM is hosted apart, by `astarot-llama-server` (#1349). The loopback
//! client, the start environment, the server states and the device rules both use are in
//! `astarot-server-runner` (#1478). Its own API and the core name some of them, so this crate
//! re-exports those at their old paths: [`State`], [`devices::Environment`], the device rules in
//! [`devices`] and [`settings::is_named_gpu`]. It uses the client and `command` without
//! re-exporting them.
//!
//! Codename: Sargatanas (#689; the table is in `docs/internals/project-rename.md`).
//!
//! The behaviour follows `src-python/models/speech_server/`, which this crate is to
//! replace (issue #276): the same settings file, the same states and the same fixed
//! error codes. The speech.cpp executable stays a separate process; only the layer
//! that owns it lives here.
//!
//! Nothing in this crate logs or returns what the server prints, a model path, text
//! or audio. A failure is one of the fixed codes in [`codes`]. The one exception is
//! [`check`]: a run of the command line hands its stdout (the recognized text) to the caller,
//! which compares it and drops it. [`SpeechServers::unreadable_file`] hands its owner back a
//! path of the owner's own start options (the file a failed run could not read, #517), never
//! anything the server printed.

pub mod builds;
pub mod bundle;
pub mod check;
pub mod devices;
pub mod profiles;
pub mod server;
pub mod servers;
pub mod settings;
pub mod standby;
pub mod warmup;

pub use server::{Health, Hooks, SpeechServer, Stage, State};
pub use servers::SpeechServers;
pub use profiles::{Capability, SpeechProfileSpec, WarmUp, PROFILES};
pub use settings::{Profile, StartOptions};

/// A fixed error code. The app maps it to a message; it never carries detail.
pub type Code = &'static str;

/// The codes this crate reports, the same strings the Python layer used.
pub mod codes {
    pub const BUNDLE: &str = "speech_bundle_missing_or_invalid";
    pub const SETTINGS_INVALID: &str = "speech_server_settings_invalid";
    pub const MODEL_INVALID: &str = "speech_server_model_invalid";
    pub const PROFILE_INVALID: &str = "speech_server_profile_invalid";
    pub const SINGLE_USE: &str = "speech_server_single_use";
    pub const START_TIMEOUT: &str = "speech_server_start_timeout";
    pub const READINESS: &str = "speech_server_readiness";
    pub const MODEL_TASKS: &str = "speech_server_model_tasks";
    /// speech.cpp could not read one of the model files it was given (its `model_file` failure):
    /// the file is not GGUF, or is shorter than its header says (#517). Which file it was is
    /// [`crate::Health::unreadable`]; a download of the file again is the fix when it came from
    /// the catalog.
    pub const MODEL_UNREADABLE: &str = "speech_server_model_unreadable";
    pub const PROTOCOL: &str = "speech_server_protocol";
    pub const EXITED: &str = "speech_server_exited";
    pub const OUT_OF_MEMORY: &str = "speech_server_out_of_memory";
    pub const DEVICE_FAILED: &str = "speech_server_device_failed";
    pub const VULKAN_MISSING: &str = "speech_server_vulkan_missing";
    pub const LAUNCH_FAILED: &str = "speech_server_launch_failed";
    pub const CLEANUP_UNCONFIRMED: &str = "speech_server_cleanup_unconfirmed";
    pub const NOTIFICATION_FAILED: &str = "speech_server_notification_failed";
    pub const LOW_LATENCY_REQUIRES_GPU_IRODORI: &str = "speech_server_low_latency_requires_gpu_irodori";
    pub const LOW_LATENCY_FAILED: &str = "speech_server_low_latency_failed";
    pub const NOT_READY: &str = "speech_server_not_ready";
    pub const CLOSED: &str = "speech_server_closed";
    pub const STALE_START: &str = "speech_server_stale_start";
    pub const BUSY: &str = "speech_server_busy";
    /// A notice, not a failure: "auto" runs on the CPU build because the Vulkan build did not
    /// start on this PC (Linux, both builds bundled).
    pub const CPU_FALLBACK: &str = "speech_server_cpu_fallback";
}
