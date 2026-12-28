//! The saved credentials, URLs and model choices of the translation and recognition services
//! ([`controller.py`]: `_getTranslationEngineAuthKey`, `_delTranslationEngineAuthKey`,
//! `_getTranslationEngineModelList`, `_getTranslationEngineModel`, `delDeeplAuthKey`,
//! `delOpenAICompatibleAuthKey`, `setOpenAICompatibleURL`, the transcription counterparts and
//! `setCustomWhisperURL`).
//!
//! What is wired here reads or forgets what is saved, and saves the URL of an OpenAI-compatible
//! server or of Custom Whisper while no key is saved for it; it never reaches a service. Saving a
//! key and asking a local server for its models check them with the service:
//! [`super::translation`] for translation and [`super::transcription`] for recognition. Choosing a
//! translation model checks it against the models the service listed for the session, asked again
//! once that list is older than `RECENT` in [`super::translation`]; choosing a recognition model
//! checks it against the saved list ([`super::settings::set_transcription_model`]).
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

use super::routes::{Builder, OPEN, WAIT};
use super::{Core, error, ok};
use crate::config::{Config, Kept, Setting, keys};
use crate::errors::UiErrorCode;
use crate::protocol::Reply;
use crate::protocol::input::connections::ApiUrlInput;
use serde_json::{Value, json};
use std::sync::Arc;

/// Secret store slots for optional external speech.cpp Bearer keys (ADR-013, ADR-030).
pub(crate) const REALTIME_ASR_SECRET: &str = "SPEECH_REMOTE_KEYS/realtime_asr";
pub(crate) const TTS_JAPANESE_SECRET: &str = "SPEECH_REMOTE_KEYS/tts_japanese";
pub(crate) const TTS_MULTILINGUAL_SECRET: &str = "SPEECH_REMOTE_KEYS/tts_multilingual";

/// Whether a bearer key for an external speech.cpp server is syntactically valid:
/// 1..=4096 printable ASCII characters with no whitespace or control characters.
pub(crate) fn valid_speech_remote_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 4096 && key.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Parses a JSON bearer key field (`null`/blank string clears, valid string sets).
pub(crate) fn parse_speech_remote_key_value(value: &Value) -> Result<Option<String>, ()> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else if valid_speech_remote_key(trimmed) {
                Ok(Some(trimmed.to_owned()))
            } else {
                Err(())
            }
        }
        _ => Err(()),
    }
}

/// Whether `slot` currently holds (or may hold, if the secret store is unreadable) a saved key.
/// Failing closed on store error prevents silent URL reassignment without re-entering the key.
pub(crate) fn has_saved_speech_secret(config: &Config, slot: &str) -> bool {
    config.secret_in_memory(slot) || !matches!(config.secret(slot), Ok(None))
}

/// Reads an optional external speech.cpp bearer key from the secret store.
pub(crate) fn read_speech_remote_key(config: &Config, slot: &str) -> Option<String> {
    config
        .secret(slot)
        .ok()
        .flatten()
        .map(|k| k.trim().to_owned())
        .filter(|k| valid_speech_remote_key(k))
}

/// Metadata-only status for a speech.cpp bearer key slot (never returns the raw secret).
pub(crate) fn speech_secret_status(config: &Config, slot: &str) -> Reply {
    match config.secret(slot) {
        Ok(key) => ok(json!({
            "configured": key.is_some(),
            "stored": key.is_some() && !config.secret_in_memory(slot),
        })),
        Err(_) => Reply::conflict(UiErrorCode::SecretStoreFailed.as_str()),
    }
}

/// Stores or clears a speech.cpp bearer key in the secret store and returns `(configured, stored)`.
pub(crate) fn apply_speech_remote_key(config: &Config, slot: &str, key: Option<&str>) -> (bool, bool) {
    match key {
        Some(key) => {
            let kept = config.keep_secret(slot, key, Box::new(|| {}));
            (true, matches!(kept, Kept::Stored))
        }
        None => {
            config.forget_secret(slot);
            (false, false)
        }
    }
}

/// A translation provider that keeps a key and a list of models (`TRANSLATION_PROVIDER_REGISTRY`).
struct Translation {
    /// The name in the endpoints (`/get/data/{name}_auth_key`).
    name: &'static str,
    /// The key in `AUTH_KEYS` and `SELECTABLE_TRANSLATION_ENGINE_STATUS`.
    engine: &'static str,
    list: Setting<Vec<Value>>,
    selected: Setting<Option<String>>,
    /// Whether the reads wait for start-up (`"status": False` in Python's `mapping`). The delete
    /// always waits (#2056).
    wait: bool,
}

const TRANSLATION: [Translation; 5] = [
    Translation { name: "plamo", engine: "Plamo_API", list: keys::SELECTABLE_PLAMO_MODEL_LIST, selected: keys::SELECTED_PLAMO_MODEL, wait: WAIT },
    Translation { name: "gemini", engine: "Gemini_API", list: keys::SELECTABLE_GEMINI_MODEL_LIST, selected: keys::SELECTED_GEMINI_MODEL, wait: OPEN },
    Translation { name: "openai", engine: "OpenAI_API", list: keys::SELECTABLE_OPENAI_MODEL_LIST, selected: keys::SELECTED_OPENAI_MODEL, wait: OPEN },
    Translation { name: "groq", engine: "Groq_API", list: keys::SELECTABLE_GROQ_MODEL_LIST, selected: keys::SELECTED_GROQ_MODEL, wait: OPEN },
    Translation {
        name: "openrouter",
        engine: "OpenRouter_API",
        list: keys::SELECTABLE_OPENROUTER_MODEL_LIST,
        selected: keys::SELECTED_OPENROUTER_MODEL,
        wait: OPEN,
    },
];

/// A recognition service with a key (`TRANSCRIPTION_AUTH_KEYS`).
struct Transcription {
    name: &'static str,
    engine: &'static str,
    list: Setting<Vec<Value>>,
    selected: Setting<Option<String>>,
}

const TRANSCRIPTION: [Transcription; 4] = [
    Transcription {
        name: "groq_whisper",
        engine: "Groq_Whisper",
        list: keys::SELECTABLE_GROQ_WHISPER_MODEL_LIST,
        selected: keys::SELECTED_GROQ_WHISPER_MODEL,
    },
    Transcription {
        name: "openai_whisper",
        engine: "OpenAI_Whisper",
        list: keys::SELECTABLE_OPENAI_WHISPER_MODEL_LIST,
        selected: keys::SELECTED_OPENAI_WHISPER_MODEL,
    },
    Transcription {
        name: "custom_whisper",
        engine: "Custom_Whisper",
        list: keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST,
        selected: keys::SELECTED_CUSTOM_WHISPER_MODEL,
    },
    Transcription { name: "deepgram", engine: "Deepgram", list: keys::SELECTABLE_DEEPGRAM_MODEL_LIST, selected: keys::SELECTED_DEEPGRAM_MODEL },
];

/// The `_list` / `_model` notification names of a settings key (`selectable_x_model_list`).
fn notification<T>(key: Setting<T>) -> String {
    key.name().to_lowercase()
}

impl Core {
    /// Sets one engine's entry of a status map (`SELECTABLE_TRANSLATION_ENGINE_STATUS`,
    /// `SELECTABLE_TRANSCRIPTION_ENGINE_STATUS`) in the map as it is now. Requests, the messages'
    /// threads and the checks each write their own engine's entry, some under the credential lock
    /// and some under none: a map read, changed and stored back put another engine's entry
    /// written meanwhile back to what it was (`docs/spec/atomicity.md`, AR-04, RV-04).
    pub(crate) fn set_status_entry(&self, status_key: Setting<crate::config::AvailabilityMap>, engine: &str, available: bool) {
        self.config().update(status_key.name(), |status| match status {
            Value::Object(map) => {
                let mut map = map.clone();
                map.insert(engine.to_string(), json!(available));
                Value::Object(map)
            }
            Value::Null => json!({ engine: available }),
            other => other.clone(),
        });
    }

    /// Marks an engine unavailable in one of the status maps.
    fn mark_unavailable(&self, status_key: Setting<crate::config::AvailabilityMap>, engine: &str) {
        self.set_status_entry(status_key, engine, false);
    }

    /// Empties a model list and its choice, and tells the UI (`setattr(config, ..., [])`, `None`).
    fn forget_models(&self, list: Setting<Vec<Value>>, selected: Setting<Option<String>>) {
        self.config().store_json(list, json!([]));
        self.config().store_json(selected, Value::Null);
        self.notify(&notification(list), self.config().read_json(list));
        self.notify(&notification(selected), self.config().read_json(selected));
    }

    /// `_delTranslationEngineAuthKey` (and `delDeeplAuthKey`, which has no models). The session
    /// made with the key goes with it, so no translation or check takes it up again (#2054). It
    /// goes before the key: deleting the key starts a new translation history, and a message
    /// admitted from then on is not to send its text with the key (`Core::drop_then_save`, #2126).
    pub(crate) fn delete_translation_key(&self, engine: &str, models: Option<(Setting<Vec<Value>>, Setting<Option<String>>)>) -> Reply {
        let _guard = self.credential_lock.lock().unwrap();
        if !self.drop_then_save(engine, || self.config().update_key(keys::AUTH_KEYS, engine, None).is_ok()) {
            return Reply::status(500, "Internal error");
        }
        self.key_deleted(engine, models)
    }

    /// The rest of a translation key's delete once its session is gone and the key deleted, under
    /// the credential lock: its models, its status and the engine list, told to the UI.
    pub(crate) fn key_deleted(&self, engine: &str, models: Option<(Setting<Vec<Value>>, Setting<Option<String>>)>) -> Reply {
        if let Some((list, selected)) = models {
            self.forget_models(list, selected);
        }
        self.mark_unavailable(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS, engine);
        self.update_translation_engine_and_list();
        ok(self.config().read_json(keys::AUTH_KEYS)[engine].clone())
    }

    /// `delGroqWhisperAuthKey` and the other recognition services.
    pub(crate) fn delete_credential_command(&self, provider: crate::dispatch::CredentialProvider) -> Reply {
        use crate::dispatch::CredentialProvider;
        match provider {
            CredentialProvider::DeepL => self.delete_translation_key("DeepL_API", None),
            CredentialProvider::GoogleCloud => self.delete_translation_key("Google_Cloud_API", None),
            CredentialProvider::Papago => self.delete_translation_key("Papago_API", None),
            CredentialProvider::OpenAiCompatible => self.delete_translation_key(
                "OpenAI_Compatible",
                Some((keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST, keys::SELECTED_OPENAI_COMPATIBLE_MODEL)),
            ),
            CredentialProvider::Plamo
            | CredentialProvider::Gemini
            | CredentialProvider::OpenAi
            | CredentialProvider::Groq
            | CredentialProvider::OpenRouter => {
                let spec = TRANSLATION
                    .iter()
                    .find(|t| t.name == provider.as_str())
                    .expect("translation provider spec");
                self.delete_translation_key(spec.engine, Some((spec.list, spec.selected)))
            }
            CredentialProvider::GroqWhisper
            | CredentialProvider::OpenAiWhisper
            | CredentialProvider::CustomWhisper
            | CredentialProvider::Deepgram => {
                let service = TRANSCRIPTION
                    .iter()
                    .find(|s| s.name == provider.as_str())
                    .expect("transcription provider spec");
                self.delete_transcription_key(service)
            }
            CredentialProvider::LmStudio | CredentialProvider::Ollama => Reply::status(404, "Not found"),
        }
    }

    pub(crate) fn remote_secret_status_command(&self, target: crate::dispatch::RemoteSecretTarget) -> Reply {
        let key = match target {
            crate::dispatch::RemoteSecretTarget::RealtimeAsr => REALTIME_ASR_SECRET,
            crate::dispatch::RemoteSecretTarget::TtsJapanese => TTS_JAPANESE_SECRET,
            crate::dispatch::RemoteSecretTarget::TtsMultilingual => TTS_MULTILINGUAL_SECRET,
        };
        speech_secret_status(self.config(), key)
    }

    fn delete_transcription_key(&self, service: &Transcription) -> Reply {
        let _guard = self.credential_lock.lock().unwrap();
        if self.config().update_key(keys::TRANSCRIPTION_AUTH_KEYS, service.engine, None).is_err() {
            return Reply::status(500, "Internal error");
        }
        if service.engine == "Deepgram" {
            // The Deepgram languages go with its models (`DEEPGRAM_MODEL_LANGUAGES = {}`).
            self.config().store_json(keys::DEEPGRAM_MODEL_LANGUAGES, json!({}));
        }
        self.forget_models(service.list, service.selected);
        self.mark_unavailable(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS, service.engine);
        self.update_transcription_engine(None);
        // Decision 74 (b): with Deepgram selected, its languages are unknown now and the list
        // grows to the whole table; Python did not tell the list again.
        if service.engine == "Deepgram" && self.config().read(keys::SELECTED_TRANSCRIPTION_ENGINE).unwrap_or_default() == "Deepgram" {
            self.notify("selectable_language_list", json!(self.language_and_country_list()));
        }
        ok(self.config().read_json(keys::TRANSCRIPTION_AUTH_KEYS)[service.engine].clone())
    }

    /// `setOpenAICompatibleURL` and `setCustomWhisperURL`: a new destination for a saved key
    /// needs the key again, so the URL changes only while no key is saved (`key_saved`).
    fn set_endpoint_url(&self, key: Setting<String>, key_saved: impl Fn(&Config) -> bool, invalid: UiErrorCode, url: Option<ApiUrlInput>) -> Reply {
        let Some(ApiUrlInput(url)) = url else {
            return error(invalid, self.config().read_json(key));
        };
        let _guard = self.credential_lock.lock().unwrap();
        if self.config().read_json(key) == json!(url) {
            return ok(self.config().read_json(key));
        }
        if key_saved(self.config()) {
            return error(UiErrorCode::CredentialReentryRequired, self.config().read_json(key));
        }
        if self.config().write_json(key, json!(url)).is_err() {
            return Reply::status(500, "Internal error");
        }
        ok(self.config().read_json(key))
    }

    pub(crate) fn set_openai_compatible_url(&self, url: Option<ApiUrlInput>) -> Reply {
        let key_saved = |config: &Config| config.read(keys::AUTH_KEYS).has("OpenAI_Compatible");
        self.set_endpoint_url(keys::OPENAI_COMPATIBLE_URL, key_saved, UiErrorCode::ConnectionOpenaiCompatibleUrlInvalid, url)
    }

    pub(crate) fn set_custom_whisper_url(&self, url: Option<ApiUrlInput>) -> Reply {
        let key_saved = |config: &Config| config.read(keys::TRANSCRIPTION_AUTH_KEYS).has("Custom_Whisper");
        self.set_endpoint_url(keys::TRANSCRIPTION_CUSTOM_URL, key_saved, UiErrorCode::ConnectionTranscriptionCustomUrlInvalid, url)
    }
}

/// A service's key as the setting stores it: the string, or `null` for none.
fn read<T: 'static>(core: &Arc<Core>, map: Setting<T>, provider: &'static str) -> impl Fn(&Value) -> Reply + Send + Sync + 'static {
    let core = Arc::clone(core);
    move |_| ok(core.config().read_json(map)[provider].clone())
}

pub(crate) fn add(b: &mut Builder<'_>) {
    // Translation
    b.add("/get/data/deepl_auth_key", WAIT, read(b.core, keys::AUTH_KEYS, "DeepL_API"));
    b.with("/delete/data/deepl_auth_key", WAIT, |core, _| core.delete_translation_key("DeepL_API", None));
    for provider in TRANSLATION {
        let Translation { name, engine, list, selected, wait } = provider;
        b.add(&format!("/get/data/{name}_auth_key"), wait, read(b.core, keys::AUTH_KEYS, engine));
        // The deletes wait for start-up, as the saves do (`translation::add`, #2056).
        b.with(&format!("/delete/data/{name}_auth_key"), WAIT, move |core, _| {
            core.delete_translation_key(engine, Some((list, selected)))
        });
        b.get(&format!("/get/data/selectable_{name}_model_list"), wait, list);
        b.get(&format!("/get/data/selected_{name}_model"), wait, selected);
    }

    b.add("/get/data/openai_compatible_auth_key", OPEN, read(b.core, keys::AUTH_KEYS, "OpenAI_Compatible"));
    b.with("/delete/data/openai_compatible_auth_key", WAIT, |core, _| {
        core.delete_translation_key(
            "OpenAI_Compatible",
            Some((keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST, keys::SELECTED_OPENAI_COMPATIBLE_MODEL)),
        )
    });
    b.get("/get/data/openai_compatible_url", OPEN, keys::OPENAI_COMPATIBLE_URL);
    b.command("/set/data/openai_compatible_url", WAIT, |core, url| {
        let key_saved = |config: &Config| config.read(keys::AUTH_KEYS).has("OpenAI_Compatible");
        core.set_endpoint_url(keys::OPENAI_COMPATIBLE_URL, key_saved, UiErrorCode::ConnectionOpenaiCompatibleUrlInvalid, url)
    });
    b.get("/get/data/selectable_openai_compatible_model_list", OPEN, keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST);
    b.get("/get/data/selected_openai_compatible_model", OPEN, keys::SELECTED_OPENAI_COMPATIBLE_MODEL);
    b.get("/get/data/lmstudio_url", OPEN, keys::LMSTUDIO_URL);
    b.get("/get/data/selected_lmstudio_model", OPEN, keys::SELECTED_LMSTUDIO_MODEL);
    b.get("/get/data/selected_ollama_model", OPEN, keys::SELECTED_OLLAMA_MODEL);
    // Core only (#277): the Ollama URL and the official machine translation APIs.
    b.get("/get/data/ollama_url", OPEN, keys::OLLAMA_URL);
    b.add("/get/data/google_cloud_auth_key", OPEN, read(b.core, keys::AUTH_KEYS, "Google_Cloud_API"));
    b.with("/delete/data/google_cloud_auth_key", WAIT, |core, _| core.delete_translation_key("Google_Cloud_API", None));
    b.get("/get/data/papago_client_id", OPEN, keys::PAPAGO_CLIENT_ID);
    b.add("/get/data/papago_auth_key", OPEN, read(b.core, keys::AUTH_KEYS, "Papago_API"));
    b.with("/delete/data/papago_auth_key", WAIT, |core, _| core.delete_translation_key("Papago_API", None));

    // Recognition
    for service in TRANSCRIPTION {
        let name = service.name;
        b.add(&format!("/get/data/{name}_auth_key"), OPEN, read(b.core, keys::TRANSCRIPTION_AUTH_KEYS, service.engine));
        b.with(&format!("/delete/data/{name}_auth_key"), WAIT, move |core, _| core.delete_transcription_key(&service));
    }
    b.command("/set/data/custom_whisper_url", WAIT, |core, url| {
        let key_saved = |config: &Config| config.read(keys::TRANSCRIPTION_AUTH_KEYS).has("Custom_Whisper");
        core.set_endpoint_url(keys::TRANSCRIPTION_CUSTOM_URL, key_saved, UiErrorCode::ConnectionTranscriptionCustomUrlInvalid, url)
    });
}

#[cfg(test)]
mod tests {
    use crate::config::keys;
    use crate::controller::{Core, Services};
    use serde_json::{Value, json};
    use std::sync::Arc;

    /// A core that is made and never started, with its settings in `dir`.
    fn core(dir: &std::path::Path) -> Arc<Core> {
        crate::controller::test_support::core(dir, Services::default())
    }

    // RV-04 (`docs/spec/atomicity.md`): each writer of an engine status map read the whole map,
    // set its own engine's entry and stored the map back. Two writers of two engines at once,
    // say a key accepted under the credential lock and a provider failing on a message's thread,
    // put the other's entry back to what it was. Nothing outside can stop a writer between its
    // read and its store, so the test lets many writers of different engines run together: each
    // engine's last write must be what its entry says at the end, whatever ran meanwhile.
    #[test]
    fn an_engine_s_status_never_puts_back_another_engine_s_entry() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let engines: Vec<String> = (0..8).map(|i| format!("Engine_{i}")).collect();
        for status in [keys::SELECTABLE_TRANSLATION_ENGINE_STATUS, keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS] {
            core.config().store_json(status, json!({}));
            std::thread::scope(|scope| {
                for engine in &engines {
                    let core = &core;
                    scope.spawn(move || {
                        for round in 0..200 {
                            core.set_status_entry(status, engine, round % 2 == 1);
                        }
                    });
                }
            });
            let entries = core.config().read_json(status);
            for engine in &engines {
                assert_eq!(entries[engine.as_str()], json!(true), "{}: {engine} lost its last write: {entries}", status.name());
            }
        }
    }

    #[test]
    fn a_status_entry_keeps_the_others_and_starts_a_map_that_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let status = keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS;
        core.config().store_json(status, json!({ "Deepgram": true, "OpenAI_Whisper": false }));
        core.set_status_entry(status, "OpenAI_Whisper", true);
        assert_eq!(core.config().read_json(status), json!({ "Deepgram": true, "OpenAI_Whisper": true }));
        core.config().store_json(status, Value::Null);
        core.set_status_entry(status, "Deepgram", false);
        assert_eq!(core.config().read_json(status), json!({ "Deepgram": false }));
    }
}
