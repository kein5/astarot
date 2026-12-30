//! The endpoints, in the order of Python's `mapping` ([`mainloop.py`]). An endpoint whose feature
//! is not wired yet is not listed and answers 404; `docs/records/core-integration.md` keeps
//! the list of what is left.
//!
//! [`mainloop.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/mainloop.py

use super::settings::{
    get, set_compute_device, set_integer, set_integer_or_message, set_threshold, set_transcription_model,
    store_object, store_typed, store_usage_presets, switch, vad_switch,
};
use super::{Core, languages, ok, ok_true};
use crate::config::Setting;
use crate::errors::UiErrorCode;
use crate::dispatch::{
    CommandHooks, CoreCommand, CoreSwitch, CredentialProvider, LocalServer, MessageFormatKind,
    OverlayLogKind, ProviderModelTarget, ProviderUrlTarget, RemoteSecretTarget, Routes,
    TranscriptionCountField, WhisperThresholdField,
};
use crate::protocol::Reply;
use crate::protocol::input::settings_objects::{
    AvatarParametersChange, ComputeDeviceChoice, ExperimentalFeaturesChange, HotkeysChange, HotkeysExtraChange,
    MessageFormatInput, RouteSwitchesChange, SavedPhrasesChange, ThemeInput, WindowGeometryInput, WordFilterList,
};
use crate::protocol::input::settings_scalars::{
    CatalogLayoutInput, LlmInstructionsInput, LlmTemperatureInput, OcrPortalRestoreTokenInput,
    SendMessageButtonTypeInput, StrictString, UiLanguageInput, UsageEnvironmentInput, UsagePresetsWrite,
};
use crate::protocol::input::{
    DesktopCaptions, DesktopPlacement, EnginesChoice, FromRequest, Int, IoFlowOverlay, Measure, TargetLanguagesChoice, Text, YourLanguagesChoice,
};
use serde_json::{Value, json};
use std::sync::Arc;
use crate::config::keys;

/// The endpoint waits for start-up to end (`"status": False` in Python's `mapping`).
pub(crate) const WAIT: bool = true;
/// The endpoint answers from the start.
pub(crate) const OPEN: bool = false;

/// Adds endpoints; each area of the controller adds its own through it.
pub(crate) struct Builder<'a> {
    pub(crate) routes: Routes,
    pub(crate) core: &'a Arc<Core>,
}

impl Builder<'_> {
    pub(crate) fn add(&mut self, endpoint: &str, wait: bool, handler: impl Fn(&Value) -> Reply + Send + Sync + 'static) {
        self.routes.add(endpoint, wait, handler);
    }

    /// A handler that needs the core.
    pub(crate) fn with(&mut self, endpoint: &str, wait: bool, handler: impl Fn(&Arc<Core>, &Value) -> Reply + Send + Sync + 'static) {
        let core = Arc::clone(self.core);
        self.routes.add(endpoint, wait, move |data| handler(&core, data));
    }

    /// A handler that takes its request's value as `I`, decoded at the boundary
    /// ([`crate::protocol::input`]).
    pub(crate) fn command<I: FromRequest>(
        &mut self,
        endpoint: &str,
        wait: bool,
        handler: impl Fn(&Arc<Core>, I) -> Reply + Send + Sync + 'static,
    ) {
        let core = Arc::clone(self.core);
        self.routes.add(endpoint, wait, move |data| handler(&core, I::from_request(data)));
    }

    pub(crate) fn get<T: 'static>(&mut self, endpoint: &str, wait: bool, key: Setting<T>) {
        let handler = get(self.core, key);
        self.add(endpoint, wait, handler);
    }

    /// `/get/data/x`, `/set/enable/x` and `/set/disable/x` of a plain switch.
    pub(crate) fn switch(&mut self, name: &str, key: Setting<bool>, with_get: bool) {
        if with_get {
            self.get(&format!("/get/data/{name}"), OPEN, key);
        }
        let on = switch(self.core, key, true);
        let off = switch(self.core, key, false);
        self.add(&format!("/set/enable/{name}"), OPEN, on);
        self.add(&format!("/set/disable/{name}"), OPEN, off);
    }

    /// The VAD switch of a source: [`vad_switch`].
    fn vad_switch(&mut self, name: &str, key: Setting<bool>) {
        self.get(&format!("/get/data/{name}"), OPEN, key);
        let on = vad_switch(self.core, key, true);
        let off = vad_switch(self.core, key, false);
        self.add(&format!("/set/enable/{name}"), OPEN, on);
        self.add(&format!("/set/disable/{name}"), OPEN, off);
    }
}

pub fn routes(core: &Arc<Core>) -> Routes {
    let mut b = Builder { routes: Routes::new(), core };

    // Main window
    b.switch("foreground", keys::ENABLE_FOREGROUND, true);
    b.get("/get/data/selected_tab_no", OPEN, keys::SELECTED_TAB_NO);
    b.command("/set/data/selected_tab_no", OPEN, |core, tab| languages::set_tab(core, tab));
    b.with("/get/data/selectable_translation_engines", OPEN, |core, _| ok(json!(core.selectable_translation_engines())));
    b.with("/get/data/selectable_language_list", OPEN, |core, _| ok(json!(core.language_and_country_list())));
    b.get("/get/data/selected_translation_engines", WAIT, keys::SELECTED_TRANSLATION_ENGINES);
    b.command("/set/data/selected_translation_engines", OPEN, |core, engines: Option<EnginesChoice>| languages::set_engines(core, engines));
    b.get("/get/data/selected_your_languages", OPEN, keys::SELECTED_YOUR_LANGUAGES);
    b.command("/set/data/selected_your_languages", OPEN, |core, own: Option<YourLanguagesChoice>| {
        languages::set_languages(core, keys::SELECTED_YOUR_LANGUAGES, own)
    });
    b.get("/get/data/selected_target_languages", OPEN, keys::SELECTED_TARGET_LANGUAGES);
    b.command("/set/data/selected_target_languages", OPEN, |core, targets: Option<TargetLanguagesChoice>| {
        languages::set_languages(core, keys::SELECTED_TARGET_LANGUAGES, targets)
    });
    b.with("/get/data/selectable_transcription_engines", WAIT, |core, _| ok(json!(core.selectable_transcription_engines())));
    b.get("/get/data/selected_transcription_engine", WAIT, keys::SELECTED_TRANSCRIPTION_ENGINE);
    b.command("/set/data/selected_transcription_engine", WAIT, |core, Text(engine)| {
        // Only an engine of the list can be chosen. Anything else (the retired Whisper and
        // Google, an unknown name, a value that is not a name) is refused and nothing stops:
        // Python's setter raised and the request answered 500 (#278).
        let listed = core.config().read_json(keys::SELECTABLE_TRANSCRIPTION_ENGINE_LIST);
        if !listed.as_array().is_some_and(|engines| engines.contains(&json!(engine))) {
            return super::error(UiErrorCode::ValidationConfigValueInvalid, core.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE));
        }
        // An engine the start-up left unchecked is checked first (#457); one that fails is
        // not selected.
        if !core.ensure_transcription_engine(&engine) {
            return ok(core.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE));
        }
        core.update_transcription_engine(Some(json!(engine)));
        ok(core.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE))
    });

    for (provider, list, key) in [
        ("groq_whisper", keys::SELECTABLE_GROQ_WHISPER_MODEL_LIST, keys::SELECTED_GROQ_WHISPER_MODEL),
        ("openai_whisper", keys::SELECTABLE_OPENAI_WHISPER_MODEL_LIST, keys::SELECTED_OPENAI_WHISPER_MODEL),
        ("custom_whisper", keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST, keys::SELECTED_CUSTOM_WHISPER_MODEL),
        ("deepgram", keys::SELECTABLE_DEEPGRAM_MODEL_LIST, keys::SELECTED_DEEPGRAM_MODEL),
    ] {
        if provider == "custom_whisper" {
            b.get("/get/data/custom_whisper_url", OPEN, keys::TRANSCRIPTION_CUSTOM_URL);
        }
        b.get(&format!("/get/data/selectable_{provider}_model_list"), OPEN, list);
        b.get(&format!("/get/data/selected_{provider}_model"), OPEN, key);
        // Start-up keeps the models it found without the credential lock, so a choice waits for
        // it to end (RV-14 in `docs/spec/atomicity.md`, #2056).
        b.command(&format!("/set/data/selected_{provider}_model"), WAIT, move |core, name: Text| {
            set_transcription_model(core, list, key, name)
        });
    }

    b.get("/get/data/selectable_release_channels", OPEN, keys::SELECTABLE_RELEASE_CHANNEL_LIST);
    b.get("/get/data/release_channel", OPEN, keys::SELECTED_RELEASE_CHANNEL);
    // A channel the user sets is theirs from then on: it no longer follows the version (#466).
    // Another channel than before is checked for updates again (#1017).
    b.command("/set/data/release_channel", OPEN, |core, Text(channel)| {
        let channel = json!(channel);
        let config = core.config();
        let before = config.read_json(keys::SELECTED_RELEASE_CHANNEL);
        match config.set_many(&[(keys::SELECTED_RELEASE_CHANNEL.name(), channel), (keys::RELEASE_CHANNEL_CHOSEN.name(), json!(true))]) {
            Ok(()) => {
                let now = config.read_json(keys::SELECTED_RELEASE_CHANNEL);
                if now != before {
                    core.release_channel_set();
                }
                ok(now)
            }
            Err(_) => super::error(UiErrorCode::ValidationConfigValueInvalid, config.read_json(keys::SELECTED_RELEASE_CHANNEL)),
        }
    });

    b.get("/get/data/telemetry", OPEN, keys::ENABLE_TELEMETRY);
    // Safe mode and its budget line (#1971, #1925): the switches follow through
    // /get/data/feature_readiness, which is sent again when either changes.
    b.switch("safe_mode", keys::SAFE_MODE, true);
    b.get("/get/data/resource_budget_deduction_gib", OPEN, keys::RESOURCE_BUDGET_DEDUCTION_GIB);
    b.command("/set/data/resource_budget_deduction_gib", OPEN, |core, value: Int| {
        set_integer(core, keys::RESOURCE_BUDGET_DEDUCTION_GIB, UiErrorCode::ValidationConfigValueInvalid, value, |v, _| {
            (0..=crate::config::schema::MAX_BUDGET_DEDUCTION_GIB).contains(&v)
        })
    });
    b.with("/run/shutdown", OPEN, |core, _| {
        core.shutdown();
        ok_true()
    });
    b.command("/run/swap_translation_languages", WAIT, |core, expected| languages::language_hotkey(core, false, expected));
    b.command("/run/next_language_preset", WAIT, |core, expected| languages::language_hotkey(core, true, expected));
    b.with("/run/swap_your_language_and_target_language", OPEN, |core, _| languages::swap_languages(core));
    // Turning translation on loads the local model and waits for the translation pipeline;
    // turning it off clears the switch and the microphone's queued speech of translations.
    b.with("/set/disable/translation", WAIT, |core, _| core.disable_translation());

    // Audio devices: the saved choices (the lists and the changes are in `audio_devices`)
    for (name, key) in [
        ("auto_mic_select", keys::AUTO_MIC_SELECT.as_json()),
        ("auto_speaker_select", keys::AUTO_SPEAKER_SELECT.as_json()),
        ("selected_mic_host", keys::SELECTED_MIC_HOST.as_json()),
        ("selected_mic_device", keys::SELECTED_MIC_DEVICE.as_json()),
        ("selected_mic_device_id", keys::SELECTED_MIC_DEVICE_ID.as_json()),
        ("selected_speaker_device", keys::SELECTED_SPEAKER_DEVICE.as_json()),
        ("selected_speaker_device_id", keys::SELECTED_SPEAKER_DEVICE_ID.as_json()),
    ] {
        b.get(&format!("/get/data/{name}"), OPEN, key);
    }
    b.get("/get/data/voice_settings", OPEN, keys::VOICE_SETTINGS);
    // Core only (#531): the block an RVC conversion cuts the microphone into, read when one
    // starts: 0 (the default) lets the worker choose. Refused unless 0 or 20 to 200 ms in
    // steps of 20; the saved value stays.
    b.get("/get/data/rvc_block_ms", OPEN, keys::RVC_BLOCK_MS);
    // Choosing Automatic, again or not, has the GPU timed again at the next start instead of
    // using the length kept for that voice model and GPU (decided 2026-11-21).
    b.command("/set/data/rvc_block_ms", OPEN, |core, value: Int| {
        let reply = set_integer(core, keys::RVC_BLOCK_MS, UiErrorCode::ValidationRvcBlockMs, value, |v, _| {
            u32::try_from(v).is_ok_and(crate::config::schema::is_valid_rvc_block)
        });
        let automatic = json!(astarot_voice_conversion::worker::AUTO_BLOCK_MS);
        if value.0 == Some(0) && core.config().read_json(keys::RVC_BLOCK_MS) == automatic {
            // Unwritten (a full disk), the kept length is used as before; the choice is saved.
            let runtimes = core.config().environment().state_dir.join(crate::shipped_libraries::RUNTIMES_FOLDER);
            let _ = astarot_voice_conversion::worker::ask_block_timing(&runtimes);
        }
        reply
    });
    // Core only (#1835, decision 2 (a) of 2026-12-04): the volume of the speech the TTS output
    // plays and of the converted voice, in percent: 50, 100 or 200 (small,
    // medium and large). The voice reads it at each block, so a change is heard at once, also in the
    // middle of a sentence. Anything else is refused, and the saved volume stays.
    for (name, key) in [("tts_output_volume", keys::TTS_OUTPUT_VOLUME), ("rvc_output_volume", keys::RVC_OUTPUT_VOLUME)] {
        b.get(&format!("/get/data/{name}"), OPEN, key);
        b.command(&format!("/set/data/{name}"), OPEN, move |core, value: Int| {
            set_integer(core, key, UiErrorCode::ValidationConfigValueInvalid, value, |v, _| {
                u16::try_from(v).is_ok_and(|v| crate::config::schema::OUTPUT_VOLUMES.contains(&v))
            })
        });
    }

    // Appearance
    b.get("/get/data/version", OPEN, keys::VERSION);
    b.get("/get/data/ui_scaling", OPEN, keys::UI_SCALING);
    b.command("/set/data/ui_scaling", OPEN, |core, value: Int| {
        set_integer_or_message(core, keys::UI_SCALING, "UI scaling must be a number", value)
    });
    b.get("/get/data/send_message_button_type", OPEN, keys::SEND_MESSAGE_BUTTON_TYPE);
    b.command("/set/data/send_message_button_type", OPEN, |core, button: Option<SendMessageButtonTypeInput>| {
        store_typed(core, keys::SEND_MESSAGE_BUTTON_TYPE, UiErrorCode::ValidationConfigValueInvalid, button.map(|SendMessageButtonTypeInput(kind)| json!(kind)))
    });
    b.switch("show_resend_button", keys::SHOW_RESEND_BUTTON, true);
    b.get("/get/data/font_family", OPEN, keys::FONT_FAMILY);
    b.command("/set/data/font_family", OPEN, |core, font: Option<StrictString>| {
        store_typed(core, keys::FONT_FAMILY, UiErrorCode::ValidationConfigValueInvalid, font.map(|StrictString(name)| json!(name)))
    });
    b.get("/get/data/ui_language", OPEN, keys::UI_LANGUAGE);
    b.command("/set/data/ui_language", OPEN, |core, lang: Option<UiLanguageInput>| {
        store_typed(core, keys::UI_LANGUAGE, UiErrorCode::ValidationConfigValueInvalid, lang.map(|UiLanguageInput(code)| json!(code)))
    });
    b.get("/get/data/main_window_geometry", OPEN, keys::MAIN_WINDOW_GEOMETRY);
    b.command("/set/data/main_window_geometry", OPEN, |core, geometry: Option<WindowGeometryInput>| {
        store_object(core, keys::MAIN_WINDOW_GEOMETRY, geometry)
    });
    // The settings window's own (#1236), applied by the app before the window shows.
    b.get("/get/data/settings_window_geometry", OPEN, keys::SETTINGS_WINDOW_GEOMETRY);
    b.command("/set/data/settings_window_geometry", OPEN, |core, geometry: Option<WindowGeometryInput>| {
        store_object(core, keys::SETTINGS_WINDOW_GEOMETRY, geometry)
    });

    // Compute device and the local translation
    b.with("/get/data/selectable_translation_compute_device_list", OPEN, |core, _| {
        // A GPU build of ONNX Runtime set up during the run joins the list, for the next start.
        let config = core.config();
        let listed = config.read_json(keys::SELECTABLE_COMPUTE_DEVICE_LIST).as_array().cloned().unwrap_or_default();
        let devices = super::translation::with_gpu_builds(listed.clone(), &config.environment().state_dir);
        if devices != listed {
            config.store_json(keys::SELECTABLE_COMPUTE_DEVICE_LIST, Value::Array(devices));
        }
        ok(config.read_json(keys::SELECTABLE_COMPUTE_DEVICE_LIST))
    });
    b.get("/get/data/selected_translation_compute_device", OPEN, keys::SELECTED_TRANSLATION_COMPUTE_DEVICE);
    b.command("/set/data/selected_translation_compute_device", OPEN, |core, device: Option<ComputeDeviceChoice>| {
        set_compute_device(core, device)
    });
    b.get("/get/data/selectable_ctranslate2_weight_type_dict", OPEN, keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT);
    b.get("/get/data/selected_ctranslate2_weight_type", OPEN, keys::CTRANSLATE2_WEIGHT_TYPE);
    b.get("/get/data/selected_translation_compute_type", OPEN, keys::SELECTED_TRANSLATION_COMPUTE_TYPE);
    b.command("/set/data/selected_translation_compute_type", OPEN, |core, Text(compute_type)| {
        // Python let a refused type raise: 500.
        match core.config().write_json(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, json!(compute_type)) {
            Ok(value) => ok(value),
            Err(_) => Reply::status(500, "Internal error"),
        }
    });

    // Transliteration (the conversion itself runs with the message pipeline)
    b.switch("convert_message_to_romaji", keys::CONVERT_MESSAGE_TO_ROMAJI, true);
    b.switch("convert_message_to_hiragana", keys::CONVERT_MESSAGE_TO_HIRAGANA, true);

    // Transcription settings
    b.get("/get/data/mic_threshold", OPEN, keys::MIC_THRESHOLD);
    b.command("/set/data/mic_threshold", OPEN, |core, value: Int| {
        set_integer(core, keys::MIC_THRESHOLD, UiErrorCode::ValidationMicThreshold, value, |v, c| {
            v >= 0 && v <= c.config().read_json(keys::MAX_MIC_THRESHOLD).as_i64().unwrap_or(0)
        })
    });
    b.switch("mic_automatic_threshold", keys::MIC_AUTOMATIC_THRESHOLD, true);
    b.get("/get/data/mic_record_timeout", OPEN, keys::MIC_RECORD_TIMEOUT);
    b.command("/set/data/mic_record_timeout", OPEN, |core, value: Int| {
        set_integer(core, keys::MIC_RECORD_TIMEOUT, UiErrorCode::ValidationMicRecordTimeout, value, |v, c| {
            v >= 0 && v <= c.config().read_json(keys::MIC_PHRASE_TIMEOUT).as_i64().unwrap_or(0)
        })
    });
    b.get("/get/data/mic_phrase_timeout", OPEN, keys::MIC_PHRASE_TIMEOUT);
    b.command("/set/data/mic_phrase_timeout", OPEN, |core, value: Int| {
        set_integer(core, keys::MIC_PHRASE_TIMEOUT, UiErrorCode::ValidationMicPhraseTimeout, value, |v, c| {
            v >= c.config().read_json(keys::MIC_RECORD_TIMEOUT).as_i64().unwrap_or(0)
        })
    });
    b.get("/get/data/mic_max_phrases", OPEN, keys::MIC_MAX_PHRASES);
    b.command("/set/data/mic_max_phrases", OPEN, |core, value: Int| {
        set_integer(core, keys::MIC_MAX_PHRASES, UiErrorCode::ValidationMicMaxPhrases, value, |v, _| v >= 0)
    });
    b.get("/get/data/hotkeys", OPEN, keys::HOTKEYS);
    b.command("/set/data/hotkeys", OPEN, |core, change: Option<HotkeysChange>| {
        store_typed(core, keys::HOTKEYS, UiErrorCode::ValidationConfigValueInvalid, change.map(|c| c.to_value()))
    });
    b.get("/get/data/hotkeys_extra", OPEN, keys::HOTKEYS_EXTRA);
    b.command("/set/data/hotkeys_extra", OPEN, |core, change: Option<HotkeysExtraChange>| {
        store_typed(core, keys::HOTKEYS_EXTRA, UiErrorCode::ValidationConfigValueInvalid, change.map(|c| c.to_value()))
    });
    // The avatar link (#382, controller/avatar.rs): it reads the setting as it runs.
    b.get("/get/data/avatar_parameters", OPEN, keys::AVATAR_PARAMETERS);
    b.command("/set/data/avatar_parameters", OPEN, |core, change: Option<AvatarParametersChange>| {
        store_typed(core, keys::AVATAR_PARAMETERS, UiErrorCode::ValidationConfigValueInvalid, change.map(|c| c.to_value()))
    });
    // The saved phrases (#445): the UI sends a slot's phrase as typed text when its hotkey or the
    // tray companion's control panel asks for it. A slot's audio (#1746) has its own endpoints
    // (controller/saved_phrases.rs).
    b.get("/get/data/saved_phrases", OPEN, keys::SAVED_PHRASES);
    b.command("/set/data/saved_phrases", OPEN, |core, change: Option<SavedPhrasesChange>| {
        store_typed(core, keys::SAVED_PHRASES, UiErrorCode::ValidationConfigValueInvalid, change.map(|c| c.to_value()))
    });
    b.get("/get/data/experimental_features", OPEN, keys::EXPERIMENTAL_FEATURES);
    // Turning off Talk AI also ends an open proxy conversation.
    b.command("/set/data/experimental_features", OPEN, |core, change: Option<ExperimentalFeaturesChange>| {
        let current = core.config().read(keys::EXPERIMENTAL_FEATURES);
        let changing = change
            .as_ref()
            .and_then(ExperimentalFeaturesChange::own_voice)
            .is_some_and(|next| next != current.is_on("own_voice"));
        let pause = changing.then(|| core.microphone.pause_recognition());
        if changing {
            // Invalidate queued lines before a switch can lift the requirement to verify.
            core.stop_for_own_voice_change();
        }
        let reply = store_typed(
            core,
            keys::EXPERIMENTAL_FEATURES,
            UiErrorCode::ValidationConfigValueInvalid,
            change.map(|c| c.to_value()),
        );
        if current.is_on("sound_events") != core.config().read(keys::EXPERIMENTAL_FEATURES).is_on("sound_events") {
            core.transcription().revoke_sounds();
        }
        drop(pause);
        if core.config().read(keys::EXPERIMENTAL_FEATURES).talk_ai_enabled() {
            core.stop_talk_proxy_unless_enabled();
            core.stop_talk_ai_codex_unless_enabled();
        } else {
            core.stop_talk_ai();
        }
        core.sync_external_cli_availability();
        reply
    });
    // The route switches (#1077): which outputs take their input, and whether with the translation.
    // A request may give some routes and some fields; the rest keep theirs.
    b.get("/get/data/route_switches", OPEN, keys::ROUTE_SWITCHES);
    // The other party's voice route to the subtitles turned off drops their captions still being
    // recognised from the large log, so that none stays until its utterance ends.
    b.command("/set/data/route_switches", OPEN, |core, change: Option<RouteSwitchesChange>| {
        let reply = store_typed(
            core,
            keys::ROUTE_SWITCHES,
            UiErrorCode::ValidationConfigValueInvalid,
            change.map(|c| c.to_value()),
        );
        if !core.config().read(keys::ROUTE_SWITCHES).get("speaker_caption").on {
            core.discard_overlay_source_captions("speaker");
        }
        reply
    });
    b.get("/get/data/usage_presets", OPEN, keys::USAGE_PRESETS);
    // A change of the presets is made against the list the UI read (AR-07): a list another window
    // saved meanwhile is not overwritten.
    b.command("/set/data/usage_presets", OPEN, |core, write: UsagePresetsWrite| {
        store_usage_presets(core, keys::USAGE_PRESETS, UiErrorCode::ValidationConfigValueInvalid, write)
    });
    // Where the app is used (#1569): the usage presets' other axis.
    b.get("/get/data/usage_environment", OPEN, keys::USAGE_ENVIRONMENT);
    b.command("/set/data/usage_environment", OPEN, |core, env: Option<UsageEnvironmentInput>| {
        store_typed(core, keys::USAGE_ENVIRONMENT, UiErrorCode::ValidationConfigValueInvalid, env.map(|UsageEnvironmentInput(id)| json!(id)))
    });
    b.get("/get/data/catalog_layout", OPEN, keys::CATALOG_LAYOUT);
    b.command("/set/data/catalog_layout", OPEN, |core, layout: Option<CatalogLayoutInput>| {
        store_typed(core, keys::CATALOG_LAYOUT, UiErrorCode::ValidationConfigValueInvalid, layout.map(|CatalogLayoutInput(id)| json!(id)))
    });
    b.get("/get/data/theme", OPEN, keys::THEME);
    b.command("/set/data/theme", OPEN, |core, theme: Option<ThemeInput>| {
        store_typed(core, keys::THEME, UiErrorCode::ValidationConfigValueInvalid, theme.map(|t| t.to_value()))
    });
    // What the AI translation providers are asked besides the text (#392).
    b.get("/get/data/llm_translation_temperature", OPEN, keys::LLM_TRANSLATION_TEMPERATURE);
    b.command("/set/data/llm_translation_temperature", OPEN, |core, temp: Option<LlmTemperatureInput>| {
        store_typed(core, keys::LLM_TRANSLATION_TEMPERATURE, UiErrorCode::ValidationConfigValueInvalid, temp.map(|LlmTemperatureInput(t)| json!(t)))
    });
    b.get("/get/data/llm_translation_instructions", OPEN, keys::LLM_TRANSLATION_INSTRUCTIONS);
    b.command("/set/data/llm_translation_instructions", OPEN, |core, instructions: Option<LlmInstructionsInput>| {
        store_typed(core, keys::LLM_TRANSLATION_INSTRUCTIONS, UiErrorCode::ValidationConfigValueInvalid, instructions.map(|LlmInstructionsInput(t)| json!(t)))
    });
    b.get("/get/data/mic_avg_logprob", OPEN, keys::MIC_AVG_LOGPROB);
    b.command("/set/data/mic_avg_logprob", OPEN, |core, value: Measure| {
        set_threshold(core, keys::MIC_AVG_LOGPROB, "Mic average logprob must be finite and between -2 and 0", value)
    });
    b.get("/get/data/mic_no_speech_prob", OPEN, keys::MIC_NO_SPEECH_PROB);
    b.command("/set/data/mic_no_speech_prob", OPEN, |core, value: Measure| {
        set_threshold(core, keys::MIC_NO_SPEECH_PROB, "Mic no-speech probability must be finite and between 0 and 1", value)
    });
    b.vad_switch("mic_vad_filter", keys::MIC_ENABLE_VAD);
    b.get("/get/data/mic_word_filter", OPEN, keys::MIC_WORD_FILTER);
    // The filter is applied by the recognition, which reads the stored words when it starts.
    b.command("/set/data/mic_word_filter", OPEN, |core, words: Option<WordFilterList>| {
        // Python let anything but a list of words raise: 500.
        match words.and_then(|WordFilterList(words)| core.config().write(keys::MIC_WORD_FILTER, words).ok()) {
            Some(words) => ok(json!(words)),
            None => Reply::status(500, "Internal error"),
        }
    });
    // Read as each line is recognized (#1622).
    b.switch("mic_confirm_before_send", keys::MIC_CONFIRM_BEFORE_SEND, true);
    b.switch("mic_fast_translation", keys::MIC_FAST_TRANSLATION, true);

    b.get("/get/data/speaker_threshold", OPEN, keys::SPEAKER_THRESHOLD);
    b.command("/set/data/speaker_threshold", OPEN, |core, value: Int| {
        set_integer(core, keys::SPEAKER_THRESHOLD, UiErrorCode::ValidationSpeakerThreshold, value, |v, c| {
            v >= 0 && v <= c.config().read_json(keys::MAX_SPEAKER_THRESHOLD).as_i64().unwrap_or(0)
        })
    });
    b.switch("speaker_automatic_threshold", keys::SPEAKER_AUTOMATIC_THRESHOLD, true);
    b.get("/get/data/speaker_record_timeout", OPEN, keys::SPEAKER_RECORD_TIMEOUT);
    b.command("/set/data/speaker_record_timeout", OPEN, |core, value: Int| {
        set_integer(core, keys::SPEAKER_RECORD_TIMEOUT, UiErrorCode::ValidationSpeakerRecordTimeout, value, |v, c| {
            v >= 0 && v <= c.config().read_json(keys::SPEAKER_PHRASE_TIMEOUT).as_i64().unwrap_or(0)
        })
    });
    b.get("/get/data/speaker_phrase_timeout", OPEN, keys::SPEAKER_PHRASE_TIMEOUT);
    b.command("/set/data/speaker_phrase_timeout", OPEN, |core, value: Int| {
        set_integer(core, keys::SPEAKER_PHRASE_TIMEOUT, UiErrorCode::ValidationSpeakerPhraseTimeout, value, |v, c| {
            v >= 0 && v >= c.config().read_json(keys::SPEAKER_RECORD_TIMEOUT).as_i64().unwrap_or(0)
        })
    });
    b.get("/get/data/speaker_max_phrases", OPEN, keys::SPEAKER_MAX_PHRASES);
    b.command("/set/data/speaker_max_phrases", OPEN, |core, value: Int| {
        set_integer(core, keys::SPEAKER_MAX_PHRASES, UiErrorCode::ValidationSpeakerMaxPhrases, value, |v, _| v >= 0)
    });
    b.get("/get/data/speaker_avg_logprob", OPEN, keys::SPEAKER_AVG_LOGPROB);
    b.command("/set/data/speaker_avg_logprob", OPEN, |core, value: Measure| {
        set_threshold(core, keys::SPEAKER_AVG_LOGPROB, "Speaker average logprob must be finite and between -2 and 0", value)
    });
    b.get("/get/data/speaker_no_speech_prob", OPEN, keys::SPEAKER_NO_SPEECH_PROB);
    b.command("/set/data/speaker_no_speech_prob", OPEN, |core, value: Measure| {
        set_threshold(core, keys::SPEAKER_NO_SPEECH_PROB, "Speaker no-speech probability must be finite and between 0 and 1", value)
    });
    b.vad_switch("speaker_vad_filter", keys::SPEAKER_ENABLE_VAD);
    // Whether the VAD switches can be turned on: the speech.cpp server is set up for Silero VAD
    // (decision 13).
    b.with("/get/data/vad_available", OPEN, |core, _| ok(json!(core.vad_available())));

    // The notice of the move from the removed Whisper engine to speech.cpp
    // (`/get/data/local_asr_notice`, `/set/disable/local_asr_notice`) went in 0.6.0 (#288).

    // The virtual microphone guide (#321); finding the cables and the check are in `audio_devices`.
    b.get("/get/data/virtual_mic_notice", OPEN, keys::VIRTUAL_MIC_NOTICE_PENDING);
    b.with("/set/disable/virtual_mic_notice", OPEN, |core, _| {
        let _ = core.config().write(keys::VIRTUAL_MIC_NOTICE_PENDING, false);
        ok(core.config().read_json(keys::VIRTUAL_MIC_NOTICE_PENDING))
    });

    // The first-run setup (#557): whether it may still open by itself. It downloads nothing
    // without the user's consent in its own dialog.
    b.get("/get/data/first_run_setup", OPEN, keys::FIRST_RUN_SETUP_PENDING);
    b.with("/set/disable/first_run_setup", OPEN, |core, _| {
        let _ = core.config().write(keys::FIRST_RUN_SETUP_PENDING, false);
        ok(core.config().read_json(keys::FIRST_RUN_SETUP_PENDING))
    });
    // Whether it still opens by itself once, after the usage data notice (#1572): a new install
    // until the UI has opened it.
    b.get("/get/data/first_run_setup_auto_open", OPEN, keys::FIRST_RUN_SETUP_AUTO_OPEN);
    b.with("/set/disable/first_run_setup_auto_open", OPEN, |core, _| {
        let _ = core.config().write(keys::FIRST_RUN_SETUP_AUTO_OPEN, false);
        ok(core.config().read_json(keys::FIRST_RUN_SETUP_AUTO_OPEN))
    });

    // The subtitle logs in VR ([`super::overlay`])
    b.get("/get/data/overlay_small_log", OPEN, keys::OVERLAY_SMALL_LOG);
    b.get("/get/data/overlay_small_log_settings", OPEN, keys::OVERLAY_SMALL_LOG_SETTINGS);
    b.get("/get/data/overlay_large_log", OPEN, keys::OVERLAY_LARGE_LOG);
    b.get("/get/data/overlay_large_log_settings", OPEN, keys::OVERLAY_LARGE_LOG_SETTINGS);
    b.get("/get/data/vr_launcher", OPEN, keys::VR_LAUNCHER);

    // Captions over the desktop (drawn by the UI in its own window)
    b.switch("overlay_desktop", keys::OVERLAY_DESKTOP, true);
    b.get("/get/data/overlay_desktop_settings", OPEN, keys::OVERLAY_DESKTOP_SETTINGS);
    // Each of these objects has one writer in the core, its endpoint, whose requests run one at a
    // time. The UI sends the desktop captions' settings from two windows; each request gives the
    // fields it changes and null for the others, which keep their saved values (AR-07, RX-01).
    b.command("/set/data/overlay_desktop_settings", OPEN, |core, settings: Option<DesktopCaptions>| {
        store_object(core, keys::OVERLAY_DESKTOP_SETTINGS, settings)
    });
    b.get("/get/data/overlay_desktop_placement", OPEN, keys::OVERLAY_DESKTOP_PLACEMENT);
    b.command("/set/data/overlay_desktop_placement", OPEN, |core, placement: Option<DesktopPlacement>| {
        store_object(core, keys::OVERLAY_DESKTOP_PLACEMENT, placement)
    });
    b.get("/get/data/io_flow_overlay_settings", OPEN, keys::IO_FLOW_OVERLAY_SETTINGS);
    b.command("/set/data/io_flow_overlay_settings", OPEN, |core, flow: Option<IoFlowOverlay>| {
        store_object(core, keys::IO_FLOW_OVERLAY_SETTINGS, flow)
    });
    b.switch("overlay_show_only_translated_messages", keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES, true);

    // Others
    b.get("/get/data/send_message_format_parts", OPEN, keys::SEND_MESSAGE_FORMAT_PARTS);
    b.command("/set/data/send_message_format_parts", OPEN, |core, format: Option<MessageFormatInput>| {
        store_typed(
            core,
            keys::SEND_MESSAGE_FORMAT_PARTS,
            UiErrorCode::ValidationConfigValueInvalid,
            format.map(|f| f.to_value()),
        )
    });
    b.get("/get/data/received_message_format_parts", OPEN, keys::RECEIVED_MESSAGE_FORMAT_PARTS);
    b.command("/set/data/received_message_format_parts", OPEN, |core, format: Option<MessageFormatInput>| {
        store_typed(
            core,
            keys::RECEIVED_MESSAGE_FORMAT_PARTS,
            UiErrorCode::ValidationConfigValueInvalid,
            format.map(|f| f.to_value()),
        )
    });
    b.switch("auto_clear_message_box", keys::AUTO_CLEAR_MESSAGE_BOX, true);
    b.switch("send_only_translated_messages", keys::SEND_ONLY_TRANSLATED_MESSAGES, true);
    // The conversation log switch opens and closes the log file: `messages::add`.
    b.switch("check_software_updates", keys::CHECK_SOFTWARE_UPDATES, true);
    b.get("/get/data/vrc_mic_mute_sync", OPEN, keys::VRC_MIC_MUTE_SYNC);
    b.get("/get/data/send_message_to_vrc", OPEN, keys::SEND_MESSAGE_TO_VRC);
    b.switch("send_received_message_to_vrc", keys::SEND_RECEIVED_MESSAGE_TO_VRC, true);

    // WebSocket and OBS: the values (the servers are wired with the adapters)
    b.get("/get/data/websocket_host", OPEN, keys::WEBSOCKET_HOST);
    b.get("/get/data/websocket_port", OPEN, keys::WEBSOCKET_PORT);
    b.get("/get/data/websocket_auth_token", OPEN, keys::WEBSOCKET_AUTH_TOKEN);
    b.with("/get/data/websocket_tls", OPEN, |core, _| {
        ok(json!({ "cert_file": core.config().read_json(keys::WEBSOCKET_TLS_CERT_FILE), "key_file": core.config().read_json(keys::WEBSOCKET_TLS_KEY_FILE) }))
    });
    b.get("/get/data/websocket_server", OPEN, keys::WEBSOCKET_SERVER);
    // The names the user gave the voices, in the WebSocket messages (#1035; off by default).
    b.switch("obs_chat", keys::OBS_CHAT, true);
    b.switch("obs_speaker", keys::OBS_SPEAKER, true);
    b.switch("obs_ocr", keys::OBS_OCR, true);
    b.switch("obs_names", keys::OBS_NAMES, true);
    b.get("/get/data/obs_text_file", OPEN, keys::OBS_TEXT_FILE);
    b.with("/set/enable/obs_text_file", WAIT, |core, _| core.set_obs_text(true));
    b.with("/set/disable/obs_text_file", WAIT, |core, _| core.set_obs_text(false));
    b.switch("websocket_speaker_names", keys::WEBSOCKET_SPEAKER_NAMES, true);
    b.get("/get/data/obs_browser_source", OPEN, keys::OBS_BROWSER_SOURCE);
    for (name, key) in [
        ("port", keys::OBS_BROWSER_SOURCE_PORT.as_json()),
        ("max_messages", keys::OBS_BROWSER_SOURCE_MAX_MESSAGES.as_json()),
        ("display_duration", keys::OBS_BROWSER_SOURCE_DISPLAY_DURATION.as_json()),
        ("fadeout_duration", keys::OBS_BROWSER_SOURCE_FADEOUT_DURATION.as_json()),
        ("font_size", keys::OBS_BROWSER_SOURCE_FONT_SIZE.as_json()),
        ("font_color", keys::OBS_BROWSER_SOURCE_FONT_COLOR.as_json()),
        ("font_outline_thickness", keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS.as_json()),
        ("font_outline_color", keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR.as_json()),
    ] {
        b.get(&format!("/get/data/obs_browser_source_{name}"), OPEN, key);
    }

    // Clipboard
    b.switch("clipboard", keys::ENABLE_CLIPBOARD, true);

    // OCR settings (the capture is wired with the OCR runtime)
    b.get("/get/data/selectable_ocr_source_languages", OPEN, keys::SELECTABLE_OCR_SOURCE_LANGUAGE_LIST);
    b.get("/get/data/ocr_source_language", OPEN, keys::OCR_SOURCE_LANGUAGE);
    b.get("/get/data/ocr_window_title", OPEN, keys::OCR_WINDOW_TITLE);
    b.get("/get/data/ocr_poll_interval_ms", OPEN, keys::OCR_POLL_INTERVAL_MS);
    b.get("/get/data/ocr_min_confidence", OPEN, keys::OCR_MIN_CONFIDENCE);
    b.get("/get/data/ocr_bubble_min_text_length", OPEN, keys::OCR_BUBBLE_MIN_TEXT_LENGTH);
    b.get("/get/data/ocr_capture_region", OPEN, keys::OCR_CAPTURE_REGION);
    b.get("/get/data/ocr_vr_capture_region", OPEN, keys::OCR_VR_CAPTURE_REGION);
    b.get("/get/data/ocr_chatbox_filter", OPEN, keys::OCR_CHATBOX_FILTER);
    b.get("/get/data/ocr_use_chatbox_detector", OPEN, keys::OCR_USE_CHATBOX_DETECTOR);
    b.get("/get/data/ocr_portal_restore_token", OPEN, keys::OCR_PORTAL_RESTORE_TOKEN);
    b.command("/set/data/ocr_portal_restore_token", OPEN, |core, token: Option<OcrPortalRestoreTokenInput>| {
        store_typed(core, keys::OCR_PORTAL_RESTORE_TOKEN, UiErrorCode::ValidationConfigValueInvalid, token.map(|OcrPortalRestoreTokenInput(t)| json!(t)))
    });

    // Advanced settings
    b.get("/get/data/osc_ip_address", OPEN, keys::OSC_IP_ADDRESS);
    b.get("/get/data/osc_port", OPEN, keys::OSC_PORT);
    // Turned on and off with the OSC link (`adapters::osc`, #559).
    b.get("/get/data/osc_query", OPEN, keys::OSC_QUERY);
    b.switch("notification_vrc_sfx", keys::NOTIFICATION_VRC_SFX, true);

    // Each wired area adds its endpoints here, in its own module. The settings window, opened after
    // the start-up, reads what the start-up told the main window through the core's snapshot
    // (`ui_snapshot`, `Backend::ui_snapshot`, #1352), not through an endpoint.
    for add in AREAS {
        add(&mut b);
    }
    b.routes
}

/// The areas wired to their crates, each with an `add(&mut Builder)`.
const AREAS: &[fn(&mut Builder<'_>)] = &[
    super::speech::add,
    super::telemetry::add,
    super::downloads::add,
    super::adapters::add,
    super::credentials::add,
    super::talk_ai::add,
    super::ocr::add,
    super::overlay::add,
    super::steamvr::add,
    super::speakers::add,
    super::files::add,
    super::gpu_check::add,
    super::translation::add,
    super::translation_catalog::add,
    super::transcription_catalog::add,
    super::messages::add,
    super::saved_phrases::add,
    super::audio_devices::add,
    super::updates::add,
    super::transcription::add,
    super::voice::add,
    super::gpu_memory::add,
    super::resource_usage::add,
    super::resource_forecast::add,
    super::readiness::add,
];

impl Core {
    pub(crate) fn disable_translation(&self) -> Reply {
        self.cancel_translated_mic_voice();
        let _ = self.config().write(keys::ENABLE_TRANSLATION, false);
        self.refresh_local_speech();
        ok(self.config().read_json(keys::ENABLE_TRANSLATION))
    }

    /// Stamps a typed [`CoreCommand`] before it waits in the dispatcher queue (realtime
    /// generations, mute-sync loss count, and direct-voice generation).
    pub fn stamp_command(&self, command: &mut CoreCommand) {
        use crate::protocol::input::RealtimeGeneration;
        use astarot_audio_routing::selection::Source;
        match command {
            CoreCommand::DisableTranscriptionSend(_) => self.stamp_realtime_disable(Source::Mic),
            CoreCommand::DisableTranscriptionReceive(_) => self.stamp_realtime_disable(Source::Speaker),
            CoreCommand::EnableTranscriptionSend(on) => {
                on.generation = RealtimeGeneration::At(self.realtime_generation(Source::Mic));
                on.mute_sync_losses = Some(self.transcription.mute_sync_losses());
            }
            CoreCommand::EnableTranscriptionReceive(on) => {
                on.generation = RealtimeGeneration::At(self.realtime_generation(Source::Speaker));
            }
            CoreCommand::StartRealtimeAsr(start) => {
                start.generation = RealtimeGeneration::At(self.realtime_generation(start.source));
            }
            CoreCommand::StartDirectVoice(start) => {
                if let Some(generation) = self.direct_voice_generation() {
                    start.generation = generation;
                }
            }
            CoreCommand::SendMessageBox(
                crate::protocol::input::SendMessageBoxRequest::Text { voice_generation, .. }
                | crate::protocol::input::SendMessageBoxRequest::AvatarPhrase { voice_generation, .. },
            ) => {
                if let Some(generation) = self.voice_bus_generation() {
                    *voice_generation = Some(generation);
                }
            }
            CoreCommand::PlaySavedPhrasesAudio(Some(request)) => {
                if let Some(generation) = self.voice_bus_generation() {
                    request.voice_generation = Some(generation);
                }
            }
            _ => {}
        }
    }

    /// Executes a typed [`CoreCommand`] directly against the controller methods without going
    /// through JSON request decoding.
    pub fn execute_command(self: &Arc<Self>, command: &CoreCommand) -> Reply {
        use astarot_audio_routing::selection::Source;
        use astarot_vr_overlay::engine::Surface;
        let with_adapters = |f: &dyn Fn(&Arc<super::adapters::Adapters>) -> Reply| match self.adapters() {
            Some(adapters) => f(adapters),
            None => Reply::status(500, "Internal error"),
        };
        match command {
            CoreCommand::EnableTranslation => self.enable_translation(),
            CoreCommand::DisableTranslation => self.disable_translation(),
            CoreCommand::EnableTranscriptionSend(on) => self.set_enable_transcription(Source::Mic, *on),
            CoreCommand::DisableTranscriptionSend(off) => self.set_disable_transcription(Source::Mic, *off),
            CoreCommand::EnableTranscriptionReceive(on) => self.set_enable_transcription(Source::Speaker, *on),
            CoreCommand::DisableTranscriptionReceive(off) => self.set_disable_transcription(Source::Speaker, *off),
            CoreCommand::EnableOcrCapture => self.enable_ocr_capture(),
            CoreCommand::DisableOcrCapture => self.disable_ocr_capture(),
            CoreCommand::EnableTts(on) => self.enable_tts_command(*on),
            CoreCommand::StartDirectVoice(start) => self.start_direct_voice_command(start.clone()),
            CoreCommand::StartRealtimeAsr(start) => self.start_realtime(Some(*start)),
            CoreCommand::DisableTalkAi => {
                self.stop_talk_ai();
                ok(self.talk_ai_status())
            }
            CoreCommand::SetSwitch { switch, enabled } => self.execute_switch(*switch, *enabled),
            CoreCommand::SetCredential { provider, key } => {
                let raw = key.0.as_deref().unwrap_or("");
                match provider {
                    CredentialProvider::GroqWhisper
                    | CredentialProvider::OpenAiWhisper
                    | CredentialProvider::CustomWhisper
                    | CredentialProvider::Deepgram => {
                        self.set_transcription_credential_command(*provider, raw)
                    }
                    _ => self.set_translation_credential_command(*provider, raw),
                }
            }
            CoreCommand::SetCredentialWithUrl { provider, input } => match provider {
                CredentialProvider::OpenAiCompatible => self.set_compatible_key_and_url(input.clone()),
                CredentialProvider::CustomWhisper => self.set_custom_whisper_key_and_url_command(input.clone()),
                _ => Reply::status(404, "Not found"),
            },
            CoreCommand::DeleteCredential(provider) => self.delete_credential_command(*provider),
            CoreCommand::GetRemoteSecretStatus(target) => self.remote_secret_status_command(*target),
            CoreCommand::SetRemoteSecret { target, request } => match target {
                RemoteSecretTarget::RealtimeAsr => self.set_realtime_auth_key(request.clone()),
                RemoteSecretTarget::TtsJapanese => self.set_tts_auth_key_command("japanese", request.clone()),
                RemoteSecretTarget::TtsMultilingual => self.set_tts_auth_key_command("multilingual", request.clone()),
            },
            CoreCommand::DeleteRemoteSecret(target) => match target {
                RemoteSecretTarget::RealtimeAsr => self.delete_realtime_auth_key(),
                RemoteSecretTarget::TtsJapanese => self.set_tts_auth_key_command(
                    "japanese",
                    Ok(crate::protocol::input::SpeechRemoteAuthKey::KeyOnly(None)),
                ),
                RemoteSecretTarget::TtsMultilingual => self.set_tts_auth_key_command(
                    "multilingual",
                    Ok(crate::protocol::input::SpeechRemoteAuthKey::KeyOnly(None)),
                ),
            },
            CoreCommand::SetVoiceSettings(change) => self.set_voice_settings_command(change.clone()),
            CoreCommand::SetSelectedMicDeviceId(id) => {
                self.audio_devices().set_device_by_id(Source::Mic, id.clone())
            }
            CoreCommand::SetSelectedMicDevice(name) => {
                self.audio_devices().set_device_by_name(Source::Mic, name.clone())
            }
            CoreCommand::SetSelectedSpeakerDeviceId(id) => {
                self.audio_devices().set_device_by_id(Source::Speaker, id.clone())
            }
            CoreCommand::SetSelectedMicHost(host) => self.audio_devices().set_mic_host(host.clone()),
            CoreCommand::SetMicThreshold(value) => set_integer(
                self,
                keys::MIC_THRESHOLD,
                UiErrorCode::ValidationMicThreshold,
                *value,
                |v, c| v >= 0 && v <= c.config().read_json(keys::MAX_MIC_THRESHOLD).as_i64().unwrap_or(0),
            ),
            CoreCommand::SetSpeakerThreshold(value) => set_integer(
                self,
                keys::SPEAKER_THRESHOLD,
                UiErrorCode::ValidationSpeakerThreshold,
                *value,
                |v, c| v >= 0 && v <= c.config().read_json(keys::MAX_SPEAKER_THRESHOLD).as_i64().unwrap_or(0),
            ),
            CoreCommand::SetRealtimeAsrSettings(settings) => self.set_realtime_settings(settings.clone()),
            CoreCommand::SendMessageBox(request) => self.send_message_box(request.clone()),
            CoreCommand::RunVirtualMicTest(request) => {
                self.audio_devices().virtual_mic_test(request.clone())
            }
            CoreCommand::SetTheme(theme) => store_typed(
                self,
                keys::THEME,
                UiErrorCode::ValidationConfigValueInvalid,
                theme.as_ref().map(|t| t.to_value()),
            ),
            CoreCommand::SetUiLanguage(lang) => store_typed(
                self,
                keys::UI_LANGUAGE,
                UiErrorCode::ValidationConfigValueInvalid,
                lang.as_ref().map(|UiLanguageInput(code)| json!(code)),
            ),
            CoreCommand::SetUiScaling(value) => {
                set_integer_or_message(self, keys::UI_SCALING, "UI scaling must be a number", *value)
            }
            CoreCommand::SetSendMessageButtonType(button) => store_typed(
                self,
                keys::SEND_MESSAGE_BUTTON_TYPE,
                UiErrorCode::ValidationConfigValueInvalid,
                button.as_ref().map(|SendMessageButtonTypeInput(kind)| json!(kind)),
            ),
            CoreCommand::SetOverlayFontFamily(family) => self.set_overlay_font_family(family.clone()),
            CoreCommand::SendTextOverlay(sample) => self.send_text_overlay(sample.clone()),
            CoreCommand::SetOverlayLogSettings { kind, settings } => match kind {
                OverlayLogKind::Small => {
                    self.set_log_settings(keys::OVERLAY_SMALL_LOG_SETTINGS, Surface::Small, settings.clone())
                }
                OverlayLogKind::Large => {
                    self.set_log_settings(keys::OVERLAY_LARGE_LOG_SETTINGS, Surface::Large, settings.clone())
                }
            },
            CoreCommand::SetOverlayDesktopSettings(settings) => {
                store_object(self, keys::OVERLAY_DESKTOP_SETTINGS, settings.clone())
            }
            CoreCommand::SetOcrWindowTitle(title) => self.set_ocr_window_title(title.clone()),
            CoreCommand::SetOcrSourceLanguage(lang) => self.set_ocr_source_language_command(lang.clone()),
            CoreCommand::SetOcrCaptureRegion(region) => self.set_ocr_capture_region(false, region.clone()),
            CoreCommand::SetOcrVrCaptureRegion(region) => self.set_ocr_capture_region(true, region.clone()),
            CoreCommand::SetOcrPollIntervalMs(ms) => self.set_ocr_poll_interval_ms(ms.clone()),
            CoreCommand::SetOcrMinConfidence(conf) => self.set_ocr_min_confidence(conf.clone()),
            CoreCommand::SetOcrBubbleMinTextLength(len) => self.set_ocr_bubble_min_text_length(len.clone()),
            CoreCommand::SetHotkeys(change) => store_typed(
                self,
                keys::HOTKEYS,
                UiErrorCode::ValidationConfigValueInvalid,
                change.as_ref().map(|c| c.to_value()),
            ),
            CoreCommand::SetHotkeysExtra(change) => store_typed(
                self,
                keys::HOTKEYS_EXTRA,
                UiErrorCode::ValidationConfigValueInvalid,
                change.as_ref().map(|c| c.to_value()),
            ),
            CoreCommand::SetReleaseChannel(Text(channel)) => {
                let channel = json!(channel);
                let config = self.config();
                let before = config.read_json(keys::SELECTED_RELEASE_CHANNEL);
                match config.set_many(&[
                    (keys::SELECTED_RELEASE_CHANNEL.name(), channel),
                    (keys::RELEASE_CHANNEL_CHOSEN.name(), json!(true)),
                ]) {
                    Ok(()) => {
                        let now = config.read_json(keys::SELECTED_RELEASE_CHANNEL);
                        if now != before {
                            self.release_channel_set();
                        }
                        ok(now)
                    }
                    Err(_) => super::error(
                        UiErrorCode::ValidationConfigValueInvalid,
                        config.read_json(keys::SELECTED_RELEASE_CHANNEL),
                    ),
                }
            }
            CoreCommand::SetAvatarParameters(change) => store_typed(
                self,
                keys::AVATAR_PARAMETERS,
                UiErrorCode::ValidationConfigValueInvalid,
                change.as_ref().map(|c| c.to_value()),
            ),
            CoreCommand::SetExperimentalFeatures(change) => {
                let current = self.config().read(keys::EXPERIMENTAL_FEATURES);
                let changing = change
                    .as_ref()
                    .and_then(ExperimentalFeaturesChange::own_voice)
                    .is_some_and(|next| next != current.is_on("own_voice"));
                let pause = changing.then(|| self.microphone.pause_recognition());
                if changing {
                    self.stop_for_own_voice_change();
                }
                let reply = store_typed(
                    self,
                    keys::EXPERIMENTAL_FEATURES,
                    UiErrorCode::ValidationConfigValueInvalid,
                    change.as_ref().map(|c| c.to_value()),
                );
                if current.is_on("sound_events")
                    != self.config().read(keys::EXPERIMENTAL_FEATURES).is_on("sound_events")
                {
                    self.transcription().revoke_sounds();
                }
                drop(pause);
                if self.config().read(keys::EXPERIMENTAL_FEATURES).talk_ai_enabled() {
                    self.stop_talk_proxy_unless_enabled();
                    self.stop_talk_ai_codex_unless_enabled();
                } else {
                    self.stop_talk_ai();
                }
                self.sync_external_cli_availability();
                reply
            }
            CoreCommand::SetWebSocketTls(files) => with_adapters(&|a| a.set_websocket_tls(files.clone())),
            CoreCommand::SetWebSocketHost(host) => with_adapters(&|a| a.set_websocket_host(host.clone())),
            CoreCommand::SetWebSocketPort(port) => with_adapters(&|a| a.set_websocket_port(*port)),
            CoreCommand::SetObsBrowserSourcePort(port) => with_adapters(&|a| a.set_obs_port(*port)),
            CoreCommand::SetObsNumeric { field, value } => {
                with_adapters(&|a| a.set_obs_numeric_field(*field, value.clone()))
            }
            CoreCommand::SetObsColor { field, color } => {
                with_adapters(&|a| a.set_obs_color_field(*field, color))
            }
            CoreCommand::RegenerateWebSocketAuthToken => with_adapters(&|a| a.regenerate_token()),
            CoreCommand::SetTelemetryNotice(answer) => self.set_telemetry_notice(answer.clone()),
            CoreCommand::StartGpuCheck => self.start_gpu_check_reply(),
            CoreCommand::StopGpuCheck => self.stop_gpu_check_reply(),
            CoreCommand::SetMessageFormatParts { kind, format } => {
                let key = match kind {
                    MessageFormatKind::Send => keys::SEND_MESSAGE_FORMAT_PARTS,
                    MessageFormatKind::Received => keys::RECEIVED_MESSAGE_FORMAT_PARTS,
                };
                store_typed(
                    self,
                    key,
                    UiErrorCode::ValidationConfigValueInvalid,
                    format.as_ref().map(|f| f.to_value()),
                )
            }
            CoreCommand::SetSpeakerNames(request) => super::speakers::set_names(self, request.clone()),
            CoreCommand::SetChatgptPlanConsent(consent) => self.set_chatgpt_plan_consent(*consent),
            CoreCommand::SetChatgptPlanModel(model) => self.set_chatgpt_plan_model(model.clone()),
            CoreCommand::ChatgptPlanSignIn => self.chatgpt_plan_sign_in(),
            CoreCommand::ChatgptPlanSignOut => self.chatgpt_plan_sign_out(),
            CoreCommand::SetExternalCliTranslation(request) => {
                self.set_external_cli_translation(request.clone())
            }
            CoreCommand::TestExternalCliTranslation => self.test_external_cli_translation(),
            CoreCommand::SetCtranslate2WeightType(choice) => self.set_weight_type(choice.clone()),
            CoreCommand::SetLlmTranslationTemperature(temp) => store_typed(
                self,
                keys::LLM_TRANSLATION_TEMPERATURE,
                UiErrorCode::ValidationConfigValueInvalid,
                temp.as_ref().map(|LlmTemperatureInput(t)| json!(t)),
            ),
            CoreCommand::SetPapagoClientId(id) => self.set_papago_client_id(id.clone()),
            CoreCommand::CheckProviderConnection(target) => self.check_provider_connection(*target),
            CoreCommand::SetProviderUrl { target, url } => match target {
                ProviderUrlTarget::LmStudio => self.set_local_server_url(LocalServer::LmStudio, url.clone()),
                ProviderUrlTarget::Ollama => self.set_local_server_url(LocalServer::Ollama, url.clone()),
                ProviderUrlTarget::OpenAiCompatible => self.set_openai_compatible_url(url.clone()),
                ProviderUrlTarget::CustomWhisper => self.set_custom_whisper_url(url.clone()),
            },
            CoreCommand::SetProviderModel { target, model } => match target {
                ProviderModelTarget::GroqWhisper => set_transcription_model(
                    self,
                    keys::SELECTABLE_GROQ_WHISPER_MODEL_LIST,
                    keys::SELECTED_GROQ_WHISPER_MODEL,
                    model.clone(),
                ),
                ProviderModelTarget::OpenAiWhisper => set_transcription_model(
                    self,
                    keys::SELECTABLE_OPENAI_WHISPER_MODEL_LIST,
                    keys::SELECTED_OPENAI_WHISPER_MODEL,
                    model.clone(),
                ),
                ProviderModelTarget::CustomWhisper => set_transcription_model(
                    self,
                    keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST,
                    keys::SELECTED_CUSTOM_WHISPER_MODEL,
                    model.clone(),
                ),
                ProviderModelTarget::Deepgram => set_transcription_model(
                    self,
                    keys::SELECTABLE_DEEPGRAM_MODEL_LIST,
                    keys::SELECTED_DEEPGRAM_MODEL,
                    model.clone(),
                ),
                other => self.set_translation_provider_model(*other, model.clone()),
            },
            CoreCommand::SetSelectedTabNo(tab) => languages::set_tab(self, *tab),
            CoreCommand::SetSelectedYourLanguages(own) => {
                languages::set_languages(self, keys::SELECTED_YOUR_LANGUAGES, own.clone())
            }
            CoreCommand::SetSelectedTargetLanguages(targets) => {
                languages::set_languages(self, keys::SELECTED_TARGET_LANGUAGES, targets.clone())
            }
            CoreCommand::SetSelectedTranslationEngines(engines) => {
                languages::set_engines(self, engines.clone())
            }
            CoreCommand::SwapYourLanguageAndTargetLanguage => languages::swap_languages(self),
            CoreCommand::SetSpeechServerSettings(change) => {
                super::speech::set_settings(self, change.clone())
            }
            CoreCommand::SetSelectedTranscriptionEngine(Text(engine)) => {
                let listed = self.config().read_json(keys::SELECTABLE_TRANSCRIPTION_ENGINE_LIST);
                if !listed.as_array().is_some_and(|engines| engines.contains(&json!(engine))) {
                    return super::error(
                        UiErrorCode::ValidationConfigValueInvalid,
                        self.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE),
                    );
                }
                if !self.ensure_transcription_engine(engine) {
                    return ok(self.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE));
                }
                self.update_transcription_engine(Some(json!(engine)));
                ok(self.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE))
            }
            CoreCommand::SetWhisperThreshold { field, value } => match field {
                WhisperThresholdField::MicAvgLogprob => set_threshold(
                    self,
                    keys::MIC_AVG_LOGPROB,
                    "Mic average logprob must be finite and between -2 and 0",
                    *value,
                ),
                WhisperThresholdField::MicNoSpeechProb => set_threshold(
                    self,
                    keys::MIC_NO_SPEECH_PROB,
                    "Mic no-speech probability must be finite and between 0 and 1",
                    *value,
                ),
                WhisperThresholdField::SpeakerAvgLogprob => set_threshold(
                    self,
                    keys::SPEAKER_AVG_LOGPROB,
                    "Speaker average logprob must be finite and between -2 and 0",
                    *value,
                ),
                WhisperThresholdField::SpeakerNoSpeechProb => set_threshold(
                    self,
                    keys::SPEAKER_NO_SPEECH_PROB,
                    "Speaker no-speech probability must be finite and between 0 and 1",
                    *value,
                ),
            },
            CoreCommand::SetMicWordFilter(words) => match words
                .as_ref()
                .and_then(|WordFilterList(words)| self.config().write(keys::MIC_WORD_FILTER, words.clone()).ok())
            {
                Some(words) => ok(json!(words)),
                None => Reply::status(500, "Internal error"),
            },
            CoreCommand::SetTranscriptionCount { field, value } => match field {
                TranscriptionCountField::MicRecordTimeout => set_integer(
                    self,
                    keys::MIC_RECORD_TIMEOUT,
                    UiErrorCode::ValidationMicRecordTimeout,
                    *value,
                    |v, c| v >= 0 && v <= c.config().read_json(keys::MIC_PHRASE_TIMEOUT).as_i64().unwrap_or(0),
                ),
                TranscriptionCountField::MicPhraseTimeout => set_integer(
                    self,
                    keys::MIC_PHRASE_TIMEOUT,
                    UiErrorCode::ValidationMicPhraseTimeout,
                    *value,
                    |v, c| v >= 0 && v >= c.config().read_json(keys::MIC_RECORD_TIMEOUT).as_i64().unwrap_or(0),
                ),
                TranscriptionCountField::MicMaxPhrases => set_integer(
                    self,
                    keys::MIC_MAX_PHRASES,
                    UiErrorCode::ValidationMicMaxPhrases,
                    *value,
                    |v, _| v >= 0,
                ),
                TranscriptionCountField::SpeakerRecordTimeout => set_integer(
                    self,
                    keys::SPEAKER_RECORD_TIMEOUT,
                    UiErrorCode::ValidationSpeakerRecordTimeout,
                    *value,
                    |v, c| v >= 0 && v <= c.config().read_json(keys::SPEAKER_PHRASE_TIMEOUT).as_i64().unwrap_or(0),
                ),
                TranscriptionCountField::SpeakerPhraseTimeout => set_integer(
                    self,
                    keys::SPEAKER_PHRASE_TIMEOUT,
                    UiErrorCode::ValidationSpeakerPhraseTimeout,
                    *value,
                    |v, c| v >= 0 && v >= c.config().read_json(keys::SPEAKER_RECORD_TIMEOUT).as_i64().unwrap_or(0),
                ),
                TranscriptionCountField::SpeakerMaxPhrases => set_integer(
                    self,
                    keys::SPEAKER_MAX_PHRASES,
                    UiErrorCode::ValidationSpeakerMaxPhrases,
                    *value,
                    |v, _| v >= 0,
                ),
            },
            CoreCommand::FetchVocabulary(request) => self.fetch_vocabulary(request.clone()),
            CoreCommand::SetDirectVoiceSettings(settings) => {
                self.set_direct_voice_settings_reply(settings.clone())
            }
            CoreCommand::RefreshModelDownloadHardware(request) => {
                self.refresh_model_download_hardware_reply(*request)
            }
            CoreCommand::StartModelDownload(request) => self.start_model_download_reply(request.clone()),
            CoreCommand::CheckModelDownload(request) => self.check_model_download_reply(request.clone()),
            CoreCommand::CancelModelDownload(request) => self.cancel_model_download_reply(request.clone()),
            CoreCommand::ApplyModelDownload(request) => self.apply_model_download_reply(request.clone()),
            CoreCommand::StartVcRuntimeSetup(request) => self.start_vc_runtime_setup_reply(request.clone()),
            CoreCommand::CancelVcRuntimeSetup(cancel) => self.cancel_vc_runtime_setup_reply(cancel.clone()),
            CoreCommand::RegisterUserModel(request) => self.register_user_model_reply(request.clone()),
            CoreCommand::RemoveUserModel(request) => self.remove_user_model_reply(request.clone()),
            CoreCommand::ApplyUserModel(request) => self.apply_user_model_reply(request.clone()),
            CoreCommand::SetSavedPhrases(change) => store_typed(
                self,
                keys::SAVED_PHRASES,
                UiErrorCode::ValidationConfigValueInvalid,
                change.as_ref().map(|c| c.to_value()),
            ),
            CoreCommand::RecordSavedPhrasesAudio(request) => self.record_saved_phrase_audio(*request),
            CoreCommand::ImportSavedPhrasesAudio(request) => {
                self.import_saved_phrase_audio(request.clone())
            }
            CoreCommand::RemoveSavedPhrasesAudio(request) => self.remove_saved_phrase_audio(*request),
            CoreCommand::PlaySavedPhrasesAudio(request) => self.play_saved_phrase_audio(*request),
            CoreCommand::TypingMessageBox => with_adapters(&|a| a.typing()),
            CoreCommand::StopTypingMessageBox => with_adapters(&|a| a.stop_typing()),
            CoreCommand::OpenFilepathLogs => self.open_folder_reply(&self.conversation_log_directory()),
            CoreCommand::OpenFilepathConfigFile => {
                self.open_folder_reply(&self.config().environment().state_dir)
            }
            CoreCommand::SetOscIpAddress(input) => {
                with_adapters(&|a| a.set_osc_ip_address(input.clone()))
            }
            CoreCommand::SetOscPort(port) => with_adapters(&|a| a.set_osc_port(*port)),
            CoreCommand::SetPathLogs(dir) => self.set_log_directory(dir.clone()),
            CoreCommand::SetResourceBudgetDeductionGib(value) => set_integer(
                self,
                keys::RESOURCE_BUDGET_DEDUCTION_GIB,
                UiErrorCode::ValidationConfigValueInvalid,
                *value,
                |v, _| (0..=crate::config::schema::MAX_BUDGET_DEDUCTION_GIB).contains(&v),
            ),
            CoreCommand::SetRvcBlockMs(value) => {
                let reply = set_integer(
                    self,
                    keys::RVC_BLOCK_MS,
                    UiErrorCode::ValidationRvcBlockMs,
                    *value,
                    |v, _| u32::try_from(v).is_ok_and(crate::config::schema::is_valid_rvc_block),
                );
                let automatic = json!(astarot_voice_conversion::worker::AUTO_BLOCK_MS);
                if value.0 == Some(0) && self.config().read_json(keys::RVC_BLOCK_MS) == automatic {
                    let runtimes = self
                        .config()
                        .environment()
                        .state_dir
                        .join(crate::shipped_libraries::RUNTIMES_FOLDER);
                    let _ = astarot_voice_conversion::worker::ask_block_timing(&runtimes);
                }
                reply
            }
            CoreCommand::SetTtsOutputVolume(value) => set_integer(
                self,
                keys::TTS_OUTPUT_VOLUME,
                UiErrorCode::ValidationConfigValueInvalid,
                *value,
                |v, _| u16::try_from(v).is_ok_and(|v| crate::config::schema::OUTPUT_VOLUMES.contains(&v)),
            ),
            CoreCommand::SwapTranslationLanguages(expected) => {
                languages::language_hotkey(self, false, expected.clone())
            }
            CoreCommand::NextLanguagePreset(expected) => {
                languages::language_hotkey(self, true, expected.clone())
            }
            CoreCommand::TriggerScreenRegionCaptureOnce { node_id } => {
                self.trigger_screen_region_capture_once(node_id.as_deref())
            }
            CoreCommand::EnableTalkAi(request) => self.enable_talk_ai_reply(request.clone()),
            CoreCommand::EnableTalkAiAudio(request) => self.enable_talk_ai_audio_reply(request.clone()),
            CoreCommand::EnableTalkAiScreen(request) => {
                self.enable_talk_ai_screen_reply(request.clone())
            }
            CoreCommand::DisableTalkAiScreen(session_id) => {
                self.disable_talk_ai_screen_reply(*session_id)
            }
            CoreCommand::CaptureTalkAiScreenOnce(request) => {
                self.capture_talk_ai_screen_once_reply(request.clone())
            }
            CoreCommand::CheckTalkAiLocalServer => self.check_talk_ai_local_server_reply(),
            CoreCommand::InterruptTalkAi(session_id) => self.interrupt_talk_ai_reply(*session_id),
            CoreCommand::EndTalkAiTurn(session_id) => self.end_talk_ai_turn_reply(*session_id),
            CoreCommand::SetTalkAiProvider(provider) => self.set_talk_ai_provider_reply(*provider),
            CoreCommand::SetTalkAiLocalUrl(url) => self.set_talk_ai_local_url_reply(url.clone()),
            CoreCommand::SetTalkAiGeminiModel(model) => {
                self.set_talk_ai_gemini_model_reply(model.clone())
            }
            CoreCommand::SetTalkAiVoice(voice) => self.set_talk_ai_voice_reply(voice.clone()),
            CoreCommand::SetTalkAiInstructions(text) => {
                self.set_talk_ai_instructions_reply(text.clone())
            }
            CoreCommand::SetTalkAiAuthKey { slot, input } => {
                self.set_talk_ai_auth_key_reply(*slot, input.clone())
            }
            CoreCommand::SetTalkAiScreenIntervalMs(ms) => {
                self.set_talk_ai_screen_interval_ms_reply(*ms)
            }
            CoreCommand::SetTalkAiScreenLongEdge(edge) => {
                self.set_talk_ai_screen_long_edge_reply(*edge)
            }
            CoreCommand::SetTalkAiScreenDetail(detail) => {
                self.set_talk_ai_screen_detail_reply(*detail)
            }
            CoreCommand::SetTalkAiAvatarModel(model) => {
                self.set_talk_ai_avatar_model_reply(model.clone())
            }
            CoreCommand::SetTalkAiAvatarCorner(corner) => {
                self.set_talk_ai_avatar_corner_reply(*corner)
            }
            CoreCommand::SetTalkAiAvatarSize(size) => self.set_talk_ai_avatar_size_reply(*size),
            CoreCommand::SendTalkAiTurn(request) => self.send_talk_ai_turn_reply(request.clone()),
            CoreCommand::SetTalkAiCodexConsent(consent) => super::talk_ai::codex::set_consent(self, *consent),
            CoreCommand::SetTalkAiCodexWorkingDir(dir) => super::talk_ai::codex::set_working_dir(self, dir.clone()),
            CoreCommand::SetTalkAiChatgptPlanConsent(consent) => {
                self.set_talk_ai_chatgpt_plan_consent_reply(*consent)
            }
            CoreCommand::SetTalkAiChatgptPlanModel(model) => {
                self.set_talk_ai_chatgpt_plan_model_reply(model.clone())
            }
            CoreCommand::TalkAiChatgptPlanSignIn => self.talk_ai_chatgpt_plan_sign_in_reply(),
            CoreCommand::TalkAiChatgptPlanSignOut => self.talk_ai_chatgpt_plan_sign_out_reply(),
            CoreCommand::TalkAiChatgptPlanResetLimit => {
                self.talk_ai_chatgpt_plan_reset_limit_reply()
            }
            CoreCommand::EnableTalkAiProxy(request) => {
                self.enable_talk_ai_proxy_reply(request.clone())
            }
            CoreCommand::DisableTalkAiProxy => self.disable_talk_ai_proxy_reply(),
            CoreCommand::StopTalkAiProxyAnswer(session_id) => {
                self.stop_talk_ai_proxy_answer_reply(*session_id)
            }
            CoreCommand::ResumeTalkAiProxy(session_id) => {
                self.resume_talk_ai_proxy_reply(*session_id)
            }
            CoreCommand::ClearTalkAiProxyTranscript => self.clear_talk_ai_proxy_transcript_reply(),
            CoreCommand::SetTalkAiProxyNames(names) => {
                self.set_talk_ai_proxy_names_reply(names.clone())
            }
            CoreCommand::SetTalkAiProxyOptions(options) => {
                self.set_talk_ai_proxy_options_reply(options.clone())
            }
            CoreCommand::SetTalkAiProxyInstructions(note) => {
                self.set_talk_ai_proxy_instructions_reply(note.clone())
            }
            CoreCommand::SetTalkAiProxyBackend(backend) => {
                self.set_talk_ai_proxy_backend_reply(*backend)
            }
            CoreCommand::SetTalkAiProxyModel(model) => {
                self.set_talk_ai_proxy_model_reply(model.clone())
            }
            CoreCommand::SetTalkAiProxyLocalUrl(url) => {
                self.set_talk_ai_proxy_local_url_reply(url.clone())
            }
            CoreCommand::SetTalkAiProxyNoticeAck(ack) => {
                self.set_talk_ai_proxy_notice_ack_reply(*ack)
            }
            CoreCommand::StopVoice => self.stop_voice_command(),
            CoreCommand::DisableTts => self.disable_tts_command(),
            CoreCommand::MuteVoice => self.mute_voice_command(),
            CoreCommand::ResumeVoice => self.resume_voice_command(),
            CoreCommand::StopDirectVoice => self.stop_direct_voice_command(),
            CoreCommand::StopRealtimeAsr(source) => self.stop_realtime(Some(*source)),
            CoreCommand::StopSpeechServer(stop) => super::speech::stop(self, Some(*stop)),
            CoreCommand::StopVoiceAudition => self.stop_voice_audition_command(),
            CoreCommand::StopSavedPhrasesRecording => self.stop_saved_phrases_recording(),
            CoreCommand::GetVoiceStatus => self.voice_status_reply(),
            CoreCommand::GetVoiceAuditionState => self.voice_audition_state_reply(),
            CoreCommand::GetVoiceRoute => self.voice_route_reply(),
            CoreCommand::GetDirectVoiceSources => self.direct_voice_sources_reply(),
            CoreCommand::GetDirectVoiceState => self.direct_voice_state_reply(),
            CoreCommand::GetRealtimeAsrState => ok(self.realtime_state()),
            CoreCommand::GetFeatureReadiness => ok(self.feature_readiness()),
            CoreCommand::GetRecorderLevel => {
                let area = &self.transcription;
                ok(json!({
                    "mic": area.recorder_level(Source::Mic),
                    "speaker": area.recorder_level(Source::Speaker),
                }))
            }
            CoreCommand::GetVirtualMicStatus => ok(self.audio_devices().virtual_mic_status()),
            CoreCommand::GetOverlayFontMissingLanguages => ok(self.overlay_font_missing_languages()),
            CoreCommand::GetSelectableMicHostList => ok(json!(self.audio_devices().host_list())),
            CoreCommand::GetSelectableMicDeviceOptions => ok(self.audio_devices().options(Source::Mic)),
            CoreCommand::GetSelectableSpeakerDeviceOptions => ok(self.audio_devices().options(Source::Speaker)),
            CoreCommand::GetVadAvailable => ok(json!(self.vad_available())),
            CoreCommand::GetRealtimeAsrEndpoints(source) => self.realtime_endpoints(*source),
            CoreCommand::GetVrchatOscPresence => with_adapters(&|a| ok(a.vrchat_presence())),
            CoreCommand::GetSteamvrAutoLaunchSupported => ok(json!(self.steamvr_install().is_some())),
            CoreCommand::GetSteamvrAutoLaunch => ok(self.steamvr_auto_launch()),
            CoreCommand::GetOcrReadiness => ok(self.ocr_readiness()),
            CoreCommand::GetOcrCaptureStatus => ok(self.ocr_capture_status()),
            CoreCommand::GetFirstRunSetup => ok(self.config().read_json(keys::FIRST_RUN_SETUP_PENDING)),
            CoreCommand::GetFirstRunSetupAutoOpen => {
                ok(self.config().read_json(keys::FIRST_RUN_SETUP_AUTO_OPEN))
            }
            CoreCommand::GetTelemetryNotice => ok(self.telemetry_notice()),
            CoreCommand::GetTelemetryPreview => self.telemetry_preview_reply(),
            CoreCommand::GetGpuCheckState => self.gpu_check_state_reply(),
            CoreCommand::GetTranslationCatalog => self.translation_catalog_reply(),
            CoreCommand::GetChatgptPlanStatus => self.chatgpt_plan_status(),
            CoreCommand::GetLocalServerConnected(server) => ok(json!(self.local_server_connected(*server))),
            CoreCommand::GetSelectedTabNo => ok(self.config().read_json(keys::SELECTED_TAB_NO)),
            CoreCommand::GetSelectedYourLanguages => {
                ok(self.config().read_json(keys::SELECTED_YOUR_LANGUAGES))
            }
            CoreCommand::GetSelectedTargetLanguages => {
                ok(self.config().read_json(keys::SELECTED_TARGET_LANGUAGES))
            }
            CoreCommand::GetSelectedTranslationEngines => {
                ok(self.config().read_json(keys::SELECTED_TRANSLATION_ENGINES))
            }
            CoreCommand::GetSelectableTranslationEngines => {
                ok(json!(self.selectable_translation_engines()))
            }
            CoreCommand::GetSelectableLanguageList => ok(json!(self.language_and_country_list())),
            CoreCommand::GetRealtimeAsrModels(source) => self.realtime_models(*source),
            CoreCommand::GetSpeechServerState => ok(self.speech.state()),
            CoreCommand::GetVoiceOutputDevices(query) => self.voice_output_devices_reply(*query),
            CoreCommand::GetTtsModelOptions(query) => self.tts_model_options_reply(query.clone()),
            CoreCommand::GetTtsEngineVoices(query) => self.tts_engine_voices_reply(query.clone()),
            CoreCommand::GetModelDownloadCatalog => self.model_download_catalog_reply(),
            CoreCommand::GetModelDownloadState => self.model_download_state_reply(),
            CoreCommand::GetModelDownloadHardware => self.model_download_hardware_reply(),
            CoreCommand::GetVcRuntimeCatalog => self.vc_runtime_catalog_reply(),
            CoreCommand::GetVcRuntimeState => self.vc_runtime_state_reply(),
            CoreCommand::GetUserModels => self.user_models_reply(),
            CoreCommand::GetSavedPhrasesRecording => self.saved_phrases_recording_reply(),
            CoreCommand::GetResourceUsage => ok(self.resource_usage()),
            CoreCommand::GetSelectableSpeakerAppOptions => self.selectable_speaker_app_options(),
            CoreCommand::GetTalkAiStatus => ok(self.talk_ai_status()),
            CoreCommand::GetTalkAiCatalog => self.talk_ai_catalog_reply(),
            CoreCommand::GetTalkAiScreenSources => self.talk_ai_screen_sources_reply(),
            CoreCommand::GetTalkAiAuthKey(slot) => self.talk_ai_auth_key_reply(*slot),
            CoreCommand::GetTalkAiChatgptPlanStatus => self.talk_ai_chatgpt_plan_status_reply(),
            CoreCommand::GetTalkAiProxyReadiness => self.talk_ai_proxy_readiness_reply(),
            CoreCommand::GetTalkAiProxyTranscript => self.talk_ai_proxy_transcript_reply(),
            CoreCommand::GetUiLanguage => ok(self.config().read_json(keys::UI_LANGUAGE)),
            CoreCommand::GetUiScaling => ok(self.config().read_json(keys::UI_SCALING)),
        }
    }

    fn execute_switch(self: &Arc<Self>, switch: CoreSwitch, enabled: bool) -> Reply {
        use astarot_audio_routing::selection::Source;
        use astarot_vr_overlay::engine::Surface;
        let with_adapters = |f: &dyn Fn(&Arc<super::adapters::Adapters>) -> Reply| match self.adapters() {
            Some(adapters) => f(adapters),
            None => Reply::status(500, "Internal error"),
        };
        match switch {
            CoreSwitch::AutoMicSelect => self.audio_devices().set_auto(Source::Mic, enabled),
            CoreSwitch::AutoSpeakerSelect => self.audio_devices().set_auto(Source::Speaker, enabled),
            CoreSwitch::SendMessageToVrc => with_adapters(&|a| a.set_send_message_to_vrc(enabled)),
            CoreSwitch::SendOnlyTranslatedMessages => {
                super::settings::set_switch(self, keys::SEND_ONLY_TRANSLATED_MESSAGES, enabled)
            }
            CoreSwitch::SendReceivedMessageToVrc => {
                super::settings::set_switch(self, keys::SEND_RECEIVED_MESSAGE_TO_VRC, enabled)
            }
            CoreSwitch::NotificationVrcSfx => {
                super::settings::set_switch(self, keys::NOTIFICATION_VRC_SFX, enabled)
            }
            CoreSwitch::VrcMicMuteSync => with_adapters(&|a| {
                if enabled { a.enable_mute_sync() } else { a.disable_mute_sync() }
            }),
            CoreSwitch::VrchatPresenceCheck => {
                super::settings::set_switch(self, keys::VRCHAT_PRESENCE_CHECK, enabled)
            }
            CoreSwitch::OverlayDesktop => {
                super::settings::set_switch(self, keys::OVERLAY_DESKTOP, enabled)
            }
            CoreSwitch::OverlaySmallLog => {
                if enabled {
                    self.enable_in_vr(keys::OVERLAY_SMALL_LOG)
                } else {
                    self.disable_log(keys::OVERLAY_SMALL_LOG, Surface::Small)
                }
            }
            CoreSwitch::OverlayLargeLog => {
                if enabled {
                    self.enable_in_vr(keys::OVERLAY_LARGE_LOG)
                } else {
                    self.disable_log(keys::OVERLAY_LARGE_LOG, Surface::Large)
                }
            }
            CoreSwitch::OverlayShowOnlyTranslatedMessages => {
                super::settings::set_switch(self, keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES, enabled)
            }
            CoreSwitch::VrLauncher => {
                if enabled { self.enable_in_vr(keys::VR_LAUNCHER) } else { self.disable_launcher() }
            }
            CoreSwitch::SteamvrAutoLaunch => self.set_steamvr_auto_launch(enabled),
            CoreSwitch::Clipboard => super::settings::set_switch(self, keys::ENABLE_CLIPBOARD, enabled),
            CoreSwitch::CheckMicThreshold => {
                if enabled { self.set_enable_check(Source::Mic) } else { self.set_disable_check(Source::Mic) }
            }
            CoreSwitch::CheckSpeakerThreshold => {
                if enabled { self.set_enable_check(Source::Speaker) } else { self.set_disable_check(Source::Speaker) }
            }
            CoreSwitch::MicAutomaticThreshold => {
                super::settings::set_switch(self, keys::MIC_AUTOMATIC_THRESHOLD, enabled)
            }
            CoreSwitch::SpeakerAutomaticThreshold => {
                super::settings::set_switch(self, keys::SPEAKER_AUTOMATIC_THRESHOLD, enabled)
            }
            CoreSwitch::MicVadFilter => {
                super::settings::set_vad_switch(self, keys::MIC_ENABLE_VAD, enabled)
            }
            CoreSwitch::SpeakerVadFilter => {
                super::settings::set_vad_switch(self, keys::SPEAKER_ENABLE_VAD, enabled)
            }
            CoreSwitch::MicConfirmBeforeSend => {
                super::settings::set_switch(self, keys::MIC_CONFIRM_BEFORE_SEND, enabled)
            }
            CoreSwitch::MicFastTranslation => {
                super::settings::set_switch(self, keys::MIC_FAST_TRANSLATION, enabled)
            }
            CoreSwitch::ManagedRouteRenameNotice => {
                if enabled { Reply::status(404, "Not found") } else { self.close_rename_notice_command() }
            }
            CoreSwitch::ConvertMessageToHiragana => {
                super::settings::set_switch(self, keys::CONVERT_MESSAGE_TO_HIRAGANA, enabled)
            }
            CoreSwitch::ConvertMessageToRomaji => {
                super::settings::set_switch(self, keys::CONVERT_MESSAGE_TO_ROMAJI, enabled)
            }
            CoreSwitch::OcrChatboxFilter => self.set_ocr_switch(keys::OCR_CHATBOX_FILTER, enabled),
            CoreSwitch::OcrUseChatboxDetector => {
                self.set_ocr_switch(keys::OCR_USE_CHATBOX_DETECTOR, enabled)
            }
            CoreSwitch::WebSocketServer => with_adapters(&|a| {
                if enabled { a.enable_websocket_server() } else { a.disable_websocket_server() }
            }),
            CoreSwitch::ObsChat => {
                super::settings::set_switch(self, keys::OBS_CHAT, enabled)
            }
            CoreSwitch::ObsSpeaker => {
                super::settings::set_switch(self, keys::OBS_SPEAKER, enabled)
            }
            CoreSwitch::ObsOcr => {
                super::settings::set_switch(self, keys::OBS_OCR, enabled)
            }
            CoreSwitch::ObsNames => {
                super::settings::set_switch(self, keys::OBS_NAMES, enabled)
            }
            CoreSwitch::ObsTextFile => self.set_obs_text(enabled),
            CoreSwitch::WebSocketSpeakerNames => {
                super::settings::set_switch(self, keys::WEBSOCKET_SPEAKER_NAMES, enabled)
            }
            CoreSwitch::ObsBrowserSource => with_adapters(&|a| {
                if enabled { a.enable_obs() } else { a.disable_obs() }
            }),
            CoreSwitch::CheckSoftwareUpdates => {
                super::settings::set_switch(self, keys::CHECK_SOFTWARE_UPDATES, enabled)
            }
            CoreSwitch::FirstRunSetup => {
                if enabled {
                    Reply::status(404, "Not found")
                } else {
                    let _ = self.config().write(keys::FIRST_RUN_SETUP_PENDING, false);
                    ok(self.config().read_json(keys::FIRST_RUN_SETUP_PENDING))
                }
            }
            CoreSwitch::FirstRunSetupAutoOpen => {
                if enabled {
                    Reply::status(404, "Not found")
                } else {
                    let _ = self.config().write(keys::FIRST_RUN_SETUP_AUTO_OPEN, false);
                    ok(self.config().read_json(keys::FIRST_RUN_SETUP_AUTO_OPEN))
                }
            }
            CoreSwitch::Telemetry => self.set_telemetry_enabled(enabled),
            CoreSwitch::StartSpeechServersAtLaunch => {
                super::settings::set_switch(self, super::speech::START_AT_LAUNCH, enabled)
            }
            CoreSwitch::TalkAiLocalVision => self.set_talk_ai_local_vision_command(enabled),
            CoreSwitch::TalkAiAvatarOverlay => self.set_talk_ai_avatar_overlay_command(enabled),
            CoreSwitch::LoggerFeature => self.set_logger(enabled),
            CoreSwitch::OscQuery => with_adapters(&|a| a.set_osc_query(enabled)),
            CoreSwitch::SafeMode => super::settings::set_switch(self, keys::SAFE_MODE, enabled),
            CoreSwitch::AutoClearMessageBox => {
                super::settings::set_switch(self, keys::AUTO_CLEAR_MESSAGE_BOX, enabled)
            }
        }
    }

    pub(crate) fn publish_command(&self, command: &CoreCommand, status: u16, result: &Value, send: &dyn Fn(&Value)) {
        if status == 200
            && self.services().transcription.caption_plan
            && let CoreCommand::EnableTranscriptionSend(on) = command
            && on.settings_resume
        {
            self.publish_mic_resume_reply(result, send);
        } else {
            send(result);
        }
    }
}

/// Builds the typed [`CommandHooks`] that connect [`crate::dispatch::Dispatcher`] to `core`.
pub fn command_hooks(core: &Arc<Core>) -> CommandHooks {
    let handle_core = Arc::clone(core);
    let stamp_core = Arc::clone(core);
    let publish_core = Arc::clone(core);
    CommandHooks {
        handle: Arc::new(move |command| handle_core.execute_command(command)),
        stamp: Some(Arc::new(move |command| stamp_core.stamp_command(command))),
        publish: Some(Arc::new(move |command, status, result, send| {
            publish_core.publish_command(command, status, result, send);
        })),
    }
}
