//! The speech recognition APIs the user adds (#414): the API group of the speech recognition
//! page, beside the providers the app ships (Groq, OpenAI, Deepgram and the custom Whisper
//! server). An entry is a named Whisper-compatible endpoint (this PC, the LAN or the internet)
//! with its model and its key; using it points the custom Whisper server engine at it, through
//! the same check of the address and the key as typing them in (`set_custom_whisper_key_and_url`).
//! It is not an engine of its own: the engine list, the consent and the VR panel stay as they are.
//!
//! An entry's key is kept in the secret store (`TRANSCRIPTION_CATALOG/<id>`), never in
//! `transcription_catalog.json` or `config.json`. When the store does not take it, the key is
//! held in memory for this run, reported and tried again, as a setting's key is (ADR-013,
//! `Config::keep_secret`); the entry records `key: false` until the store holds the key. The
//! routes carry `transcription_catalog`, so the process log masks their values (names,
//! addresses and keys: `log::SENSITIVE_ENDPOINT_MARKERS`). Nothing here logs them either.

use super::routes::{Builder, OPEN, WAIT};
use super::{Core, ok};
use crate::config::Kept;
use crate::errors::UiErrorCode;
use crate::net_policy::validate_api_url;
use crate::protocol::Reply;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use astarot_ops::downloads::Error;
use astarot_ops::downloads::transcription_catalog::{self as catalog, TranscriptionCatalog, codes};
use crate::config::keys;

/// The engine an entry points.
const ENGINE: &str = "Custom_Whisper";
/// A refusal with its status ([`crate::errors::refusal_status`]): 409 for a state that may pass
/// (`transcription_catalog_unusable`, `transcription_catalog_key_unreadable`, `codes::EXISTS`
/// and `codes::UNREADABLE`), 400 otherwise.
fn failure(code: &str) -> Reply {
    Reply::status(crate::errors::refusal_status(code), json!({ "error_code": code }))
}

fn code_of(error: Error) -> &'static str {
    error.code().unwrap_or(codes::WRITE_FAILED)
}

/// The secret store entry of an entry's key.
fn key_entry(id: &str) -> String {
    format!("TRANSCRIPTION_CATALOG/{id}")
}

impl Core {
    fn transcription_catalog(&self) -> &Arc<TranscriptionCatalog> {
        &self.ops().transcription_catalog
    }

    /// `{api: [...], protocols}` and `error_code` when the user's file cannot be read. Every
    /// entry has `origin: "user"`, `key_in_memory` (the store did not take its key yet) and
    /// `in_use` (the custom Whisper server engine points at it now).
    pub(crate) fn transcription_catalog_view(&self) -> Value {
        let config = self.config();
        let state = self.transcription_catalog().state();
        let url = config.read(keys::TRANSCRIPTION_CUSTOM_URL);
        let model = config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL);
        let keyed = config.read(keys::TRANSCRIPTION_AUTH_KEYS).has(ENGINE);
        let mut stored = config.catalog_key_probe();
        let api: Vec<Value> = state["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| {
                let mut item = entry.as_object().cloned().unwrap_or_default();
                let same_model = entry["model"] == "" || entry["model"] == model;
                item.insert("origin".into(), json!("user"));
                let id = entry["id"].as_str().unwrap_or_default();
                let slot = key_entry(id);
                let in_memory = config.secret_in_memory(&slot);
                // Recover a verified write whose second step (the catalog file) failed.
                if !in_memory && entry["has_key"] == false && stored(&slot) {
                    item.insert("has_key".into(), json!(true));
                    if self.transcription_catalog().set_key(id, true).is_err() {
                        self.step("Could not record the stored key in the transcription catalog");
                    }
                }
                item.insert("key_in_memory".into(), json!(in_memory));
                item.insert("in_use".into(), json!(keyed && entry["url"] == url.as_str() && same_model));
                Value::Object(item)
            })
            .collect();
        let mut view = Map::new();
        view.insert("api".into(), json!(api));
        view.insert("protocols".into(), json!(catalog::PROTOCOLS));
        if let Some(code) = state.get("error_code") {
            view.insert("error_code".into(), code.clone());
        }
        Value::Object(view)
    }

    /// Adds `{name, protocol, url, model, auth_key}`; the key goes to the secret store. When the
    /// store does not take it, the entry is added all the same and its key is held in memory for
    /// this run (reported through `/run/secret_store_failed` and tried again). Nothing is sent to
    /// the address: it is checked when the entry is used.
    fn register_transcription_entry(&self, data: &Value) -> Reply {
        let Some(mut request) = data.as_object().cloned() else { return failure(codes::INVALID) };
        let key = match request.remove("auth_key") {
            Some(Value::String(key)) => Some(key.trim().to_string()).filter(|k| !k.is_empty()),
            None | Some(Value::Null) => None,
            Some(_) => return failure(codes::INVALID),
        };
        // Whether the store holds the key: set once it does (below).
        request.insert("key".into(), json!(false));
        let row = match TranscriptionCatalog::normalize(&Value::Object(request)) {
            Ok(row) => row,
            Err(error) => return failure(code_of(error)),
        };
        if validate_api_url(row["url"].as_str().unwrap_or_default(), false).is_err() {
            return failure(codes::URL_INVALID);
        }
        let Some(key) = key else { return failure(UiErrorCode::TranscriptionCatalogKeyRequired.as_str()) };
        let catalog = self.transcription_catalog();
        let id = match catalog.add(row) {
            Ok((id, _)) => id,
            Err(error) => return failure(code_of(error)),
        };
        let (catalog, marked) = (Arc::clone(catalog), id.clone());
        // Recorded for the next start, once the store holds the key (now or later this run).
        let log = Arc::clone(&self.log);
        let on_stored = Box::new(move || {
            if catalog.set_key(&marked, true).is_err() {
                log.step("Could not record the stored key in the transcription catalog", None);
            }
        });
        if self.config().keep_secret(&key_entry(&id), &key, on_stored) == Kept::InMemory {
            self.step("Speech recognition catalog: the key store did not take an API entry's key; it is held in memory for this run");
        }
        ok(self.transcription_catalog_view())
    }

    /// Forgets `{id}` and its key. The custom Whisper server keeps what it points at.
    fn remove_transcription_entry(&self, data: &Value) -> Reply {
        let Some(id) = data.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("id")).and_then(Value::as_str) else {
            return failure(codes::INVALID);
        };
        if let Err(error) = self.transcription_catalog().remove(data) {
            return failure(code_of(error));
        }
        // Gone from memory now; from the store now or with the tries a deleted setting's key gets
        // (reported through `/run/secret_store_failed`).
        self.config().forget_secret(&key_entry(id));
        ok(self.transcription_catalog_view())
    }

    /// Uses `{id}`: the entry becomes the address, key and model of the custom Whisper server
    /// engine, once the address answers with the key. The engine selected does not change.
    fn use_transcription_entry(self: &Arc<Self>, data: &Value) -> Reply {
        let Some(id) = data.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("id")).and_then(Value::as_str) else {
            return failure(codes::INVALID);
        };
        let entry = match self.transcription_catalog().entry(id) {
            Ok(entry) => entry,
            Err(error) => return failure(code_of(error)),
        };
        if catalog::view(&entry)["status"] != "ok" {
            return failure(UiErrorCode::TranscriptionCatalogUnusable.as_str());
        }
        // The key held in memory when the store did not take it, else the store's.
        let key = match self.config().secret(&key_entry(id)) {
            Ok(Some(key)) => key,
            Ok(None) => return failure(UiErrorCode::TranscriptionCatalogKeyMissing.as_str()),
            // Locked or not answering: a temporary failure, not a missing key (ADR-013).
            Err(_) => return failure(UiErrorCode::TranscriptionCatalogKeyUnreadable.as_str()),
        };
        let used = self.set_custom_whisper_key_and_url(&json!({ "url": entry["url"], "auth_key": key }));
        if used.status != 200 {
            return failure(UiErrorCode::TranscriptionCatalogConnectFailed.as_str());
        }
        // The connection chose a model already (the saved one if listed, else the first); the
        // entry's model replaces it when the endpoint lists it.
        let model = entry["model"].as_str().unwrap_or_default();
        let Some(listed) = self.choose_entry_model(model, &used.result) else {
            return ok(self.transcription_catalog_view());
        };
        if listed && !model.is_empty() {
            self.notify("selected_custom_whisper_model", json!(model));
        }
        let mut view = self.transcription_catalog_view();
        if !listed {
            view["warning"] = json!(UiErrorCode::TranscriptionCatalogModelNotListed.as_str());
        }
        ok(view)
    }

    /// Chooses an entry's `model` (empty for none) on the custom Whisper server it was just
    /// connected with, `used` (`{"url", "auth_key"}`): whether the server lists it. Under the
    /// credential lock, and only while `used` is still the saved address and key: another change
    /// of the custom server since then brought its own list, which the entry's model is not
    /// checked against (`docs/spec/atomicity.md`, AR-01, RV-12). `None` then, and nothing is
    /// chosen; the catalog's view says the entry is not in use.
    fn choose_entry_model(&self, model: &str, used: &Value) -> Option<bool> {
        let config = self.config();
        let _guard = self.credential_lock.lock().unwrap();
        let saved = json!({
            "url": config.read_json(keys::TRANSCRIPTION_CUSTOM_URL),
            "auth_key": config.read(keys::TRANSCRIPTION_AUTH_KEYS).get("Custom_Whisper"),
        });
        if saved != *used {
            return None;
        }
        Some(
            model.is_empty()
                || (config.read_json(keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST).as_array().is_some_and(|list| list.contains(&json!(model)))
                    && config.write_json(keys::SELECTED_CUSTOM_WHISPER_MODEL, json!(model)).is_ok()),
        )
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.with("/get/data/transcription_catalog", OPEN, |core, _| ok(core.transcription_catalog_view()));
    b.with("/run/register_transcription_catalog_entry", WAIT, |core, data| core.register_transcription_entry(data));
    b.with("/run/remove_transcription_catalog_entry", WAIT, |core, data| core.remove_transcription_entry(data));
    b.with("/run/use_transcription_catalog_entry", WAIT, |core, data| core.use_transcription_entry(data));
}

#[cfg(test)]
mod tests {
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

    // RV-12 (`docs/spec/atomicity.md`): using an entry connects the custom Whisper server with its
    // address and key, then chooses the entry's model. A key typed in, or another entry used, in
    // between brought its own server and list: the entry's model is not chosen against them. The
    // choice also waits for the credential lock, under which those changes write the list.
    #[test]
    fn an_entry_s_model_is_chosen_only_on_the_server_it_connected_and_under_the_credential_lock() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let config = core.config();
        let url = "http://127.0.0.1:9/v1";
        config.write_json(keys::TRANSCRIPTION_CUSTOM_URL, json!(url)).unwrap();
        config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, "Custom_Whisper", Some("newer-key")).unwrap();
        config.store_json(keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST, json!(["small", "large"]));
        config.store_json(keys::SELECTED_CUSTOM_WHISPER_MODEL, json!("small"));

        // Connected with another key than the one saved now: nothing is chosen.
        assert_eq!(core.choose_entry_model("large", &json!({ "url": url, "auth_key": "entry-key" })), None);
        assert_eq!(config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL), json!("small"));
        // Connected with another address: nothing is chosen either.
        assert_eq!(core.choose_entry_model("large", &json!({ "url": "http://127.0.0.1:8/v1", "auth_key": "newer-key" })), None);
        assert_eq!(config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL), json!("small"));

        // The saved server: the choice waits while the credential lock is held, and is checked
        // against the list as it is once the lock is free.
        let used = json!({ "url": url, "auth_key": "newer-key" });
        let guard = core.credential_lock.lock().unwrap();
        let (told, chosen) = mpsc::channel();
        let chooser = {
            let core = Arc::clone(&core);
            let used = used.clone();
            std::thread::spawn(move || told.send(core.choose_entry_model("large", &used)).unwrap())
        };
        wait_until_asked(&core, &chooser);
        config.store_json(keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST, json!(["small"]));
        drop(guard);
        assert_eq!(chosen.recv().unwrap(), Some(false), "chosen against the list before the lock");
        chooser.join().unwrap();
        assert_eq!(config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL), json!("small"));

        // A listed model on the saved server is chosen; no model keeps the connection's choice.
        config.store_json(keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST, json!(["small", "large"]));
        assert_eq!(core.choose_entry_model("large", &used), Some(true));
        assert_eq!(config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL), json!("large"));
        assert_eq!(core.choose_entry_model("", &used), Some(true));
        assert_eq!(config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL), json!("large"));
    }
}
