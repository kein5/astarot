//! Endpoints that read or write one setting, with the checks and error codes of their Python
//! handlers.

use super::{Core, error, ok};
use crate::config::{Setting, keys};
use crate::errors::{ErrorReply, UiErrorCode};
use crate::protocol::Reply;
use crate::protocol::input::{ExpectedWrite, FromRequest, Int, Measure, ObjectSetting, Text};
use serde_json::{Value, json};
use std::sync::Arc;

/// `{"status": 200, "result": config.X}`.
pub fn get<T: 'static>(core: &Arc<Core>, key: Setting<T>) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |_| ok(core.config().read_json(key))
}

/// `setEnableX` / `setDisableX` of a plain switch.
pub fn switch(core: &Arc<Core>, key: Setting<bool>, on: bool) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |_| {
        if core.config().read(key) != on {
            let _ = core.config().write(key, on);
        }
        ok(core.config().read_json(key))
    }
}

/// The VAD switch of a source (`setEnableMicVadFilter`). Turning it on needs the speech.cpp
/// server set up for VAD ([`Core::vad_unavailable_reason`]), and an external one answering a
/// connection (decision 88, [`Core::vad_server_unreachable`]); without it the answer is
/// `VAD_UNAVAILABLE` with the saved value, which stays as it was, and the reason. Turning it off
/// always works.
pub fn vad_switch(core: &Arc<Core>, key: Setting<bool>, on: bool) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |_| {
        let refused = || core.vad_unavailable_reason().or_else(|| core.vad_server_unreachable());
        if let Some(reason) = on.then(refused).flatten() {
            return Reply::error(ErrorReply::new(UiErrorCode::VadUnavailable, core.config().read_json(key)).details(json!({ "reason": reason })));
        }
        if core.config().read(key) != on {
            let _ = core.config().write(key, on);
        }
        ok(core.config().read_json(key))
    }
}

/// A value stored through its check; a refusal answers `code` with the current value
/// (`_configValidationErrorResponse`).
pub fn store<T: 'static>(core: &Arc<Core>, key: Setting<T>, code: UiErrorCode) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| match core.config().write_json(key, data.clone()) {
        Ok(value) => ok(value),
        Err(_) => error(code, core.config().read_json(key)),
    }
}

/// A value stored through its check, made against the value the write read ([`ExpectedWrite`],
/// AR-07 in `docs/spec/atomicity.md`): stored only while the saved value is still the one the
/// write expects, compared under the lock the value is stored under, and otherwise answered
/// `VALIDATION_CONFIG_VALUE_CHANGED` with the saved value, nothing changed. A refusal of the check
/// answers `code` with the saved value, as [`store`] does, and so does a write without an expected
/// value.
pub fn store_expected<T: 'static>(core: &Arc<Core>, key: Setting<T>, code: UiErrorCode) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| {
        let config = core.config();
        let written = match ExpectedWrite::from_request(data) {
            ExpectedWrite::Any(value) => config.write_json(key, value).map(Some),
            ExpectedWrite::Expecting { value, expected } => config.write_json_when(key, |saved| (*saved == expected).then_some(value)),
        };
        match written {
            Ok(Some(value)) => ok(value),
            Ok(None) => error(UiErrorCode::ValidationConfigValueChanged, config.read_json(key)),
            Err(_) => error(code, config.read_json(key)),
        }
    }
}

/// A setting whose value is an object, from its typed input ([`ObjectSetting`]): the value the
/// input makes of the saved one, stored through the key's check. A refused input, or a value the
/// check refuses, answers `VALIDATION_CONFIG_VALUE_INVALID` with the saved value, as the check's
/// refusal of the request's object did.
pub fn store_object(core: &Core, key: Setting<Value>, input: Option<impl ObjectSetting>) -> Reply {
    let config = core.config();
    match input.and_then(|input| config.write_json(key, input.setting(&config.read_json(key))).ok()) {
        Some(value) => ok(value),
        None => error(UiErrorCode::ValidationConfigValueInvalid, config.read_json(key)),
    }
}

/// `str(data)` stored through its check (release channel, compute type).
pub fn store_text(core: &Arc<Core>, key: Setting<String>, code: UiErrorCode) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| {
        let Text(text) = Text::from_request(data);
        match core.config().write_json(key, json!(text)) {
            Ok(value) => ok(value),
            Err(_) => error(code, core.config().read_json(key)),
        }
    }
}

/// An integer through `int(data)`, a range test of the handler, and the setting's own check.
pub fn integer(
    core: &Arc<Core>,
    key: Setting<i64>,
    code: UiErrorCode,
    allowed: impl Fn(i64, &Core) -> bool + Send + Sync + 'static,
) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| {
        let Int(value) = Int::from_request(data);
        let stored = value.filter(|v| allowed(*v, &core)).and_then(|v| core.config().write_json(key, json!(v)).ok());
        match stored {
            Some(value) => ok(value),
            None => error(code, core.config().read_json(key)),
        }
    }
}

/// `setTransparency` and its kind: `int(data)` or a general error with a message.
pub fn integer_or_message(core: &Arc<Core>, key: Setting<i64>, message: &'static str) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| match Int::from_request(data).0 {
        Some(value) => match core.config().write_json(key, json!(value)) {
            Ok(value) => ok(value),
            Err(_) => Reply::status(500, "Internal error"),
        },
        None => Reply::error(crate::errors::ErrorReply::new(UiErrorCode::GeneralException, core.config().read_json(key)).message(message)),
    }
}

/// An ASR threshold: `float(data)`, never a boolean, then the setting's range.
pub fn threshold(core: &Arc<Core>, key: Setting<f64>, message: &'static str) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| {
        let Measure(value) = Measure::from_request(data);
        let stored = value.and_then(|v| core.config().write_json(key, json!(v)).ok());
        match stored {
            Some(value) => ok(value),
            None => Reply::error(crate::errors::ErrorReply::new(UiErrorCode::ValidationConfigValueInvalid, core.config().read_json(key)).message(message)),
        }
    }
}

/// A transcription API model: offered by the service, else `MODEL_TRANSCRIPTION_INVALID`. The
/// list is read and the choice written under the credential lock, which every writer of the list
/// takes but the start-up: a list a key's check or a catalog entry put in meanwhile is the one
/// the choice is checked against (`docs/spec/atomicity.md`, RV-13).
pub fn transcription_model(
    core: &Arc<Core>,
    list: Setting<Vec<Value>>,
    key: Setting<Option<String>>,
) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| {
        let name = json!(Text::from_request(data).0);
        let stored = {
            let _guard = core.credential_lock.lock().unwrap();
            core.config().read(list).contains(&name) && core.config().write_json(key, name).is_ok()
        };
        if stored {
            if key == keys::SELECTED_DEEPGRAM_MODEL && core.config().read(keys::SELECTED_TRANSCRIPTION_ENGINE).unwrap_or_default() == "Deepgram" {
                core.fallback_unsupported_transcription_languages("Deepgram");
                core.notify("selectable_language_list", json!(core.language_and_country_list()));
            }
            return ok(core.config().read_json(key));
        }
        error(UiErrorCode::ModelTranscriptionInvalid, core.config().read_json(key))
    }
}

pub fn vr_panel_font_size(core: &Arc<Core>) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| {
        let valid = (data.is_i64() || data.is_u64()) && data.as_i64().is_some_and(|v| (14..=28).contains(&v));
        if !valid {
            return error(UiErrorCode::ValidationConfigValueInvalid, core.config().read_json(keys::OVERLAY_VR_PANEL_FONT_SIZE));
        }
        let _ = core.config().write_json(keys::OVERLAY_VR_PANEL_FONT_SIZE, data.clone());
        ok(core.config().read_json(keys::OVERLAY_VR_PANEL_FONT_SIZE))
    }
}

pub fn compute_device(core: &Arc<Core>) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |data| {
        // Python let a refused device raise: 500.
        if core.config().write_json(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE, data.clone()).is_err() {
            return Reply::status(500, "Internal error");
        }
        let _ = core.config().write_json(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, json!("auto"));
        core.notify("selected_translation_compute_type", core.config().read_json(keys::SELECTED_TRANSLATION_COMPUTE_TYPE));
        ok(core.config().read_json(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE))
    }
}

#[cfg(test)]
mod tests {
    use super::transcription_model;
    use crate::config::{Config, Environment, Platform, keys};
    use crate::controller::{Core, Services};
    use crate::dispatch::Output;
    use crate::log::Log;
    use serde_json::{Value, json};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    struct Silent;

    impl Output for Silent {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    /// A core that is made and never started, with its settings in `dir`.
    fn core(dir: &std::path::Path) -> Arc<Core> {
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.join("app"),
            data_dir: dir.join("data"),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        Core::new(config, Arc::new(Log::disabled()), Arc::new(Silent), Services::default())
    }

    /// Waits until `chooser` asks for the credential lock that the test holds. From then on,
    /// nothing it does under the lock can have happened yet, however slowly it was started.
    fn wait_until_asked<T>(core: &Core, chooser: &std::thread::JoinHandle<T>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.credential_lock.waiting() == 0 {
            assert!(!chooser.is_finished(), "the choice ended without asking for the credential lock");
            assert!(Instant::now() < deadline, "the choice did not ask for the credential lock within 10 s");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // RV-13 (`docs/spec/atomicity.md`): a model choice read the list and wrote the choice with
    // nothing held, while selecting an engine or using a catalog entry writes the list without
    // the choice's request lock. The choice now waits for the credential lock, under which every
    // writer but the start-up writes the list, and is checked against the list as it is then.
    #[test]
    fn a_model_choice_waits_for_the_credential_lock_and_is_checked_against_the_list_then() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let (list, selected) = (keys::SELECTABLE_GROQ_WHISPER_MODEL_LIST, keys::SELECTED_GROQ_WHISPER_MODEL);
        core.config().store_json(list, json!(["whisper-large-v3", "distil-whisper"]));
        core.config().store_json(selected, json!("whisper-large-v3"));
        let choose = transcription_model(&core, list, selected);

        let guard = core.credential_lock.lock().unwrap();
        let (told, answered) = mpsc::channel();
        let chooser = std::thread::spawn(move || told.send(choose(&json!("distil-whisper"))).unwrap());
        wait_until_asked(&core, &chooser);
        // Meanwhile a check of another key lists other models.
        core.config().store_json(list, json!(["whisper-large-v3"]));
        drop(guard);
        let reply = answered.recv().unwrap();
        chooser.join().unwrap();
        assert_ne!(reply.status, 200, "a model the list no longer has was chosen");
        assert_eq!(core.config().read_json(selected), json!("whisper-large-v3"));
    }
}
