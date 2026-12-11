//! The start-up sequence (`Controller.init`) and its notifications.
//!
//! The UI waits for `/run/initialization_complete`: one object with the answer of almost every
//! `/get/data/...` endpoint. Until it is sent, endpoints marked "wait" answer 423 inside and are
//! tried again. The order of the notifications before it is that of Python:
//! `/run/connected_network` (null: nothing is probed unless a download is due),
//! `/run/initialization_progress` 1 to 4, `/run/enable_ai_models`, the engines.

use super::Core;
use crate::dispatch::{Dispatcher, Routes};
use crate::errors::{ErrorReply, UiErrorCode};
use crate::languages::{RETIRED_TRANSLATION_WEIGHTS, RETIRED_TRANSLATION_WEIGHT_RESET, TRANSLATION_WEIGHTS};
use serde_json::{Map, Value, json};
use crate::config::keys;

/// Left out of `/run/initialization_complete`: they reach the network, a device or a server, or
/// they describe what runs. The UI asks for them itself (`_INIT_MAPPING_EXCLUDED_ENDPOINTS`).
pub const INIT_EXCLUDED: [&str; 15] = [
    "/get/data/available_releases",
    "/get/data/ocr_readiness",
    "/get/data/ocr_capture_status",
    "/get/data/vrchat_osc_presence",
    "/get/data/realtime_asr_models",
    "/get/data/telemetry_preview",
    "/get/data/tts_engine_voices",
    // Core only: reads the system's fonts (slow on the first call).
    "/get/data/overlay_font_missing_languages",
    // Core only: reads the GPUs, and only while the flow panel is shown (#448).
    "/get/data/gpu_memory",
    // Core only: reads the app's processes and the GPUs, and only while a window shows the
    // resource readout (#1924).
    "/get/data/resource_usage",
    // Core only: what the switches would add, asked only while the main window is in sight
    // (#1925); the sizes it needs are read off the start.
    "/get/data/resource_forecast",
    // Core only: whether a voice audition plays (#415); asked only while one is pressed.
    "/get/data/voice_audition_state",
    // Core only: the GPU check (#288); asked only on its section of the settings.
    "/get/data/gpu_check_state",
    // Core only: asks SteamVR (#1384); the VR page asks when it opens.
    "/get/data/steamvr_auto_launch",
    // Core only: spawns bundled speech.cpp (`speech devices --json`) to enumerate GPUs;
    // the Speech Servers section asks for it when opened (core-integration.md #16).
    "/get/data/speech_server_devices",
];

/// The weights under a non-commercial license (CC-BY-NC-4.0).
pub fn non_commercial(weight: &str) -> bool {
    weight.starts_with("nllb-200")
}

impl Core {
    /// Runs the start-up sequence; the caller opens the endpoints afterwards.
    pub fn init(&self, dispatcher: &Dispatcher) {
        let config = self.config();
        self.announce_overlay();
        self.notify("connected_network", Value::Null);
        self.notify("initialization_progress", json!(1));

        let weight = config.read(keys::CTRANSLATE2_WEIGHT_TYPE);
        let available = (self.services().translation.weight_available)(&weight)
            || super::translation::default_weight_available(config.environment(), &weight);
        self.set_translation_available(available);
        let uses_local = config.read(keys::SELECTED_TRANSLATION_ENGINES).engine(&config.read(keys::SELECTED_TAB_NO)) == "CTranslate2";
        self.notify("enable_ai_models", json!(!(uses_local && !available)));

        self.step("Init Translation Engine Status");
        // Every engine is checked as Python checked it (keys, servers, models), at the same time.
        let status = self.check_translation_engines(available);
        config.store_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS, Value::Object(status));

        self.step("Init Transcription Engine Status");
        // Checked as Python checked them (keys and model lists), at the same time.
        let status = self.check_transcription_engines();
        for (engine, usable) in &status {
            if usable != &json!(true) {
                self.forget_failed_engine(engine);
            }
        }
        config.store_json(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS, Value::Object(status));
        self.notify("initialization_progress", json!(2));

        self.step("Set Translation Engine");
        // An engine entry of the translation catalog the local translation refused: its id and
        // the fixed reason, so that the user can find why a model of theirs is not listed.
        for (id, reason) in super::translation::refused_models(config.environment()) {
            self.step(&format!("Translation model folder refused: {id} ({reason})"));
        }
        // The saved selection named a model of the retired `translation-models` folder (#597):
        // the setting went back to the default model. A fixed code only; the folder's name is
        // the user's data.
        let saved = config.saved_at_start(keys::CTRANSLATE2_WEIGHT_TYPE);
        if saved.as_str().is_some_and(|w| w.starts_with(super::translation::RETIRED_WEIGHT_PREFIX)) {
            self.step(&format!("Translation model selection reset to the default ({})", super::translation::RETIRED_SELECTION_RESET));
        }
        let mut weights = Map::new();
        let candidates: Vec<String> = config
            .read_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST)
            .as_array()
            .map(|list| list.iter().filter_map(|w| w.as_str().map(str::to_string)).collect())
            .unwrap_or_else(|| TRANSLATION_WEIGHTS.iter().map(|w| w.to_string()).collect());
        for candidate in &candidates {
            let present = if *candidate == weight {
                available
            } else {
                (self.services().translation.weight_available)(candidate)
                    || super::translation::default_weight_available(config.environment(), candidate)
            };
            weights.insert(candidate.clone(), json!(present));
        }
        config.store_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT, Value::Object(weights));
        self.update_translation_engine_and_list();
        self.step("Set Transcription Engine");
        self.update_transcription_engine(None);
        self.notify("initialization_progress", json!(3));
        // The engine checks above are what can hang. Past the start-up's deadline the run has
        // been stopped meanwhile; nothing below may start after that.
        if self.startup_abandoned() {
            return;
        }
        self.step("Init Logger");
        self.start_conversation_log();
        self.check_software_update_in_background();
        self.notify("initialization_progress", json!(4));
        if self.startup_abandoned() {
            return;
        }
        self.step("Init Overlay");
        self.sync_overlay_running();
        self.start_steamvr_watch();
        self.start_adapters();
        self.start_avatar_link();
        self.start_audio_devices();

        self.step("Revalidate Selected Models");
        config.revalidate_selected_models();

        // Not before the user has answered the notice.
        self.start_telemetry();
        if self.startup_abandoned() {
            return;
        }

        self.step("Update settings");
        let settings = self.snapshot_of(dispatcher.routes());
        // What the switches show from now on: the watch sends it again only when it changes.
        if let Some(readiness) = settings.get(super::readiness::ENDPOINT) {
            self.readiness.sent(readiness.clone());
        }
        self.notify("initialization_complete", Value::Object(settings));
        self.notify_adapters_started();
        self.notify_after_start();
    }

    /// Whether the run was stopped while the start-up went on (its deadline passed, or the host
    /// ended it). Then what the start-up may have started after the stop is stopped again, once
    /// the stop itself has finished: the overlay, the servers, the device watch and the usage
    /// events would otherwise run until the process ends, holding their ports and SteamVR.
    fn startup_abandoned(&self) -> bool {
        if !self.shutdown_requested() {
            return false;
        }
        // Waits for a shutdown still running on another thread.
        let _done = self.shut_down.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.step("The run was stopped during the start-up; stopping what it started");
        self.stop_conversation_log();
        self.stop_overlay();
        self.stop_steamvr_watch();
        self.stop_adapters();
        self.stop_audio_devices();
        self.stop_telemetry();
        true
    }

    /// The answers of the `/get/data/...` endpoints the UI needs at start (`updateConfigSettings`).
    /// A getter that fails gives `null`; the rest still go out.
    /// The answers of every `/get/data/` endpoint of `routes` but [`INIT_EXCLUDED`]: what
    /// `/run/initialization_complete` carries, and what the core's snapshot gives the settings window
    /// when it opens (`Backend::ui_snapshot`, #1236, #1352).
    pub(crate) fn snapshot_of(&self, routes: &Routes) -> Map<String, Value> {
        let mut settings = Map::new();
        for endpoint in routes.endpoints() {
            if !endpoint.starts_with("/get/data/") || INIT_EXCLUDED.contains(&endpoint) {
                continue;
            }
            let route = routes.get(endpoint).expect("listed above");
            let handler = route.handler.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(&Value::Null)));
            let value = match result {
                Ok(reply) => reply.result,
                Err(_) => {
                    self.step("updateConfigSettings: a value could not be read");
                    Value::Null
                }
            };
            settings.insert(endpoint.to_string(), value);
        }
        settings
    }

    /// Notices the UI shows once it is ready.
    fn notify_after_start(&self) {
        let config = self.config();
        let weight = config.read(keys::CTRANSLATE2_WEIGHT_TYPE);
        if !config.read(keys::CTRANSLATE2_LICENSE_NOTICE_SHOWN) && non_commercial(&weight) {
            let error = ErrorReply::new(UiErrorCode::WeightCtranslate2NonCommercialNotice, json!({ "weight_type": weight, "license": "CC-BY-NC-4.0" }));
            self.run(400, super::run_endpoint("ctranslate2_license_notice"), error.into_body());
            let _ = config.write(keys::CTRANSLATE2_LICENSE_NOTICE_SHOWN, true);
        }
        // The saved choice named a weight the app no longer offers (#565): it failed the list's
        // check and the default is used. Said once: the file then holds the default.
        let saved = config.saved_at_start(keys::CTRANSLATE2_WEIGHT_TYPE);
        if let Some(retired) = saved.as_str().filter(|w| RETIRED_TRANSLATION_WEIGHTS.contains(w)) {
            let data = json!({ "weight_type": retired, "selected": config.read(keys::CTRANSLATE2_WEIGHT_TYPE) });
            let error = ErrorReply::new(RETIRED_TRANSLATION_WEIGHT_RESET, data);
            self.run(400, super::run_endpoint("translation_model_retired"), error.into_body());
        }
        for key in config.invalid_saved_api_urls() {
            let (endpoint, code) = match key.as_str() {
                name if name == keys::LMSTUDIO_URL.name() => ("/set/data/lmstudio_url", UiErrorCode::ConnectionLmstudioUrlInvalid),
                name if name == keys::OLLAMA_URL.name() => ("/set/data/ollama_url", UiErrorCode::ConnectionOllamaUrlInvalid),
                name if name == keys::OPENAI_COMPATIBLE_URL.name() => ("/set/data/openai_compatible_url", UiErrorCode::ConnectionOpenaiCompatibleUrlInvalid),
                _ => ("/set/data/custom_whisper_url", UiErrorCode::ConnectionTranscriptionCustomUrlInvalid),
            };
            self.notify_error(endpoint, ErrorReply::new(code, json!("")));
        }
        if let Some(backup) = config.unreadable_backup() {
            self.notify("config_file_unreadable", json!({ "backup": backup.to_string_lossy() }));
        }
        let failed = self.notifier();
        let recovered = self.notifier();
        config.set_save_callbacks(
            std::sync::Arc::new(move |reason, path| {
                failed("config_save_failed", json!({ "reason": reason, "path": path.to_string_lossy() }));
            }),
            std::sync::Arc::new(move || recovered("config_save_recovered", json!(true))),
        );
        // The key store failed: the key stays usable for this run and is tried again.
        let output = std::sync::Arc::clone(&self.output);
        let kind = config.secret_store().kind();
        config.set_secret_callback(std::sync::Arc::new(move |operation, entries, reason| {
            let data = json!({ "operation": operation, "entries": entries, "reason": reason, "store": kind });
            let body = ErrorReply::new(UiErrorCode::SecretStoreFailed, data).into_body();
            output.answer(400, Some(super::run_endpoint("secret_store_failed")), &body);
        }));
        self.step("End Initialization");
    }

    /// Work after the endpoints opened.
    pub fn after_init(self: &std::sync::Arc<Self>) {
        // Each change of what the switches need goes out from now on (#1333).
        if self.readiness.start(std::sync::Arc::downgrade(self)).is_err() {
            self.log().error("The feature readiness watch could not be started");
        }
        // Safe mode's limit needs the memories' sizes: read now, off this thread, so that they
        // are known before a switch can be pressed or safe mode is turned on (#1971).
        self.start_reading_machine();
        if self.services().translation.retire_legacy_weights {
            self.retire_legacy_translation_weights();
        }
        self.start_speech_servers_at_launch();
    }

    /// Removes the Python backend's CTranslate2 weights, after start-up and off the request
    /// threads (they can be several GB). Fixed log lines only.
    fn retire_legacy_translation_weights(&self) {
        let data_dir = self.config().environment().data_dir.clone();
        if super::legacy_weights::present(&data_dir).is_empty() {
            return;
        }
        let log = std::sync::Arc::clone(self.log());
        std::thread::Builder::new()
            .name("retire_legacy_weights".into())
            .spawn(move || {
                let removed = super::legacy_weights::remove(&data_dir);
                log.step(if removed.failed == 0 {
                    "Removed the CTranslate2 weights of the Python backend"
                } else {
                    "Some CTranslate2 weights of the Python backend could not be removed"
                }, None);
            })
            .ok();
    }

    /// What Python's start-up does for a recognition engine whose check failed
    /// (`Controller.init`): the engines that find their models on a server forget the model
    /// list and the selected model, so the next successful check selects again. Saved API keys
    /// are kept, as in Python: a failed check cannot tell a refused key from a network that is
    /// down. The translation engines are handled by `check_translation_engines`.
    pub(crate) fn forget_failed_engine(&self, engine: &str) {
        let Some((list, selected)) = super::transcription::model_keys(engine) else { return };
        let config = self.config();
        config.store_json(list, json!([]));
        if engine == "Deepgram" {
            config.store_json(keys::DEEPGRAM_MODEL_LANGUAGES, json!({}));
        }
        let _ = config.write_json(selected, Value::Null);
    }
}
