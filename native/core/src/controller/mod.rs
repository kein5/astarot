//! The endpoints and the work between them ([`src-python/controller.py`]).
//!
//! [`Core`] holds what the endpoints share: the settings, the way to notify the UI, the log and
//! the services that reach outside the process. Each submodule adds the endpoints of one area;
//! [`routes()`] adds them in the order of Python's `mapping`.
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

mod downloads;
pub mod adapters;
pub mod audio_devices;
pub mod avatar;
pub mod clipboard;
pub(crate) mod credentials;
pub mod talk_ai;
mod files;
pub mod gpu_check;
mod gpu_memory;
pub mod ocr;
pub mod readiness;
pub mod resource_budget;
pub mod resource_forecast;
pub mod resource_usage;
mod overlay;
mod languages;
mod lifecycle;
pub mod live;
pub mod remote;
mod lock_order;
pub mod messages;
pub mod obs_text;
mod microphone;
mod routes;
mod saved_phrases;
mod services;
mod settings;
mod speakers;
pub mod speech;
mod subsystem;
pub mod steamvr;
mod telemetry;
mod terms;
#[cfg(test)]
pub(crate) mod test_support;
pub mod translation;
mod translation_catalog;
mod translation_cli;
mod translation_siwc;
mod transcription_catalog;
pub mod translation_llama;
pub mod translation_registry;
mod transcription;
mod realtime_asr;
#[cfg(feature = "onnx-translation")]
mod translation_onnx;
pub mod updates;
pub mod voice;

pub use adapters::Osc;
pub use overlay::VrPages;
pub use astarot_speech_server::server::PreviewMemoryRefusal;
pub use realtime_asr::{CaptionPermission, RealtimeLimits, VoiceEnrollment};
pub use routes::{command_hooks, routes};
pub use services::{
    AdapterPorts, MessagePorts, OcrPorts, OpsPorts, Services, TalkAiPorts, TranscriptionCapture, TranscriptionPorts, TranslationPorts,
    VrPorts,
};
pub use adapters::MicMuteHooks;

use crate::config::Config;
use crate::dispatch::Output;
use crate::errors::{ErrorReply, UiErrorCode};
use crate::log::Log;
use crate::protocol::Reply;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use lock_order::{Level, OrderedMutex};
use std::sync::{Arc, Mutex};

/// The notifications, by the names the backend uses (`run_mapping` in [`mainloop.py`]).
///
/// [`mainloop.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/mainloop.py
pub const RUN_MAPPING: &[(&str, &str)] = &[
    ("enable_translation", "/run/enable_translation"),
    ("enable_transcription_send", "/run/enable_transcription_send"),
    ("enable_transcription_receive", "/run/enable_transcription_receive"),
    ("disable_transcription_send", "/set/disable/transcription_send"),
    ("disable_transcription_receive", "/set/disable/transcription_receive"),
    ("disable_check_mic_threshold", "/set/disable/check_mic_threshold"),
    ("disable_check_speaker_threshold", "/set/disable/check_speaker_threshold"),
    ("connected_network", "/run/connected_network"),
    ("enable_ai_models", "/run/enable_ai_models"),
    ("update_software", "/run/update_software"),
    ("transcription_mic", "/run/transcription_send_mic_message"),
    ("transcription_speaker", "/run/transcription_receive_speaker_message"),
    ("transcription_ocr", "/run/transcription_ocr_message"),
    ("transcription_plugin", "/run/transcription_plugin_message"),
    ("plugin_notice", "/run/plugin_notice"),
    ("plugin_fault", "/run/plugin_fault"),
    ("enable_ocr_capture", "/run/enable_ocr_capture"),
    ("check_mic_volume", "/run/check_mic_volume"),
    ("check_speaker_volume", "/run/check_speaker_volume"),
    ("audio_device_switched", "/run/audio_device_switched"),
    ("error_device", "/run/error_device"),
    ("error_translation_engine", "/run/error_translation_engine"),
    ("message_output_error", "/run/message_output_error"),
    ("error_translation_enable_vram_overflow", "/run/error_translation_enable_vram_overflow"),
    ("error_translation_chat_vram_overflow", "/run/error_translation_chat_vram_overflow"),
    ("error_translation_mic_vram_overflow", "/run/error_translation_mic_vram_overflow"),
    ("error_translation_speaker_vram_overflow", "/run/error_translation_speaker_vram_overflow"),
    // The core's own: the chosen ONNX Runtime device could not start; the model runs on the CPU.
    ("translation_compute_device_fallback", "/run/translation_compute_device_fallback"),
    ("word_filter", "/run/word_filter"),
    ("transcription_recognition_error", "/run/transcription_recognition_error"),
    // The core's own (#278): the recorder's VAD could not use the speech.cpp server and cuts by
    // volume (`VAD_UNAVAILABLE`, with the reason).
    ("vad_unavailable", "/run/vad_unavailable"),
    ("downloaded_ctranslate2_weight", "/run/downloaded_ctranslate2_weight"),
    ("ctranslate2_license_notice", "/run/ctranslate2_license_notice"),
    // The core's own (#565): a saved choice of a weight the app no longer offers loaded as the default.
    ("translation_model_retired", "/run/translation_model_retired"),
    ("translation_language_unsupported", "/run/translation_language_unsupported"),
    ("selected_mic_host", "/run/selected_mic_host"),
    ("selected_mic_device_id", "/run/selected_mic_device_id"),
    ("selectable_mic_device_options", "/run/selectable_mic_device_options"),
    ("selected_mic_device", "/run/selected_mic_device"),
    ("selected_speaker_device_id", "/run/selected_speaker_device_id"),
    ("selectable_speaker_device_options", "/run/selectable_speaker_device_options"),
    ("selected_speaker_device", "/run/selected_speaker_device"),
    ("selected_translation_engines", "/run/selected_translation_engines"),
    ("translation_engines", "/run/translation_engines"),
    ("selected_your_languages", "/run/selected_your_languages"),
    ("selected_target_languages", "/run/selected_target_languages"),
    ("selectable_language_list", "/run/selectable_language_list"),
    ("selected_translation_compute_type", "/run/selected_translation_compute_type"),
    ("selectable_plamo_model_list", "/run/selectable_plamo_model_list"),
    ("selected_plamo_model", "/run/selected_plamo_model"),
    ("selectable_gemini_model_list", "/run/selectable_gemini_model_list"),
    ("selected_gemini_model", "/run/selected_gemini_model"),
    ("selectable_openai_model_list", "/run/selectable_openai_model_list"),
    ("selected_openai_model", "/run/selected_openai_model"),
    ("selectable_chatgpt_plan_model_list", "/run/selectable_chatgpt_plan_model_list"),
    ("selected_chatgpt_plan_model", "/run/selected_chatgpt_plan_model"),
    ("selectable_groq_model_list", "/run/selectable_groq_model_list"),
    ("selected_groq_model", "/run/selected_groq_model"),
    ("selectable_openrouter_model_list", "/run/selectable_openrouter_model_list"),
    ("selected_openrouter_model", "/run/selected_openrouter_model"),
    ("selectable_lmstudio_model_list", "/run/selectable_lmstudio_model_list"),
    ("selected_lmstudio_model", "/run/selected_lmstudio_model"),
    ("selectable_openai_compatible_model_list", "/run/selectable_openai_compatible_model_list"),
    ("selected_openai_compatible_model", "/run/selected_openai_compatible_model"),
    ("selectable_ollama_model_list", "/run/selectable_ollama_model_list"),
    ("selected_ollama_model", "/run/selected_ollama_model"),
    ("selectable_groq_whisper_model_list", "/run/selectable_groq_whisper_model_list"),
    ("selected_groq_whisper_model", "/run/selected_groq_whisper_model"),
    ("selectable_openai_whisper_model_list", "/run/selectable_openai_whisper_model_list"),
    ("selected_openai_whisper_model", "/run/selected_openai_whisper_model"),
    ("selectable_custom_whisper_model_list", "/run/selectable_custom_whisper_model_list"),
    ("selected_custom_whisper_model", "/run/selected_custom_whisper_model"),
    ("selectable_deepgram_model_list", "/run/selectable_deepgram_model_list"),
    ("selected_deepgram_model", "/run/selected_deepgram_model"),
    ("overlay_small_log_settings", "/run/overlay_small_log_settings"),
    ("overlay_large_log_settings", "/run/overlay_large_log_settings"),
    ("selectable_mic_host_list", "/run/selectable_mic_host_list"),
    ("selectable_mic_device_list", "/run/selectable_mic_device_list"),
    ("selectable_speaker_device_list", "/run/selectable_speaker_device_list"),
    ("software_update_info", "/run/software_update_info"),
    ("virtual_mic_level", "/run/virtual_mic_level"),
    ("initialization_progress", "/run/initialization_progress"),
    ("initialization_complete", "/run/initialization_complete"),
    ("config_file_unreadable", "/run/config_file_unreadable"),
    ("config_save_failed", "/run/config_save_failed"),
    ("config_save_recovered", "/run/config_save_recovered"),
    ("secret_store_failed", "/run/secret_store_failed"),
    ("talk_ai_status", "/run/talk_ai_status"),
    // Codex Talk AI asynchronous task status, pending approval, and user input. Never logged.
    ("talk_ai_codex_status", "/run/talk_ai_codex_status"),
    // What Talk AI answered in a conversation, for the log page. Never logged.
    ("talk_ai_answer", "/run/talk_ai_answer"),
    // The proxy session's transcript, to the settings windows only (#1563).
    ("talk_ai_proxy_transcript", "/run/talk_ai_proxy_transcript"),
    // What the AI's avatar on the screen shows, while it is on (#977).
    ("talk_ai_avatar", "/run/talk_ai_avatar"),
    ("enable_osc_query", "/run/enable_osc_query"),
    // The core's own (#1384): what SteamVR holds of starting ASTAROT with itself, when SteamVR
    // comes or goes.
    ("steamvr_auto_launch", "/run/steamvr_auto_launch"),
    // A toggle of the avatar asks the main window to set a switch or choose a language (#382).
    ("avatar_parameter_control", "/run/avatar_parameter_control"),
];

pub fn run_endpoint(name: &str) -> &'static str {
    RUN_MAPPING.iter().find(|(n, _)| *n == name).map(|(_, e)| *e).unwrap_or_else(|| panic!("{name} is not in run_mapping"))
}

/// What the endpoints share.
pub struct Core {
    obs_text: obs_text::Output,
    pub(crate) plugins: crate::plugin::Host,
    delivery: messages::plan::Delivery,
    config: Arc<Config>,
    log: Arc<Log>,
    output: Arc<dyn Output>,
    services: Services,
    shutdown_requested: AtomicBool,
    /// Recording a stop and opening the endpoints at the end of start-up take turns under it
    /// ([`Core::open_unless_stopping`]). Nothing else is taken while it is held.
    opening: Mutex<()>,
    /// Held while the parts stop; true once they have ([`Core::shutdown`]).
    shut_down: OrderedMutex<bool>,
    /// Serializes engine selection through route cleanup and language fallback.
    transcription_engine_lock: OrderedMutex<()>,
    /// The language and engine settings change together under this lock.
    pub(crate) language_lock: OrderedMutex<()>,
    /// A key, its URL and its models change together under this lock (`config.credential_lock`).
    /// A local server's model list is read under its lock key only, and start-up writes without
    /// it; `Level::Credentials` says which requests can run meanwhile.
    pub(crate) credential_lock: OrderedMutex<()>,
    /// The subtitle logs' saved settings change under this lock (`_VR_WINDOW_SETTINGS_LOCK`): the
    /// UI's requests and the controllers' grabs in VR both write them.
    pub(crate) vr_window_lock: OrderedMutex<()>,
    /// The usage events' setting and the notice's answer are written, and sending started or
    /// stopped as they then allow, under this lock ([`telemetry`]).
    pub(crate) telemetry_lock: OrderedMutex<()>,
    translation_available: Mutex<Option<bool>>,
    speech: speech::SpeechServers,
    /// The model downloads and the usage events, made on first use.
    ops: std::sync::OnceLock<downloads::Ops>,
    font_downloads: std::sync::OnceLock<Arc<astarot_ops::downloads::Downloads>>,
    adapters: std::sync::OnceLock<Arc<adapters::Adapters>>,
    translation: translation::Translators,
    messages: messages::Messages,
    /// The names the user gave the voices of the latest realtime sessions, for the WebSocket
    /// messages (#1035).
    speaker_names: speakers::SpeakerNames,
    audio: Arc<audio_devices::AudioDevices>,
    /// The VR overlays and the subtitles, made with the routes ([`overlay`]).
    pub(crate) vr: std::sync::OnceLock<overlay::VrOverlay>,
    /// SteamVR's auto-launch of ASTAROT: the watch and its lock ([`steamvr`]).
    steamvr: steamvr::SteamVr,
    /// Chat reading's pipeline and switch.
    ocr: Arc<ocr::Ocr>,
    /// Speech recognition: the recorders and realtime recognition ([`transcription`]).
    transcription: Arc<transcription::Transcription>,
    /// Speech, direct voice and the voice route, made with the routes ([`voice`]).
    pub(crate) voice: std::sync::OnceLock<Arc<voice::Voice>>,
    /// The GPU memory readings of the flow panel ([`gpu_memory`]).
    gpu_memory: gpu_memory::GpuMemory,
    /// The readings of what the app uses of the PC, for the resource readout ([`resource_usage`], #1924).
    resource_usage: resource_usage::ResourceUsage,
    /// The GPU check the user starts to report how speech.cpp runs here ([`gpu_check`], #288).
    gpu_check: gpu_check::GpuCheck,
    /// Which update channel's start-up check may still report ([`updates`], #1017).
    update_checks: Arc<updates::UpdateChecks>,
    talk_ai: OrderedMutex<talk_ai::Session>,
    /// The talk AI's proxy conversation, open or last ended ([`talk_ai`], #1563).
    talk_proxy: talk_ai::ProxySlot,
    /// Who has the microphone: the recognition or a Talk AI conversation ([`microphone`]).
    microphone: Arc<microphone::MicrophoneArbiter>,
    /// Sends what the switches need again when it changes ([`readiness`], #1333).
    readiness: Arc<readiness::Watch>,
    /// The sizes of the memories safe mode's line is drawn from ([`resource_budget`], #1971).
    capacity: Arc<resource_budget::Capacity>,
    /// The starts of the main switches under way, which safe mode counts as on ([`resource_budget`]).
    budget_starts: resource_budget::Starts,
    /// Recent safe-mode holds observed during this session, for the resources page.
    safe_mode_holds: resource_budget::SafeModeHoldLog,
    /// The term dictionaries, kept until the vocabulary changes ([`terms`], #2049).
    terms: terms::TermCache,
    /// Opt-in live CLI control state (ADR-029).
    live: live::LiveState,
}

impl Core {
    pub fn new(config: Arc<Config>, log: Arc<Log>, output: Arc<dyn Output>, services: Services) -> Arc<Self> {
        let transcription = transcription::Transcription::new(&config);
        let speech = speech::SpeechServers::new((services.speech_server_launch)(config.environment()));
        let translation = translation::Translators::new(&services.translation, config.environment());
        // The crates below the core write why a failure happened through the process-wide sink of
        // `astarot-error-codes`; it writes to this log (#1350, #1796). It is pointed here, where
        // the audio route's reporter was pointed before, after the host's own factories have run:
        // a start that stops in one of them leaves the sink where it was.
        astarot_error_codes::set_cause_sink(Arc::clone(&log) as Arc<dyn astarot_error_codes::CauseSink>);
        let audio = audio_devices::AudioDevices::new(Arc::clone(&config), Arc::clone(&output), Arc::clone(&log), Arc::clone(&services.audio));
        let core = Arc::new(Self {
            obs_text: Default::default(),
            plugins: Default::default(),
            delivery: Default::default(),
            config,
            log,
            output,
            services,
            shutdown_requested: AtomicBool::new(false),
            opening: Mutex::new(()),
            shut_down: OrderedMutex::at(Level::Shutdown),
            transcription_engine_lock: OrderedMutex::at(Level::TranscriptionEngine),
            language_lock: OrderedMutex::at(Level::Language),
            credential_lock: OrderedMutex::at(Level::Credentials),
            vr_window_lock: OrderedMutex::at(Level::VrWindows),
            telemetry_lock: OrderedMutex::at(Level::Telemetry),
            translation_available: Mutex::new(None),
            speech,
            ops: std::sync::OnceLock::new(),
            font_downloads: std::sync::OnceLock::new(),
            adapters: std::sync::OnceLock::new(),
            translation,
            messages: messages::Messages::default(),
            speaker_names: speakers::SpeakerNames::default(),
            audio,
            vr: std::sync::OnceLock::new(),
            steamvr: steamvr::SteamVr::default(),
            ocr: Arc::default(),
            transcription,
            voice: std::sync::OnceLock::new(),
            gpu_memory: gpu_memory::GpuMemory::default(),
            resource_usage: resource_usage::ResourceUsage::default(),
            gpu_check: gpu_check::GpuCheck::default(),
            update_checks: Arc::default(),
            talk_ai: OrderedMutex::at(Level::TalkSession),
            talk_proxy: talk_ai::ProxySlot::default(),
            microphone: Arc::default(),
            readiness: readiness::Watch::new(),
            capacity: Arc::default(),
            budget_starts: resource_budget::Starts::default(),
            safe_mode_holds: resource_budget::SafeModeHoldLog::default(),
            terms: terms::TermCache::default(),
            live: live::LiveState::new(),
        });
        core.install_resident_signal_router();
        core.install_messages_self_ref();
        core
    }

    pub fn live(&self) -> &live::LiveState {
        &self.live
    }

    pub fn config(&self) -> &Arc<Config> {
        &self.config
    }

    pub fn log(&self) -> &Arc<Log> {
        &self.log
    }

    pub fn services(&self) -> &Services {
        &self.services
    }

    /// The watch that sends `/get/data/feature_readiness` again when it changes; every line the
    /// host sends pokes it ([`readiness::Watch::poke`]).
    pub(crate) fn readiness_watch(&self) -> &Arc<readiness::Watch> {
        &self.readiness
    }

    /// A notification (`controller.run`).
    pub fn run(&self, status: u16, endpoint: &str, result: Value) {
        self.output.answer(status, Some(endpoint), &result);
    }

    /// A notification by its `run_mapping` name.
    pub fn notify(&self, name: &str, result: Value) {
        self.run(200, run_endpoint(name), result);
    }

    /// A notifier that outlives a borrow of the core (for callbacks of the settings).
    pub(crate) fn notifier(&self) -> impl Fn(&str, Value) + Send + Sync + 'static {
        let output = Arc::clone(&self.output);
        move |name, value| output.answer(200, Some(run_endpoint(name)), &value)
    }

    /// An error notification on an endpoint.
    pub fn notify_error(&self, endpoint: &str, error: ErrorReply) {
        self.run(400, endpoint, error.into_body());
    }

    pub fn step(&self, text: &str) {
        self.log.step(text, None);
    }

    /// [`Core::step`] with data on the line (masked as every logged value is). Never text or
    /// keys of the user.
    pub(crate) fn step_with(&self, text: &str, data: &Value) {
        self.log.step(text, Some(data));
    }

    /// Stamps a request before it waits in the queue (generations of the voice features).
    pub fn stamp(&self, endpoint: &str, data: &mut Value) {
        self.stamp_realtime(endpoint, data);
        self.stamp_mute_sync(endpoint, data);
        self.stamp_voice(endpoint, data);
    }

    pub fn shutdown_requested(&self) -> bool {
        self.shutdown_requested.load(Ordering::SeqCst)
    }

    /// Marks the run as stopping before [`Core::shutdown`] runs on another thread: what checks
    /// [`Core::shutdown_requested`], the start-up between its steps among others, stops from now.
    pub(crate) fn request_shutdown(&self) {
        let _opening = self.opening.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.shutdown_requested.store(true, Ordering::SeqCst);
        self.stop_files();
        // Close Chatbox now. Only previously queued recordings can still run.
        self.plugins.begin_shutdown();
    }

    /// Runs `open`, which opens the endpoints at the end of start-up, unless the run is stopping.
    /// A stop recorded meanwhile ([`Core::request_shutdown`], from `/run/shutdown` among others)
    /// is seen here, or waits until `open` has run and is then a stop after start-up like any
    /// other: the requests held for the start-up never run on a core stopped before they could.
    /// Whether it opened.
    pub fn open_unless_stopping(&self, open: impl FnOnce()) -> bool {
        let _opening = self.opening.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.shutdown_requested() {
            return false;
        }
        open();
        true
    }

    /// Stops what runs and saves the settings (`Controller.shutdown`). Runs once; a second call
    /// returns once the first has finished.
    ///
    /// The parts stop phase by phase ([`subsystem::ShutdownPhase`]): what uses the microphone,
    /// the speakers and the servers first, then the servers and the devices, then the outputs,
    /// then the settings are saved, and the usage events last. [`Core::subsystems`] lists them.
    pub fn shutdown(&self) {
        self.request_shutdown();
        let mut done = self.shut_down.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *done {
            return;
        }
        *done = true;
        self.close_obs_text();
        self.step("Shutdown");
        let parts = self.subsystems();
        for phase in subsystem::ShutdownPhase::ALL {
            for part in parts.iter().filter(|part| part.shutdown_phases().contains(&phase)) {
                part.shutdown(self, phase);
            }
        }
        self.finish_files();
        self.stop_plugins();
        self.stop_utilities();
    }

    /// The end of the run: the settings saver stops.
    pub fn close(&self) {
        self.config.close();
    }

    pub(crate) fn set_translation_available(&self, available: bool) {
        *self.translation_available.lock().unwrap() = Some(available);
    }

    /// Whether the selected local translation model was present at start-up.
    pub fn translation_available(&self) -> Option<bool> {
        *self.translation_available.lock().unwrap()
    }
}

/// `{"status": 200, "result": value}`.
pub fn ok(value: impl Into<Value>) -> Reply {
    Reply::ok(value)
}

/// A 400 answer with a code and the value to roll back to.
pub fn error(code: UiErrorCode, data: Value) -> Reply {
    Reply::error(ErrorReply::new(code, data))
}

pub fn ok_true() -> Reply {
    ok(json!(true))
}
