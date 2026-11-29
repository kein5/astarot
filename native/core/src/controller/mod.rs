//! The endpoints and the work between them ([`src-python/controller.py`]).
//!
//! [`Core`] holds what the endpoints share: the settings, the way to notify the UI, the log and
//! the services that reach outside the process. Each submodule adds the endpoints of one area;
//! [`routes`] adds them in the order of Python's `mapping`.
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

mod downloads;
pub mod adapters;
pub mod audio_devices;
pub mod clipboard;
mod credentials;
pub mod talk_ai;
mod files;
pub mod gpu_check;
mod gpu_memory;
pub mod ocr;
mod overlay;
mod languages;
pub mod legacy_weights;
mod lifecycle;
pub mod messages;
mod routes;
mod settings;
mod speakers;
pub mod speech;
pub mod steamvr;
mod telemetry;
mod terms;
pub mod translation;
mod translation_catalog;
mod transcription_catalog;
pub mod translation_llama;
mod transcription;
mod realtime_asr;
#[cfg(feature = "onnx-translation")]
mod translation_onnx;
pub mod updates;
pub mod voice;

pub use adapters::Osc;
pub use realtime_asr::RealtimeLimits;
pub use routes::routes;

/// Launches the bundled speech.cpp servers from `folder` (a development checkout's bundle).
pub fn speech_launch_from(folder: std::path::PathBuf) -> astarot_speech_server::server::Launch {
    astarot_speech_server::server::Launch::bundled(folder)
}

use crate::config::Config;
use crate::dispatch::Output;
use crate::errors::{ErrorReply, UiErrorCode};
use crate::log::Log;
use crate::protocol::Reply;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    ("update_cuda_software", "/run/update_cuda_software"),
    ("transcription_mic", "/run/transcription_send_mic_message"),
    ("transcription_speaker", "/run/transcription_receive_speaker_message"),
    ("transcription_ocr", "/run/transcription_ocr_message"),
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
    ("vr_panel_pointer", "/run/vr_panel_pointer"),
    ("vr_panel_log_out_of_view", "/run/vr_panel_log_out_of_view"),
    ("overlay_vr_launcher_hand", "/run/overlay_vr_launcher_hand"),
    ("vr_panel_launcher_intro", "/run/vr_panel_launcher_intro"),
    ("overlay_vr_panel_anchor", "/run/overlay_vr_panel_anchor"),
    ("vr_panel_layout", "/run/vr_panel_layout"),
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
    ("enable_osc_query", "/run/enable_osc_query"),
    // The core's own (#1384): what SteamVR holds of starting ASTAROT with itself, when SteamVR
    // comes or goes.
    ("steamvr_auto_launch", "/run/steamvr_auto_launch"),
];

pub fn run_endpoint(name: &str) -> &'static str {
    RUN_MAPPING.iter().find(|(n, _)| *n == name).map(|(_, e)| *e).unwrap_or_else(|| panic!("{name} is not in run_mapping"))
}

/// What reaches outside the process, replaceable in tests.
#[derive(Clone)]
pub struct Services {
    /// Whether the local translation model of a weight is present and complete.
    pub translation_weight_available: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// How the speech.cpp servers are launched: the app's checked bundle, or a stand-in in tests.
    pub speech_server_launch: Arc<dyn Fn(&crate::config::Environment) -> astarot_speech_server::server::Launch + Send + Sync>,
    /// The model download manager of a root: the reviewed catalog over the public transport.
    /// Tests give a catalog and a transport of their own.
    pub model_downloads: downloads::DownloadsSource,
    /// Where the checked speech.cpp of the bundle is (`bundled_binary()`), for the hardware
    /// probe of the downloads and for the hardware in the usage events.
    pub speech_binary: downloads::SpeechBinary,
    /// Whether nothing runs on a download's target ("japanese", "multilingual", "asr": the
    /// speech server profile is stopped or failed; "rvc": the voice conversion is not
    /// requested, pending or stopping). An apply is refused with `model_target_busy` otherwise.
    /// The default says idle; the core also asks its own speech servers and voice area.
    pub model_target_idle: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// The usage-event sender, to ASTAROT's own receiver by default.
    pub telemetry: Arc<dyn Fn() -> astarot_ops::telemetry::Telemetry + Send + Sync>,
    /// `ASTAROT_TELEMETRY=off` or `VRCT_TELEMETRY=off` by default.
    pub telemetry_forced_off: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Opens the OSC link to VRChat for an address and a port ([`adapters::open_osc`]).
    pub osc: adapters::OpenOsc,
    /// Hears whether VRChat's mute holds the microphone back (mic mute sync). The microphone's
    /// recognition follows it once it runs in the core. Called under the mic lock: it must not
    /// block or call back into the core.
    pub vrc_mic_mute: Arc<dyn Fn(bool) + Send + Sync>,
    /// Turns the microphone's recognition off when mute sync is lost (`setDisableTranscriptionSend`).
    pub stop_mic_transcription: Arc<dyn Fn() + Send + Sync>,
    /// Remove the Python backend's CTranslate2 weights after start-up ([`legacy_weights`]).
    /// Only the host running the core as the default backend sets it: while the Python sidecar
    /// is the default, its local translation keeps its weights.
    pub retire_legacy_translation_weights: bool,
    /// How the translation providers reach the network, and speech.cpp's server on this PC is
    /// asked for its models: through the proxy of the environment or Windows' Internet Settings,
    /// as the recognition engines (#924, item 18). This PC and the LAN go straight.
    pub translation_transport: astarot_translation::http::Transport,
    /// How the cloud recognition engines reach the network: through the proxy of the
    /// environment or Windows' Internet Settings ([`astarot_translation::http::system_proxy`],
    /// decision 15 (4)). Tests keep it on this PC.
    pub transcription_transport: astarot_translation::http::Transport,
    /// Where the providers with a fixed address are.
    pub translation_endpoints: astarot_translation::providers::Endpoints,
    /// The local translation model ([`translation::default_local_translation`]).
    pub local_translation: translation::LocalTranslationSource,
    /// The morphological analyzer of the readings for the settings' environment, made on the
    /// first message: Sudachi with the dictionary shipped beside the app
    /// ([`messages::shipped_readings`]). Tests give fixed morphemes.
    pub transliteration: messages::ReadingsSource,
    /// Copies a recognised message and pastes it into the game SteamVR runs when it can
    /// ([`clipboard::steamvr_clipboard`] over [`Services::vr`]). Tests give a recorder, or that
    /// clipboard over a fake desktop.
    pub clipboard: clipboard::ClipboardFn,
    /// The PC's audio devices (`native/audio-routing`): the lists the device manager watches,
    /// the speech outputs and the virtual microphone check. Tests give fakes.
    pub audio: Arc<dyn astarot_audio_routing::platform::AudioPlatform>,
    /// SteamVR for the VR overlays and the clipboard: OpenVR, loaded when SteamVR runs
    /// ([`overlay`]). One connection serves both ([`astarot_vr_overlay::shared::SharedVr`]).
    pub vr: Arc<dyn astarot_vr_overlay::runtime::Vr>,
    /// Where the VR panel's page is captured; `None` where the VR panel cannot run.
    pub vr_panel_surface: Option<Arc<dyn astarot_vr_overlay::surface::PanelSurface>>,
    /// The subtitle fonts, from the settings' environment ([`overlay::default_fonts`]).
    pub overlay_fonts: Arc<dyn Fn(&crate::config::Environment) -> Arc<astarot_vr_overlay::fonts::FontLibrary> + Send + Sync>,
    /// How often the overlay looks for SteamVR while it does not run (10 seconds), and the
    /// watch of SteamVR's auto-launch looks whether it runs ([`steamvr`]).
    pub steamvr_poll: Duration,
    /// This install as SteamVR starts it: the executable with the manifest the Windows package
    /// ships beside it ([`steamvr::this_install`]). `None` where there is none (the Linux
    /// packages, a development build): the VR page says SteamVR cannot start this build. Tests
    /// give a folder of their own.
    pub steamvr_install: Option<astarot_vr_overlay::registration::Install>,
    /// Chat reading's screen, VR runtime, ONNX Runtime and model files ([`ocr::RealOcr`]).
    pub ocr: Arc<dyn ocr::OcrPlatform>,
    /// Opens the source selected for a Talk AI session on a screen worker.
    pub talk_screen: talk_ai::ScreenFactory,
    /// OpenAI Realtime endpoint. Tests replace it with a loopback service.
    pub talk_cloud_url: &'static str,
    /// Where chat lines read by OCR go: the message pipeline ([`ocr::OcrDelivery`]).
    pub ocr_message: ocr::OcrDelivery,
    /// The app's own updater behind the update endpoints ([`updates`]). Switched off by
    /// default, as Python shipped it; the app gives the updater of its update page.
    pub software_updates: Arc<dyn updates::SoftwareUpdates>,
    /// The microphone and speaker captures of speech recognition (WASAPI, or the PipeWire capture
    /// of `astarot-audio-routing` on Linux); tests feed PCM of their own.
    pub transcription_capture: TranscriptionCapture,
    /// Where the cloud recognition engines are (Groq, OpenAI, Deepgram).
    pub transcription_endpoints: astarot_transcription::providers::Endpoints,
    /// A VAD engine the recorders use while `*_ENABLE_VAD` is on, in place of Silero VAD on the
    /// speech.cpp server of realtime recognition ([`astarot_transcription::server_vad`], decision
    /// 13). `None` uses the server. Tests give a fake.
    pub vad: Option<astarot_transcription::vad::Vad>,
    /// Speech output, the monitor, the managed route's gate, direct voice and the RVC worker
    /// with its runtime downloads ([`voice::NativeVoice`]). Tests give fakes.
    pub voice: Arc<dyn voice::VoicePlatform>,
    /// Where the API keys are kept instead of `config.json`: the OS credential store by default,
    /// with `secrets.json` in the settings folder as the place keys move from
    /// ([`crate::config::secrets`]). Tests give a [`MemoryStore`] (alone, or standing in for the
    /// OS store) to look in or to make fail; they never touch the PC's own credentials.
    ///
    /// [`MemoryStore`]: crate::config::secrets::MemoryStore
    pub secret_store: crate::config::secrets::StoreSource,
    /// Reads the GPUs' memory for the flow panel ([`crate::gpu_memory`]); tests give a fixed one.
    pub gpu_memory: crate::gpu_memory::Reader,
    /// How long realtime recognition waits for speech.cpp and for its previous session; tests
    /// shorten them.
    pub realtime_limits: RealtimeLimits,
    /// How long turning a recorder off waits for an engine request in flight
    /// ([`astarot_transcription::recorder::STOP_WAIT`], 15 s); tests shorten it.
    pub recorder_stop_wait: Duration,
}

impl Default for Services {
    fn default() -> Self {
        // OpenVR has one connection per process: the overlays and the clipboard share it.
        let vr: Arc<dyn astarot_vr_overlay::runtime::Vr> = Arc::new(astarot_vr_overlay::shared::SharedVr::new(Arc::new(
            astarot_vr_overlay::openvr::OpenVr::new(),
        )));
        Self {
            translation_weight_available: Arc::new(|_| false),
            speech_server_launch: Arc::new(speech::bundled_launch),
            model_downloads: Arc::new(downloads::default_downloads),
            speech_binary: Arc::new(downloads::default_speech_binary),
            model_target_idle: Arc::new(|_| true),
            telemetry: Arc::new(astarot_ops::telemetry::Telemetry::default),
            telemetry_forced_off: Arc::new(telemetry::forced_off_from_environment),
            osc: Arc::new(adapters::open_osc),
            vrc_mic_mute: Arc::new(|_| {}),
            stop_mic_transcription: Arc::new(|| {}),
            retire_legacy_translation_weights: false,
            translation_transport: astarot_translation::http::system_proxy(),
            transcription_transport: astarot_translation::http::system_proxy(),
            translation_endpoints: astarot_translation::providers::Endpoints::default(),
            local_translation: Arc::new(translation::default_local_translation),
            transliteration: Arc::new(messages::shipped_readings),
            clipboard: clipboard::steamvr_clipboard(Arc::clone(&vr), Arc::new(astarot_adapters::clipboard::system_desktop)),
            audio: Arc::new(astarot_audio_routing::platform::NativePlatform),
            vr,
            vr_panel_surface: Some(astarot_vr_overlay::surface::platform()),
            overlay_fonts: Arc::new(overlay::default_fonts),
            steamvr_poll: Duration::from_secs(10),
            steamvr_install: steamvr::this_install(),
            ocr: ocr::real_platform(),
            talk_screen: Arc::new(talk_ai::open_native_screen),
            talk_cloud_url: talk_ai::OPENAI_URL,
            ocr_message: Arc::new(ocr::pipeline_delivery),
            software_updates: Arc::new(updates::Disabled),
            transcription_capture: Arc::new(default_transcription_capture),
            transcription_endpoints: astarot_transcription::providers::Endpoints::default(),
            vad: None,
            voice: Arc::new(voice::NativeVoice),
            secret_store: Arc::new(crate::config::secrets::default_store),
            gpu_memory: crate::gpu_memory::native_reader(),
            realtime_limits: RealtimeLimits::default(),
            recorder_stop_wait: astarot_transcription::recorder::STOP_WAIT,
        }
    }
}

/// What the endpoints share.
pub struct Core {
    config: Arc<Config>,
    log: Arc<Log>,
    output: Arc<dyn Output>,
    services: Services,
    watchdog: Mutex<Option<astarot_ops::watchdog::Watchdog>>,
    shutdown_requested: AtomicBool,
    shut_down: Mutex<bool>,
    /// The language and engine settings change together under this lock.
    pub(crate) language_lock: Mutex<()>,
    /// A key, its URL and its models change together under this lock (`config.credential_lock`).
    pub(crate) credential_lock: Mutex<()>,
    /// The VR windows' saved positions change under this lock (`_VR_WINDOW_SETTINGS_LOCK`).
    pub(crate) vr_window_lock: Mutex<()>,
    translation_available: Mutex<Option<bool>>,
    speech: speech::SpeechServers,
    /// The model downloads and the usage events, made on first use.
    ops: std::sync::OnceLock<downloads::Ops>,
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
    /// The GPU check the user starts to report how speech.cpp runs here ([`gpu_check`], #288).
    gpu_check: gpu_check::GpuCheck,
    /// Which update channel's start-up check may still report ([`updates`], #1017).
    update_checks: Arc<updates::UpdateChecks>,
    talk_ai: Mutex<talk_ai::Session>,
}

/// The captures of speech recognition for the settings' environment.
pub type TranscriptionCapture =
    Arc<dyn Fn(&crate::config::Environment) -> Arc<dyn astarot_transcription::capture::CapturePlatform> + Send + Sync>;

/// This computer's devices: WASAPI on Windows, the PipeWire capture of `astarot-audio-routing` on
/// Linux (the `vrct-asr-capture` helper of 0.5.x is gone; decision 2 of #733).
fn default_transcription_capture(_env: &crate::config::Environment) -> Arc<dyn astarot_transcription::capture::CapturePlatform> {
    Arc::new(astarot_transcription::capture::NativeCapture::new())
}

impl Core {
    pub fn new(config: Arc<Config>, log: Arc<Log>, output: Arc<dyn Output>, services: Services) -> Arc<Self> {
        let transcription = transcription::Transcription::new(&config);
        // Mic mute sync reaches the microphone's recognition through the services.
        let services = transcription.wrap_services(services);
        let speech = speech::SpeechServers::new((services.speech_server_launch)(config.environment()));
        let translation = translation::Translators::new(&services, config.environment());
        let audio = audio_devices::AudioDevices::new(Arc::clone(&config), Arc::clone(&output), Arc::clone(&log), Arc::clone(&services.audio));
        Arc::new(Self {
            config,
            log,
            output,
            services,
            watchdog: Mutex::new(None),
            shutdown_requested: AtomicBool::new(false),
            shut_down: Mutex::new(false),
            language_lock: Mutex::new(()),
            credential_lock: Mutex::new(()),
            vr_window_lock: Mutex::new(()),
            translation_available: Mutex::new(None),
            speech,
            ops: std::sync::OnceLock::new(),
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
            gpu_check: gpu_check::GpuCheck::default(),
            update_checks: Arc::default(),
            talk_ai: Mutex::default(),
        })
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
        self.stamp_voice(endpoint, data);
    }

    pub fn start_watchdog(&self, timeout: Duration, interval: Duration, on_timeout: Arc<dyn Fn() + Send + Sync>) {
        let watchdog = astarot_ops::watchdog::Watchdog::new(timeout, interval);
        watchdog.set_callback(move || on_timeout());
        watchdog.start_in_thread();
        *self.watchdog.lock().unwrap() = Some(watchdog);
    }

    pub fn feed_watchdog(&self) {
        if let Some(watchdog) = self.watchdog.lock().unwrap().as_ref() {
            watchdog.feed();
        }
    }

    pub fn shutdown_requested(&self) -> bool {
        self.shutdown_requested.load(Ordering::SeqCst)
    }

    /// Stops what runs and saves the settings (`Controller.shutdown`). Runs once.
    pub fn shutdown(&self) {
        self.shutdown_requested.store(true, Ordering::SeqCst);
        let mut done = self.shut_down.lock().unwrap();
        if *done {
            return;
        }
        *done = true;
        self.step("Shutdown");
        self.close_gpu_check();
        self.stop_talk_ai();
        self.stop_transcription();
        self.close_voice();
        self.close_speech_servers();
        self.close_local_translation();
        self.close_model_downloads();
        self.stop_audio_devices();
        self.stop_ocr();
        self.stop_adapters();
        self.stop_conversation_log();
        self.stop_overlay();
        self.stop_steamvr_watch();
        self.config.save_now();
        self.stop_telemetry();
    }

    /// The end of the run: the watchdog and the settings saver stop.
    pub fn close(&self) {
        if let Some(watchdog) = self.watchdog.lock().unwrap().as_ref() {
            watchdog.stop(Some(Duration::from_secs(1)));
        }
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

/// Python's `int(value)`: an integer, a finite float cut toward zero, `True` and `False`, or a
/// string of a whole number. `None` where Python raises.
pub fn python_int(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.is_finite() && f.abs() < 9.2e18).map(|f| f.trunc() as i64)),
        Value::String(s) => {
            let text = s.trim().replace('_', "");
            if s.trim().starts_with('_') || s.trim().ends_with('_') || s.contains("__") {
                return None;
            }
            text.parse::<i64>().ok()
        }
        _ => None,
    }
}

/// Python's `float(value)` for the values the UI sends.
pub fn python_float(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// Python's `round(value, digits)` for a finite float: the nearest decimal of the exact binary
/// value, as Python rounds it (not `(value * 10^digits).round()`, which differs at some ties).
pub fn python_round(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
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

/// What [`Core::shutdown`] does with each field of [`Core`] (#1341). The stop is a list written
/// by hand, and a server left off it runs on until the last `Arc<Core>` goes (the routed
/// llama.cpp server did). A field added to `Core` fails the test below until it is named here,
/// with the steps of `shutdown` that stop what it runs or why it runs nothing that outlives the
/// run.
#[cfg(test)]
mod shutdown_duties {
    enum Duty {
        /// The calls on `self` in `shutdown` (`close_voice`, `config.save_now`).
        Stops(&'static [&'static str]),
        /// Why nothing of it runs on after the run.
        Nothing(&'static str),
    }
    use Duty::{Nothing, Stops};

    const DUTIES: &[(&str, Duty)] = &[
        ("config", Stops(&["config.save_now"])),
        ("log", Nothing("each line is written as it comes")),
        ("output", Nothing("the host's: each line goes out as it is answered")),
        ("services", Nothing("what the parts are made with")),
        ("watchdog", Nothing("Core::close stops it, after the shutdown")),
        ("shutdown_requested", Nothing("the shutdown's own flag")),
        ("shut_down", Nothing("the shutdown's own guard")),
        ("language_lock", Nothing("a lock")),
        ("credential_lock", Nothing("a lock")),
        ("vr_window_lock", Nothing("a lock")),
        ("translation_available", Nothing("a value")),
        ("speech", Stops(&["close_speech_servers"])),
        ("ops", Stops(&["close_model_downloads", "stop_telemetry"])),
        ("adapters", Stops(&["stop_adapters"])),
        // The local model's server; the providers are asked request by request.
        ("translation", Stops(&["close_local_translation"])),
        ("messages", Stops(&["stop_conversation_log"])),
        ("speaker_names", Nothing("the names in memory; they are not saved")),
        ("audio", Stops(&["stop_audio_devices"])),
        ("vr", Stops(&["stop_overlay"])),
        ("steamvr", Stops(&["stop_steamvr_watch"])),
        ("ocr", Stops(&["stop_ocr"])),
        ("transcription", Stops(&["stop_transcription"])),
        ("voice", Stops(&["close_voice"])),
        ("gpu_memory", Nothing("each reading is one run of its own thread, which ends by itself")),
        ("gpu_check", Stops(&["close_gpu_check"])),
        ("update_checks", Nothing("a counter; the checks read shutdown_requested before they report")),
        ("talk_ai", Stops(&["stop_talk_ai"])),
    ];

    /// Calls in `shutdown` that stop no field: its own bookkeeping.
    const BOOKKEEPING: &[&str] = &["shutdown_requested.store", "step"];

    const SOURCE: &str = include_str!("mod.rs");

    /// The fields of `Core`, read from this file.
    fn fields() -> Vec<&'static str> {
        let body = SOURCE.split_once("\npub struct Core {\n").expect("pub struct Core").1;
        let body = body.split_once("\n}\n").expect("the end of Core").0;
        body.lines()
            .filter_map(|line| line.strip_prefix("    ").filter(|rest| !rest.starts_with(' ')))
            .map(|line| line.trim_start_matches("pub(crate) ").trim_start_matches("pub "))
            .filter_map(|line| line.split_once(':').map(|(name, _)| name))
            .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            .collect()
    }

    /// The calls on `self` in the body of `shutdown`, in order.
    fn steps() -> Vec<&'static str> {
        let body = SOURCE.split_once("    pub fn shutdown(&self) {\n").expect("Core::shutdown").1;
        let body = body.split_once("\n    }\n").expect("the end of Core::shutdown").0;
        body.lines()
            .filter_map(|line| line.trim().strip_prefix("self."))
            .filter_map(|call| call.split_once('(').map(|(name, _)| name))
            .collect()
    }

    #[test]
    fn every_field_of_the_core_is_stopped_at_shutdown_or_says_why_not() {
        let (fields, steps) = (fields(), steps());
        let named: Vec<&str> = DUTIES.iter().map(|(field, _)| *field).collect();
        for field in &fields {
            assert!(
                named.contains(field),
                "Core::{field} is not in DUTIES: name the steps of Core::shutdown that stop what it runs, or why it runs nothing"
            );
        }
        for field in &named {
            assert!(fields.contains(field), "DUTIES names Core::{field}, which Core no longer has");
        }
        for (field, duty) in DUTIES {
            match duty {
                Stops(calls) => {
                    for call in *calls {
                        assert!(steps.contains(call), "Core::shutdown does not call self.{call}, which stops Core::{field}");
                    }
                }
                Nothing(why) => assert!(!why.trim().is_empty(), "Core::{field} does not say why nothing of it runs on"),
            }
        }
        for step in &steps {
            let claimed = DUTIES.iter().any(|(_, duty)| matches!(duty, Stops(calls) if calls.contains(step)));
            assert!(claimed || BOOKKEEPING.contains(step), "Core::shutdown calls self.{step}, which no field in DUTIES names");
        }
    }
}
