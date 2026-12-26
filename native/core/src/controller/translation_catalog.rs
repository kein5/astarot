//! The translation catalog (#413): what translates, in two groups, with the entries the app
//! ships and the ones the user adds side by side.
//!
//! - **engine**: models that run on an inference engine on this PC. The built-in weights and
//!   the engine entries the user added (`astarot_ops::downloads::translation_catalog`). An engine
//!   entry is a local translation weight named `user:<id>`, chosen like any other weight. The
//!   folders in `<data>/translation-models/` that earlier versions listed are not (#597); the
//!   view says only whether that folder holds one (`retired_folder_used`).
//! - **api**: the providers the core calls (DeepL, Google Cloud, Papago, the LLM APIs, LM
//!   Studio, Ollama and the OpenAI-compatible endpoint), and the API entries the user added. An
//!   API entry is a named OpenAI-compatible endpoint (this PC, the LAN or the internet); using it
//!   points the OpenAI-compatible engine at it, through the same check of the address and the
//!   key as typing them in.
//!
//! An API entry's key is kept in the secret store (`TRANSLATION_CATALOG/<id>`), never in
//! `translation_catalog.json` or `config.json`. When the store does not take it, the key is held
//! in memory for this run, reported and tried again, as a setting's key is (ADR-013,
//! `Config::keep_secret`); the entry records `key: false` until the store holds the key. The
//! routes carry `translation_catalog`, so the process log masks their values (names, folders,
//! addresses and keys: `log::SENSITIVE_ENDPOINT_MARKERS`). Nothing here logs them either.

use super::languages::LOCAL_ENGINE;
use super::routes::{Builder, OPEN, WAIT};
use super::translation_registry as registry;
use super::{Core, ok};
use crate::config::Kept;
use crate::errors::UiErrorCode;
use crate::net_policy::validate_api_url;
use crate::protocol::Reply;
use crate::protocol::input::WeightChoice;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use astarot_ops::downloads::Error;
use astarot_ops::downloads::translation_catalog::{self as catalog, TranslationCatalog, codes};
use astarot_translation::providers::{Provider, openai_compatible};
use crate::config::keys;

/// The engine the API entries switch.
const COMPATIBLE_ENGINE: &str = "OpenAI_Compatible";
/// A refusal with its status ([`crate::errors::refusal_status`]): 409 for a state that may pass
/// (`translation_catalog_in_use`, `translation_catalog_unusable`,
/// `translation_catalog_key_unreadable` and `codes::EXISTS`), 400 otherwise.
fn failure(code: &str) -> Reply {
    Reply::status(crate::errors::refusal_status(code), json!({ "error_code": code }))
}

fn code_of(error: Error) -> &'static str {
    error.code().unwrap_or(codes::WRITE_FAILED)
}

/// The secret store entry of an API entry's key.
fn key_entry(id: &str) -> String {
    format!("TRANSLATION_CATALOG/{id}")
}

/// The runtimes this build can run: `onnx` with the `onnx-translation` feature, and `llamacpp`
/// where llama.cpp's server can be set up (Windows and Linux on x86-64, ADR-015), as each
/// registered runtime says ([`super::translation_registry`]).
fn runtimes() -> Vec<&'static str> {
    catalog::RUNTIMES.into_iter().filter(|name| (registry::runtime(name).offered)()).collect()
}

/// Checks an engine entry's folder or file before it is added, as its runtime does (`onnx`: the
/// folder holds a model with a language the entry offers; `llamacpp`: the file is a Gemma 3 GGUF
/// file).
fn inspect_engine(row: &Value) -> Result<(), &'static str> {
    (registry::runtime(row["runtime"].as_str().unwrap_or_default()).inspect)(row)
}

fn entry_weight(id: &str) -> String {
    format!("user:{id}")
}

impl Core {
    fn translation_catalog(&self) -> &Arc<TranslationCatalog> {
        &self.ops().translation_catalog
    }

    /// `{engine: [...], api: [...], runtimes, protocols, retired_folder_used}` and `error_code`
    /// when the user's file cannot be read. Every item has `origin`: `builtin` (shipped) or
    /// `user` (an entry the user added). `retired_folder_used` says whether
    /// `<data>/translation-models/` holds a folder, so that the page can point earlier users
    /// to the add form; never which.
    pub(crate) fn translation_catalog_view(&self) -> Value {
        let config = self.config();
        let state = self.translation_catalog().state();
        let selected = config.read(keys::CTRANSLATE2_WEIGHT_TYPE);
        let present = config.read_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT);
        let weights = config.read_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST);
        let entries = state["entries"].as_array().cloned().unwrap_or_default();

        let mut engine: Vec<Value> = weights
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|weight| !weight.starts_with("user:"))
            .map(|weight| {
                json!({
                    "id": weight, "weight": weight, "origin": "builtin",
                    "name": weight, "runtime": registry::runtimes()[0].name,
                    "non_commercial": super::lifecycle::non_commercial(weight),
                    "available": present[weight] == true, "in_use": weight == selected,
                })
            })
            .collect();
        // A translation LLM also needs llama.cpp's server, which the user sets up apart.
        let servers = super::translation_llama::server(config.environment()).is_some();
        for entry in entries.iter().filter(|e| e["group"] == "engine") {
            let weight = entry_weight(entry["id"].as_str().unwrap_or_default());
            let mut item = entry.as_object().cloned().unwrap_or_default();
            item.insert("origin".into(), json!("user"));
            item.insert("available".into(), json!(present[&weight] == true));
            item.insert("in_use".into(), json!(weight == selected));
            item.insert("weight".into(), json!(weight));
            if entry["runtime"] == catalog::LLAMACPP {
                item.insert("server_ready".into(), json!(servers));
            }
            engine.push(Value::Object(item));
        }

        let status = config.read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS);
        let mut api: Vec<Value> = config
            .read_json(keys::SELECTABLE_TRANSLATION_ENGINE_LIST)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|engine| *engine != LOCAL_ENGINE)
            .map(|engine| {
                let local = Provider::from_engine(engine).is_some_and(Provider::local) || engine == COMPATIBLE_ENGINE;
                json!({
                    "id": engine, "origin": "builtin", "name": engine,
                    "kind": if local { "local_server" } else { "cloud" }, "available": status[engine] == true,
                })
            })
            .collect();
        let url = config.read(keys::OPENAI_COMPATIBLE_URL);
        let model = config.read_json(keys::SELECTED_OPENAI_COMPATIBLE_MODEL);
        let keyed = config.read(keys::AUTH_KEYS).has(COMPATIBLE_ENGINE);
        let mut stored = config.catalog_key_probe();
        for entry in entries.iter().filter(|e| e["group"] == "api") {
            let mut item = entry.as_object().cloned().unwrap_or_default();
            let same_model = entry["model"] == "" || entry["model"] == model;
            item.insert("origin".into(), json!("user"));
            // The store did not take the key: held until the app closes, and tried again.
            let id = entry["id"].as_str().unwrap_or_default();
            let slot = key_entry(id);
            let in_memory = config.secret_in_memory(&slot);
            // Recover a verified write whose second step (the catalog file) failed.
            if !in_memory && entry["has_key"] == false && stored(&slot) {
                item.insert("has_key".into(), json!(true));
                if self.translation_catalog().set_key(id, true).is_err() {
                    self.step("Could not record the stored key in the translation catalog");
                }
            }
            item.insert("key_in_memory".into(), json!(in_memory));
            // What the OpenAI-compatible engine points at now (keyed, or explicitly keyless on this PC / LAN).
            let keyless = entry["key_optional"] == true;
            let active = if keyless { !keyed && status[COMPATIBLE_ENGINE] == true } else { keyed };
            item.insert("in_use".into(), json!(active && entry["url"] == url.as_str() && same_model));
            api.push(Value::Object(item));
        }

        let mut view = Map::new();
        view.insert("engine".into(), json!(engine));
        view.insert("api".into(), json!(api));
        view.insert("runtimes".into(), json!(runtimes()));
        view.insert("protocols".into(), json!(catalog::PROTOCOLS));
        view.insert("retired_folder_used".into(), json!(super::translation::retired_folder_used(&config.environment().data_dir)));
        if let Some(code) = state.get("error_code") {
            view.insert("error_code".into(), code.clone());
        }
        Value::Object(view)
    }

    /// The local weights again after an engine entry came or went: the list the settings check
    /// `CTRANSLATE2_WEIGHT_TYPE` against, and which of them are on this PC.
    fn refresh_translation_weights(&self) {
        self.translation.refresh_local_models();
        let config = self.config();
        let env = config.environment();
        let ids = super::translation::weight_ids(env);
        // The folders are looked at first, outside the settings' lock. A built-in weight keeps
        // what start-up and the downloads found, read as the table is written: a download applied
        // while the folders were looked at stays marked (`docs/spec/atomicity.md`, AR-04, RV-09).
        let before = config.read_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT);
        let looked: Map<String, Value> = ids
            .iter()
            .filter(|id| id.starts_with("user:") || before.get(id.as_str()).is_none())
            .map(|id| {
                let present = (self.services().translation.weight_available)(id) || super::translation::default_weight_available(env, id);
                (id.clone(), json!(present))
            })
            .collect();
        config.store_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST, json!(ids));
        config.update(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT.name(), |now| {
            let dict: Map<String, Value> = ids
                .iter()
                .map(|id| {
                    let present = match (looked.get(id), now.get(id)) {
                        (Some(looked), _) if id.starts_with("user:") => looked.clone(),
                        (_, Some(now)) => json!(*now == true),
                        (Some(looked), None) => looked.clone(),
                        // Gone from the table meanwhile: what it said when this began.
                        (None, None) => json!(before[id] == true),
                    };
                    (id.clone(), present)
                })
                .collect();
            Value::Object(dict)
        });
    }

    /// Adds an entry. Engine: `{group, name, runtime, folder, languages?}` (`llamacpp`: `file` in
    /// place of `folder`, and `device?`). API: `{group, name,
    /// protocol, url, model, auth_key}`; the key goes to the secret store. When the store does
    /// not take it, the entry is added all the same and its key is held in memory for this run
    /// (reported through `/run/secret_store_failed` and tried again, as a setting's key is).
    fn register_translation_entry(&self, data: &Value) -> Reply {
        let Some(mut request) = data.as_object().cloned() else { return failure(codes::INVALID) };
        let api = request.get("group") == Some(&json!("api"));
        let key = if api {
            match request.remove("auth_key") {
                Some(Value::String(key)) => Some(key.trim().to_string()).filter(|k| !k.is_empty()),
                None | Some(Value::Null) => None,
                Some(_) => return failure(codes::INVALID),
            }
        } else {
            None
        };
        if api {
            // Whether the store holds the key: set once it does (below).
            request.insert("key".into(), json!(false));
            if key.is_none() {
                request.insert("key_optional".into(), json!(true));
            }
        }
        let row = match TranslationCatalog::normalize(&Value::Object(request)) {
            Ok(row) => row,
            Err(error) => return failure(code_of(error)),
        };
        if api {
            let url = row["url"].as_str().unwrap_or_default();
            if validate_api_url(url, false).is_err() {
                return failure(codes::URL_INVALID);
            }
            if key.is_none() && !openai_compatible::is_local(url) {
                return failure(UiErrorCode::TranslationCatalogKeyRequired.as_str());
            }
        } else if let Err(code) = inspect_engine(&row) {
            return failure(code);
        }
        let catalog = self.translation_catalog();
        let id = match catalog.add(row) {
            Ok((id, _)) => id,
            Err(error) => return failure(code_of(error)),
        };
        if let Some(key) = &key {
            let (catalog, marked) = (Arc::clone(catalog), id.clone());
            // Recorded for the next start, once the store holds the key (now or later this run).
            let log = Arc::clone(&self.log);
            let on_stored = Box::new(move || {
                if catalog.set_key(&marked, true).is_err() {
                    log.step("Could not record the stored key in the translation catalog", None);
                }
            });
            if self.config().keep_secret(&key_entry(&id), key, on_stored) == Kept::InMemory {
                self.step("Translation catalog: the key store did not take an API entry's key; it is held in memory for this run");
            }
        }
        if !api {
            self.refresh_translation_weights();
        }
        ok(self.translation_catalog_view())
    }

    /// Forgets `{id}`, and an API entry's key. The selected local model cannot be removed.
    fn remove_translation_entry(&self, data: &Value) -> Reply {
        let Some(id) = data.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("id")).and_then(Value::as_str) else {
            return failure(codes::INVALID);
        };
        if self.config().read(keys::CTRANSLATE2_WEIGHT_TYPE) == entry_weight(id) {
            return failure(UiErrorCode::TranslationCatalogInUse.as_str());
        }
        let removed = match self.translation_catalog().remove(data) {
            Ok((removed, _)) => removed,
            Err(error) => return failure(code_of(error)),
        };
        if removed["group"] == "api" {
            // Gone from memory now; from the store now or with the tries a deleted setting's key
            // gets (reported through `/run/secret_store_failed`).
            self.config().forget_secret(&key_entry(id));
        } else {
            self.refresh_translation_weights();
        }
        ok(self.translation_catalog_view())
    }

    /// Uses `{id}`: an engine entry becomes the local model; an API entry becomes the address,
    /// key and model of the OpenAI-compatible engine, once the address answers with the key.
    fn use_translation_entry(&self, data: &Value) -> Reply {
        let Some(id) = data.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("id")).and_then(Value::as_str) else {
            return failure(codes::INVALID);
        };
        let entry = match self.translation_catalog().entry(id) {
            Ok(entry) => entry,
            Err(error) => return failure(code_of(error)),
        };
        if catalog::view(&entry)["status"] != "ok" {
            return failure(UiErrorCode::TranslationCatalogUnusable.as_str());
        }
        if entry["group"] == "engine" {
            let weight = entry_weight(id);
            self.refresh_translation_weights();
            if self.config().read_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT)[&weight] != true {
                return failure(UiErrorCode::TranslationCatalogUnusable.as_str());
            }
            if self.set_weight_type(WeightChoice { weight: weight.to_string(), accepted: false }).status != 200 {
                return failure(UiErrorCode::TranslationCatalogUseFailed.as_str());
            }
            return ok(self.translation_catalog_view());
        }
        // The key held in memory when the store did not take it, else the store's.
        // Only an API entry explicitly registered without a key (`key_optional: true`) on a
        // local/LAN URL connects keyless (ADR-030); a keyed entry whose key failed to persist to
        // the OS store still reports `translation_catalog_key_missing`.
        let url = entry["url"].as_str().unwrap_or_default();
        let keyless = entry["key_optional"] == true;
        let used = match self.config().secret(&key_entry(id)) {
            Ok(Some(key)) => self.set_compatible_key_and_url(&json!({ "url": url, "auth_key": key })),
            Ok(None) if keyless && openai_compatible::is_local(url) => self.set_compatible_url_keyless(url),
            Ok(None) => return failure(UiErrorCode::TranslationCatalogKeyMissing.as_str()),
            // Locked or not answering: a temporary failure, not a missing key (ADR-013).
            Err(_) => return failure(UiErrorCode::TranslationCatalogKeyUnreadable.as_str()),
        };
        if used.status != 200 {
            return failure(UiErrorCode::TranslationCatalogConnectFailed.as_str());
        }
        // The connection chose a model already (the saved one if listed, else the first); the
        // entry's model replaces it when the endpoint lists it.
        let model = entry["model"].as_str().unwrap_or_default();
        let Some(listed) = self.choose_compatible_entry_model(model, &used.result) else {
            return ok(self.translation_catalog_view());
        };
        if listed && !model.is_empty() {
            self.notify("selected_openai_compatible_model", json!(model));
        }
        let mut view = self.translation_catalog_view();
        if !listed {
            view["warning"] = json!(UiErrorCode::TranslationCatalogModelNotListed.as_str());
        }
        ok(view)
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    // Asked again when the page opens and after llama.cpp's server was set up: which entries can
    // run follows the files and the server, so the list is found again first.
    b.with("/get/data/translation_catalog", OPEN, |core, _| {
        core.refresh_translation_weights();
        ok(core.translation_catalog_view())
    });
    b.with("/run/register_translation_catalog_entry", WAIT, |core, data| core.register_translation_entry(data));
    b.with("/run/remove_translation_catalog_entry", WAIT, |core, data| core.remove_translation_entry(data));
    b.with("/run/use_translation_catalog_entry", WAIT, |core, data| core.use_translation_entry(data));
}

#[cfg(test)]
mod tests {
    use crate::config::{Config, Environment, Platform, keys};
    use crate::controller::{Core, Services};
    use crate::dispatch::Output;
    use crate::log::Log;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    struct Silent;

    impl Output for Silent {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    // RV-09 (`docs/spec/atomicity.md`): the refresh after a catalog entry came or went read the
    // table of the weights on this PC, looked at the folders, and wrote the table back from what
    // it had read. A translation model whose download was applied while the folders were looked
    // at was marked downloaded and then not any more. The stand-in for the folders applies such a
    // download (as `translation_model_downloaded` writes it) the first time it is asked.
    #[test]
    fn a_download_applied_while_the_folders_are_looked_at_stays_marked() {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().join("app"),
            data_dir: dir.path().join("data"),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        let ids = crate::controller::translation::weight_ids(config.environment());
        let downloaded = ids.iter().find(|id| !id.starts_with("user:")).expect("a built-in weight").clone();
        let applied = Arc::new(Mutex::new(false));
        let mut services = Services::default();
        let (shared, marked, weight) = (Arc::clone(&config), Arc::clone(&applied), downloaded.clone());
        services.translation.weight_available = Arc::new(move |_| {
            let mut applied = marked.lock().unwrap();
            if !*applied {
                *applied = true;
                shared.update(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT.name(), |weights| {
                    let mut weights = weights.clone();
                    weights[weight.as_str()] = json!(true);
                    weights
                });
            }
            false
        });
        let core = Core::new(config, Arc::new(Log::disabled()), Arc::new(Silent), services);
        // No weight is known yet, so the refresh looks at the folder of each.
        core.config().store_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT, json!({}));

        core.refresh_translation_weights();

        assert!(*applied.lock().unwrap(), "the folders were looked at");
        let weights = core.config().read_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT);
        assert_eq!(weights[downloaded.as_str()], json!(true), "the applied download was unmarked: {weights}");
        for id in ids.iter().filter(|id| **id != downloaded) {
            assert_eq!(weights[id.as_str()], json!(false), "{id}: {weights}");
        }
    }
}
