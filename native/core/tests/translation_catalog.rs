//! The translation catalog through the IPC surface (#413): the two groups (inference engines
//! and APIs), the built-in entries next to the user's, and adding, using and removing an entry
//! of each group. The OpenAI-compatible endpoint is a stand-in on a loopback port
//! (`astarot_translation::fake`); the engine models are folders of tiny fake files, as in
//! `translation_models.rs`. The OS credential store the keys go to is in memory, as in
//! `secret_store.rs`: the PC's own is never touched. Nothing leaves this PC.

mod common;

use common::{Setup, Ui};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use astarot_core::config::secrets::{FILE_NAME, Faults, MemoryStore};
use astarot_core::controller::Services;
use astarot_translation::fake::FakeProviders;
use astarot_translation::providers::Endpoints;

const FILES: [(&str, &str); 4] = [("encoder.onnx", "a"), ("decoder.onnx", "b"), ("tokenizer.json", "c"), ("vocab.json", "d")];

fn sha(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn write_model(dir: &Path, family: &str, languages: &[&str]) {
    let files: serde_json::Map<String, Value> =
        FILES.iter().map(|(name, content)| (name.to_string(), json!({"size": content.len(), "sha256": sha(content.as_bytes())}))).collect();
    let manifest = json!({
        "schema": 2, "name": "test", "family": family, "license": "MIT", "variant": "int8",
        "encoder": "encoder.onnx", "decoder": "decoder.onnx",
        "decoder_layers": 2, "decoder_attention_heads": 4, "hidden_size": 16,
        "decoder_start_token": "</s>", "end_token": "</s>", "unknown_token": "<unk>",
        "language_token": "__{}__", "languages": languages,
        "beam_size": 2, "max_input_length": 1024, "max_decoding_length": 256,
        "files": files,
    });
    std::fs::create_dir_all(dir).unwrap();
    for (name, content) in FILES {
        std::fs::write(dir.join(name), content).unwrap();
    }
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
}

fn start_in(dir: &Path, services: Services) -> Ui {
    let ui = Ui::with(Setup { services, dir: Some(dir.to_path_buf()), ..Setup::default() });
    ui.ready();
    ui
}

fn process_log(ui: &Ui) -> String {
    ui.flush_log();
    std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default()
}

fn refused(ui: &Ui, endpoint: &str, data: Value) -> (u64, String) {
    let answer = ui.request(endpoint, Some(data));
    (answer["status"].as_u64().unwrap_or_default(), answer["result"]["error_code"].as_str().unwrap_or_default().to_string())
}

fn user_entries(catalog: &Value, group: &str) -> Vec<Value> {
    catalog[group].as_array().unwrap().iter().filter(|e| e["origin"] == "user").cloned().collect()
}

/// The app's key store over `secrets.json`, with `vault` standing in for the OS credential store,
/// and the providers at `fake`.
fn api_services(fake: &FakeProviders, vault: &Arc<MemoryStore>) -> Services {
    Setup::default().services.with(|s| { s.translation.endpoints = Endpoints::all_at(&fake.url()); s.secret_store = vault.system_source(); })
}

/// An API entry's key in the stand-in OS store, under the id `secrets.json` gives this settings
/// folder.
fn in_vault(vault: &MemoryStore, dir: &Path, id: &str) -> Option<String> {
    let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE_NAME)).unwrap()).unwrap();
    let scope = file["store_id"].as_str().expect("an id once a key is kept");
    vault.get(&MemoryStore::scoped(scope, &format!("TRANSLATION_CATALOG/{id}")))
}

#[test]
fn an_api_entry_keeps_its_key_in_the_store_and_switches_the_compatible_engine() {
    let fake = FakeProviders::start();
    fake.key("/compatible/v1", "lan-key").models("/compatible/v1", &["mistral", "qwen"]);
    let vault = MemoryStore::new();
    let temp = tempfile::tempdir().unwrap();
    let ui = start_in(temp.path(), api_services(&fake, &vault));
    let url = fake.url_of("/compatible/v1");

    // The built-in entries of both groups, told apart from the user's by `origin`.
    let catalog = ui.ok("/get/data/translation_catalog", None);
    let builtin = |group: &str, id: &str| catalog[group].as_array().unwrap().iter().find(|e| e["id"] == id).cloned().unwrap_or_default();
    assert_eq!(builtin("engine", "m2m100_418M-ct2-int8")["origin"], "builtin");
    assert_eq!(builtin("engine", "nllb-200-distilled-600M-ct2-int8")["non_commercial"], true);
    assert_eq!(builtin("api", "DeepL_API")["kind"], "cloud");
    assert_eq!(builtin("api", "Ollama")["kind"], "local_server");
    assert!(builtin("api", "CTranslate2").is_null(), "the local engine is not an API");
    assert_eq!(catalog["protocols"], json!(["openai_compatible"]));
    assert!(user_entries(&catalog, "api").is_empty());

    let request = |name: &str, url: &str, key: Value| json!({ "group": "api", "name": name, "protocol": "openai_compatible", "url": url, "model": "qwen", "auth_key": key });
    let register = "/run/register_translation_catalog_entry";
    // Public HTTPS API entries still require a key; local/LAN entries may omit one (ADR-030).
    assert_eq!(refused(&ui, register, request("Cloud", "https://api.example.com/v1", Value::Null)), (400, "translation_catalog_key_required".into()));
    // Plain HTTP only to this PC and the LAN, as for the OpenAI-compatible engine.
    assert_eq!(refused(&ui, register, request("LAN", "http://example.com/v1", json!("lan-key"))), (400, "translation_catalog_url_invalid".into()));
    assert_eq!(refused(&ui, register, json!({ "group": "api", "name": "x" })), (400, "translation_catalog_invalid".into()));

    let catalog = ui.ok(register, Some(request("LAN server", &url, json!(" lan-key "))));
    let entry = user_entries(&catalog, "api")[0].clone();
    assert_eq!((entry["name"].clone(), entry["has_key"].clone(), entry["in_use"].clone()), (json!("LAN server"), json!(true), json!(false)));
    assert_eq!(entry["key_in_memory"], false, "the store took it");
    assert!(ui.on(0, "/run/secret_store_failed").is_empty());
    let id = entry["id"].as_str().unwrap().to_string();
    let store = ui.backend.core().config().secret_store();
    assert_eq!(store.read(&format!("TRANSLATION_CATALOG/{id}")).unwrap().as_deref(), Some("lan-key"));
    // In the OS store under this settings folder's id, and in no file.
    assert_eq!(in_vault(&vault, temp.path(), &id).as_deref(), Some("lan-key"));
    // Simulate a catalog write lost after the vault accepted the key.
    let path = temp.path().join("translation_catalog.json");
    let read = || serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap();
    let mut stale = read();
    stale["entries"][0]["key"] = json!(false);
    std::fs::write(&path, serde_json::to_vec(&stale).unwrap()).unwrap();
    ui.ok("/get/data/translation_catalog", None);
    assert_eq!(read()["entries"][0]["key"], true);
    for file in ["translation_catalog.json", FILE_NAME] {
        let text = std::fs::read_to_string(temp.path().join(file)).unwrap();
        assert!(!text.contains("lan-key"), "the key stays out of {file}");
    }
    assert_eq!(refused(&ui, register, request("LAN server", &url, json!("lan-key"))), (409, "translation_catalog_exists".into()));

    // Using it checks the address with the key, then points the compatible engine at it.
    let before_use = ui.on(0, "/run/selected_openai_compatible_model").len();
    let catalog = ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": id })));
    assert_eq!(user_entries(&catalog, "api")[0]["in_use"], true);
    assert!(catalog.get("warning").is_none(), "{catalog}");
    assert_eq!(ui.ok("/get/data/openai_compatible_url", None), json!(url));
    assert_eq!(ui.ok("/get/data/selected_openai_compatible_model", None), "qwen");
    let pushed: Vec<Value> = ui.on(0, "/run/selected_openai_compatible_model").into_iter().skip(before_use).map(|line| line["result"].clone()).collect();
    assert_eq!(pushed.last(), Some(&json!("qwen")), "the UI is notified of the entry's selected model: {pushed:?}");
    let compatible = catalog["api"].as_array().unwrap().iter().find(|e| e["id"] == "OpenAI_Compatible").cloned().unwrap();
    assert_eq!((compatible["origin"].clone(), compatible["available"].clone()), (json!("builtin"), json!(true)));

    // A model the endpoint does not list: switched, with a warning, on another model.
    let other = ui.ok(register, Some(json!({ "group": "api", "name": "Other", "protocol": "openai_compatible", "url": url, "model": "gone", "auth_key": "lan-key" })));
    let other_id = user_entries(&other, "api")[1]["id"].as_str().unwrap().to_string();
    let before_other = ui.on(0, "/run/selected_openai_compatible_model").len();
    let catalog = ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": other_id })));
    assert_eq!(catalog["warning"], "translation_catalog_model_not_listed");
    let pushed_other: Vec<Value> = ui.on(0, "/run/selected_openai_compatible_model").into_iter().skip(before_other).map(|line| line["result"].clone()).collect();
    assert_eq!(pushed_other, vec![json!("qwen")], "an unlisted model is not pushed as selected: {pushed_other:?}");

    // An entry without a model keeps the connection's model and does not push an empty choice.
    let any_model = ui.ok(register, Some(json!({ "group": "api", "name": "Any model", "protocol": "openai_compatible", "url": url, "model": "", "auth_key": "lan-key" })));
    let any_id = user_entries(&any_model, "api")[2]["id"].as_str().unwrap().to_string();
    let before_any = ui.on(0, "/run/selected_openai_compatible_model").len();
    let catalog = ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": any_id })));
    assert!(catalog.get("warning").is_none(), "{catalog}");
    let pushed_any: Vec<Value> = ui.on(0, "/run/selected_openai_compatible_model").into_iter().skip(before_any).map(|line| line["result"].clone()).collect();
    assert_eq!(pushed_any, vec![json!("qwen")], "an empty entry model does not push an empty choice: {pushed_any:?}");

    // Removing forgets the entry and its key, and leaves the engine as it is.
    let catalog = ui.ok("/run/remove_translation_catalog_entry", Some(json!({ "id": id })));
    assert_eq!(user_entries(&catalog, "api").len(), 2);
    assert_eq!(store.read(&format!("TRANSLATION_CATALOG/{id}")).unwrap(), None);
    assert_eq!(in_vault(&vault, temp.path(), &id), None);
    assert_eq!(ui.ok("/get/data/openai_compatible_url", None), json!(url));
    assert_eq!(refused(&ui, "/run/use_translation_catalog_entry", json!({ "id": id })), (400, "translation_catalog_unknown".into()));

    let log = process_log(&ui);
    for secret in ["lan-key", "LAN server"] {
        let leaks: Vec<&str> = log.lines().filter(|line| line.contains(secret)).collect();
        assert!(leaks.is_empty(), "{secret} reached the log: {leaks:?}");
    }
    // The address is masked in the catalog's own lines (`/get/data/openai_compatible_url`
    // logs it, as it always did).
    let leaks: Vec<&str> = log.lines().filter(|line| line.contains("translation_catalog") && line.contains("/compatible/v1")).collect();
    assert!(leaks.is_empty(), "{leaks:?}");
    ui.stop();
}

/// `{id, has_key, key_in_memory}` of the user's API entries.
fn api_keys(catalog: &Value) -> Vec<(String, Value, Value)> {
    user_entries(catalog, "api").iter().map(|e| (e["id"].as_str().unwrap().to_string(), e["has_key"].clone(), e["key_in_memory"].clone())).collect()
}

/// The `key` flag `translation_catalog.json` holds for `id`.
fn key_flag(dir: &Path, id: &str) -> Value {
    let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("translation_catalog.json")).unwrap()).unwrap();
    file["entries"].as_array().unwrap().iter().find(|e| e["id"] == id).map(|e| e["key"].clone()).unwrap_or_default()
}

/// The key store failures reported for `entry` (`/run/secret_store_failed`).
fn store_failures(ui: &Ui, entry: &str) -> Vec<Value> {
    ui.on(0, "/run/secret_store_failed")
        .into_iter()
        .filter(|line| line["result"]["data"]["entries"].as_array().is_some_and(|e| e.iter().any(|e| e == entry)))
        .collect()
}

/// No file of the settings folder and no line of the log holds `secret`.
fn nowhere(dir: &Path, ui: &Ui, secret: &str) {
    for file in ["translation_catalog.json", FILE_NAME, "config.json"] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
        assert!(!text.contains(secret), "{secret} reached {file}");
    }
    assert!(!process_log(ui).contains(secret), "{secret} reached the log");
}

#[test]
fn an_api_entry_whose_key_the_os_store_does_not_take_keeps_it_in_memory_for_the_run() {
    // A locked keyring, and an OS store that is not there (Linux without a Secret Service).
    let fake = FakeProviders::start();
    fake.key("/compatible/v1", "lan-key").models("/compatible/v1", &["qwen", "llama"]);
    let url = fake.url_of("/compatible/v1");
    for faults in [Faults { locked: true, ..Faults::default() }, Faults { unavailable: true, ..Faults::default() }] {
        let reason = if faults.locked { "locked" } else { "unavailable" };
        let vault = MemoryStore::new();
        vault.set_faults(faults);
        let temp = tempfile::tempdir().unwrap();
        let ui = start_in(temp.path(), api_services(&fake, &vault));
        let config = Arc::clone(ui.backend.core().config());

        // Added all the same: the key is held in memory, and the failure is reported as a
        // setting's key is (ADR-013), naming the entry and not the key.
        let request = |name: &str, model: &str| json!({ "group": "api", "name": name, "protocol": "openai_compatible", "url": url, "model": model, "auth_key": "lan-key" });
        let catalog = ui.ok("/run/register_translation_catalog_entry", Some(request("LAN server", "qwen")));
        let [(id, has_key, in_memory)] = api_keys(&catalog).try_into().unwrap();
        assert_eq!((has_key, in_memory), (json!(false), json!(true)), "{faults:?}");
        let entry = format!("TRANSLATION_CATALOG/{id}");
        let failures = store_failures(&ui, &entry);
        assert_eq!(failures.len(), 1, "{faults:?}");
        let data = &failures[0]["result"]["data"];
        assert_eq!((data["operation"].clone(), data["reason"].clone()), (json!("write"), json!(reason)), "{faults:?}: {data}");
        assert_eq!(failures[0]["status"], 400);
        assert_eq!(key_flag(temp.path(), &id), false, "{faults:?}: the file does not claim a stored key");
        assert!(vault.snapshot().is_empty(), "{faults:?}");
        nowhere(temp.path(), &ui, "lan-key");

        // Usable for the run: the key held in memory switches the compatible engine.
        ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": id })));
        assert_eq!(ui.ok("/get/data/openai_compatible_url", None), json!(url), "{faults:?}");

        // Removing an entry whose key is in memory drops the key there too.
        let other = ui.ok("/run/register_translation_catalog_entry", Some(request("Other", "llama")));
        let other_id = api_keys(&other)[1].0.clone();
        let other_entry = format!("TRANSLATION_CATALOG/{other_id}");
        assert!(config.secret_in_memory(&other_entry));
        ui.ok("/run/remove_translation_catalog_entry", Some(json!({ "id": other_id })));
        assert!(!config.secret_in_memory(&other_entry), "{faults:?}");
        assert_eq!(config.secret(&other_entry), Ok(None), "{faults:?}");

        // Once the store answers, the next try keeps the key there and the entry says so.
        vault.set_faults(Faults::default());
        config.save_now();
        assert_eq!(in_vault(&vault, temp.path(), &id).as_deref(), Some("lan-key"), "{faults:?}");
        assert_eq!(in_vault(&vault, temp.path(), &other_id), None, "{faults:?}: the removed entry's key is not kept");
        assert_eq!(api_keys(&ui.ok("/get/data/translation_catalog", None)), [(id.clone(), json!(true), json!(false))], "{faults:?}");
        assert_eq!(key_flag(temp.path(), &id), true, "{faults:?}");
        assert_eq!(store_failures(&ui, &entry).len(), 1, "{faults:?}: reported once");
        nowhere(temp.path(), &ui, "lan-key");
        assert!(!process_log(&ui).contains("LAN server"), "{faults:?}: the name reached the log");
        ui.stop();
    }
}

#[test]
fn a_key_held_in_memory_is_gone_after_a_restart_and_the_entry_says_so() {
    let fake = FakeProviders::start();
    fake.key("/compatible/v1", "lan-key").models("/compatible/v1", &["qwen"]);
    let url = fake.url_of("/compatible/v1");
    let vault = MemoryStore::new();
    vault.set_faults(Faults { locked: true, ..Faults::default() });
    let temp = tempfile::tempdir().unwrap();
    let ui = start_in(temp.path(), api_services(&fake, &vault));
    let request = json!({ "group": "api", "name": "LAN server", "protocol": "openai_compatible", "url": url, "model": "qwen", "auth_key": "lan-key" });
    let id = api_keys(&ui.ok("/run/register_translation_catalog_entry", Some(request)))[0].0.clone();
    // The store is still locked when the app closes: the last try fails too.
    ui.ok("/run/shutdown", None);
    ui.stop();
    assert!(vault.snapshot().is_empty());
    for file in ["translation_catalog.json", FILE_NAME, "config.json"] {
        assert!(!std::fs::read_to_string(temp.path().join(file)).unwrap_or_default().contains("lan-key"), "no plain-text copy in {file}");
    }

    // Started again, with the store working: the entry stays, without a key.
    vault.set_faults(Faults::default());
    let ui = start_in(temp.path(), api_services(&fake, &vault));
    assert_eq!(api_keys(&ui.ok("/get/data/translation_catalog", None)), [(id.clone(), json!(false), json!(false))]);
    assert_eq!(refused(&ui, "/run/use_translation_catalog_entry", json!({ "id": id })), (400, "translation_catalog_key_missing".into()));
    let catalog = ui.ok("/run/remove_translation_catalog_entry", Some(json!({ "id": id })));
    assert!(user_entries(&catalog, "api").is_empty());
    nowhere(temp.path(), &ui, "lan-key");
    ui.stop();
}

#[test]
fn a_key_store_that_cannot_be_read_now_is_not_taken_for_a_missing_key() {
    let fake = FakeProviders::start();
    fake.key("/compatible/v1", "lan-key").models("/compatible/v1", &["qwen"]);
    let url = fake.url_of("/compatible/v1");
    let vault = MemoryStore::new();
    let temp = tempfile::tempdir().unwrap();
    let ui = start_in(temp.path(), api_services(&fake, &vault));
    let request = json!({ "group": "api", "name": "LAN server", "protocol": "openai_compatible", "url": url, "model": "qwen", "auth_key": "lan-key" });
    let id = api_keys(&ui.ok("/run/register_translation_catalog_entry", Some(request)))[0].0.clone();
    let before = ui.ok("/get/data/openai_compatible_url", None);

    // Locked, or not answering: the key may well be there, so nothing changes and the entry
    // is not called keyless (which would ask the user to remove it).
    for faults in [Faults { locked: true, ..Faults::default() }, Faults { unavailable: true, ..Faults::default() }] {
        vault.set_faults(faults);
        assert_eq!(refused(&ui, "/run/use_translation_catalog_entry", json!({ "id": id })), (409, "translation_catalog_key_unreadable".into()), "{faults:?}");
        assert_eq!(ui.ok("/get/data/openai_compatible_url", None), before, "{faults:?}");
        assert_eq!(api_keys(&ui.ok("/get/data/translation_catalog", None)), [(id.clone(), json!(true), json!(false))], "{faults:?}");
    }
    vault.set_faults(Faults::default());
    ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": id })));
    assert_eq!(ui.ok("/get/data/openai_compatible_url", None), json!(url));
    nowhere(temp.path(), &ui, "lan-key");
    ui.stop();
}

#[cfg(feature = "onnx-translation")]
#[test]
fn an_engine_entry_is_a_local_weight_with_the_languages_it_offers() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let model = outside.path().join("my nllb");
    write_model(&model, "m2m100", &["en", "ja", "ko"]);
    let marian = outside.path().join("marian");
    write_model(&marian, "marian", &["en"]);
    // A model placed in the folder earlier versions read is not listed (#597).
    write_model(&temp.path().join("data").join("translation-models").join("old-folder-model"), "m2m100", &["en", "ja"]);
    let services = Setup::default().services.with(|s| s.ops.telemetry_forced_off = Arc::new(|| true));
    let ui = start_in(temp.path(), services);

    let catalog = ui.ok("/get/data/translation_catalog", None);
    let engine = catalog["engine"].as_array().unwrap();
    assert!(engine.iter().all(|e| e["origin"] == "builtin" && e["id"] != "custom:old-folder-model"), "{catalog}");
    assert_eq!(catalog["retired_folder_used"], true);
    // llama.cpp's server can be set up on Windows and Linux on x86-64 (ADR-015).
    assert_eq!(catalog["runtimes"], json!(["onnx", "llamacpp"]));

    let register = "/run/register_translation_catalog_entry";
    let request = |name: &str, folder: &Path, languages: Value| json!({ "group": "engine", "name": name, "runtime": "onnx", "folder": folder.to_string_lossy(), "languages": languages });
    assert_eq!(refused(&ui, register, request("Marian", &marian, json!([]))), (400, "translation_architecture_unsupported".into()));
    assert_eq!(refused(&ui, register, request("Nothing", &model, json!(["xx"]))), (400, "translation_languages_unknown".into()));
    assert_eq!(refused(&ui, register, request("Gone", &outside.path().join("gone"), json!([]))), (400, "translation_catalog_folder_missing".into()));
    assert_eq!(
        refused(&ui, register, json!({ "group": "engine", "name": "Gemma", "runtime": "gguf", "folder": model.to_string_lossy() })),
        (400, "translation_catalog_runtime_unsupported".into())
    );

    let catalog = ui.ok(register, Some(request("My NLLB", &model, json!(["ja", "en"]))));
    let entry = user_entries(&catalog, "engine")[0].clone();
    let id = entry["id"].as_str().unwrap().to_string();
    let weight = format!("user:{id}");
    assert_eq!((entry["weight"].clone(), entry["available"].clone(), entry["status"].clone()), (json!(weight), json!(true), json!("ok")));
    assert_eq!(ui.ok("/get/data/selectable_ctranslate2_weight_type_dict", None)[&weight], true);

    // Using it selects it as the local model; the languages are the ones the entry offers.
    let catalog = ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": id })));
    assert_eq!(user_entries(&catalog, "engine")[0]["in_use"], true);
    assert_eq!(ui.ok("/get/data/selected_ctranslate2_weight_type", None), json!(weight));
    let mut target = ui.ok("/get/data/selected_target_languages", None);
    target["1"]["1"] = json!({ "language": "Korean", "country": "South Korea", "enable": true });
    let mark = ui.send("/set/data/selected_target_languages", Some(target));
    ui.wait_endpoint(mark, "/set/data/selected_target_languages");
    let reset = ui.wait_endpoint(mark, "/run/translation_language_unsupported");
    assert_eq!(reset["result"]["data"]["languages"], json!(["Korean"]), "Korean is in the model but not offered");

    // The selected model cannot be removed; another one first.
    assert_eq!(refused(&ui, "/run/remove_translation_catalog_entry", json!({ "id": id })), (409, "translation_catalog_in_use".into()));
    ui.ok("/set/data/selected_ctranslate2_weight_type", Some(json!("m2m100_418M-ct2-int8")));
    let catalog = ui.ok("/run/remove_translation_catalog_entry", Some(json!({ "id": id })));
    assert!(user_entries(&catalog, "engine").is_empty());
    assert!(ui.ok("/get/data/selectable_ctranslate2_weight_type_dict", None).get(&weight).is_none());
    assert!(model.is_dir(), "the folder is left alone");

    let log = process_log(&ui);
    assert!(!log.contains("My NLLB") && !log.contains("my nllb"), "a name or folder reached the log");
    assert!(!log.contains("old-folder-model"), "the retired folder's model is not read: {log}");
    ui.stop();
}

/// A GGUF header that names `architecture`.
fn gguf(path: &Path, architecture: &str) {
    let mut data = b"GGUF".to_vec();
    data.extend(3u32.to_le_bytes());
    data.extend(0u64.to_le_bytes());
    data.extend(1u64.to_le_bytes());
    let key = "general.architecture";
    data.extend((key.len() as u64).to_le_bytes());
    data.extend(key.as_bytes());
    data.extend(8u32.to_le_bytes());
    data.extend((architecture.len() as u64).to_le_bytes());
    data.extend(architecture.as_bytes());
    std::fs::write(path, data).unwrap();
}

#[test]
fn a_translation_llm_entry_waits_for_llama_cpps_server() {
    use astarot_voice_conversion::runtime::{llama_server_name, llamacpp_runtime, version_of, Target};
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let services = Setup::default().services.with(|s| s.ops.telemetry_forced_off = Arc::new(|| true));
    let ui = start_in(temp.path(), services);
    let register = "/run/register_translation_catalog_entry";
    let request = |name: &str, file: &Path, device: &str| json!({ "group": "engine", "name": name, "runtime": "llamacpp", "file": file.to_string_lossy(), "languages": ["ja", "en"], "device": device });
    let qwen = outside.path().join("qwen3.gguf");
    gguf(&qwen, "qwen3");
    assert_eq!(refused(&ui, register, request("Qwen", &qwen, "auto")), (400, "translation_catalog_gguf_invalid".into()));
    let gemma = outside.path().join("translategemma-4b-it-Q4_K_M.gguf");
    gguf(&gemma, "gemma3");
    assert_eq!(refused(&ui, register, request("TG", &gemma, "cuda")), (400, "translation_catalog_device_invalid".into()));
    assert_eq!(refused(&ui, register, request("TG", &outside.path().join("gone.gguf"), "auto")), (400, "translation_catalog_file_missing".into()));

    // Added, but not usable until the server is set up: nothing is fetched or started.
    let catalog = ui.ok(register, Some(request("TranslateGemma 4B", &gemma, "auto")));
    let entry = user_entries(&catalog, "engine")[0].clone();
    let id = entry["id"].as_str().unwrap().to_string();
    assert_eq!((entry["runtime"].clone(), entry["device"].clone(), entry["status"].clone()), (json!("llamacpp"), json!("auto"), json!("ok")));
    assert_eq!((entry["available"].clone(), entry["server_ready"].clone()), (json!(false), json!(false)));
    assert_eq!(refused(&ui, "/run/use_translation_catalog_entry", json!({ "id": id })), (409, "translation_catalog_unusable".into()));
    assert!(!ui.dir.join("vc_runtimes").exists());

    // Once the runtime setup leaves a server, asking for the catalog again finds the entry usable.
    let target = Target::current().unwrap();
    let runtime = llamacpp_runtime(target);
    let folder = ui.dir.join("vc_runtimes").join(runtime.id);
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    for (_, name) in runtime.libraries.iter().flat_map(|l| &l.members) {
        std::fs::write(folder.join("lib").join(name), "library").unwrap();
    }
    std::fs::write(folder.join("lib").join(llama_server_name(target)), "server").unwrap();
    std::fs::write(folder.join("receipt.json"), json!({ "version": version_of(&runtime), "id": runtime.id }).to_string()).unwrap();
    let entry = user_entries(&ui.ok("/get/data/translation_catalog", None), "engine")[0].clone();
    assert_eq!((entry["available"].clone(), entry["server_ready"].clone()), (json!(true), json!(true)));
    // Using it selects the weight; the server starts only when translation needs it.
    ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": id })));
    assert_eq!(ui.ok("/get/data/selected_ctranslate2_weight_type", None), json!(format!("user:{id}")));
    let log = process_log(&ui);
    assert!(!log.contains("TranslateGemma 4B") && !log.contains("translategemma-4b-it"), "a name or file reached the log");
    ui.stop();
}

#[cfg(feature = "onnx-translation")]
#[test]
fn an_engine_entry_is_found_again_at_start_and_reported_when_its_folder_breaks() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let model = outside.path().join("mine");
    write_model(&model, "m2m100", &["en", "ja"]);
    let services = || Setup::default().services.with(|s| s.ops.telemetry_forced_off = Arc::new(|| true));
    let ui = start_in(temp.path(), services());
    let request = json!({ "group": "engine", "name": "Mine", "runtime": "onnx", "folder": model.to_string_lossy() });
    let id = user_entries(&ui.ok("/run/register_translation_catalog_entry", Some(request)), "engine")[0]["id"].as_str().unwrap().to_string();
    ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": id })));
    ui.stop();

    let ui = start_in(temp.path(), services());
    assert_eq!(ui.ok("/get/data/selected_ctranslate2_weight_type", None), json!(format!("user:{id}")));
    ui.stop();

    // A file the manifest lists is gone: the entry stays, the weight is not offered, and the
    // setting falls back to the default model.
    std::fs::remove_file(model.join("vocab.json")).unwrap();
    let ui = start_in(temp.path(), services());
    assert_eq!(ui.ok("/get/data/selected_ctranslate2_weight_type", None), "m2m100_418M-ct2-int8");
    let entry = user_entries(&ui.ok("/get/data/translation_catalog", None), "engine")[0].clone();
    assert_eq!((entry["status"].clone(), entry["available"].clone()), (json!("ok"), json!(false)));
    assert_eq!(refused(&ui, "/run/use_translation_catalog_entry", json!({ "id": id })), (409, "translation_catalog_unusable".into()));
    let log = process_log(&ui);
    assert!(log.contains(&format!("Translation model folder refused: {id} (translation_file_missing)")), "{log}");
    ui.stop();
}

#[test]
fn translation_catalog_allows_keyless_lan_api_entry_and_requires_key_for_public_https() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf).unwrap();
        let body = r#"{"data":[{"id":"lan-model"}]}"#;
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(reply.as_bytes()).unwrap();
    });

    let temp = tempfile::tempdir().unwrap();
    let services = Setup::default()
        .services
        .with(|s| {
            s.ops.telemetry_forced_off = Arc::new(|| true);
            s.translation.transport = astarot_translation::http::loopback_only();
        });
    let ui = start_in(temp.path(), services);

    // Public HTTPS entry without key is still refused.
    let public = json!({
        "group": "api",
        "name": "Cloud",
        "protocol": "openai_compatible",
        "url": "https://api.example.com/v1",
        "model": "",
        "auth_key": ""
    });
    assert_eq!(
        refused(&ui, "/run/register_translation_catalog_entry", public),
        (400, "translation_catalog_key_required".into())
    );

    // Local/LAN entry without key registers and activates cleanly.
    let base = format!("http://127.0.0.1:{port}/v1");
    let lan = json!({
        "group": "api",
        "name": "LAN Server",
        "protocol": "openai_compatible",
        "url": base,
        "model": "lan-model",
        "auth_key": ""
    });
    let added = ui.ok("/run/register_translation_catalog_entry", Some(lan));
    let id = user_entries(&added, "api")[0]["id"].as_str().unwrap().to_string();
    let used = ui.ok("/run/use_translation_catalog_entry", Some(json!({ "id": id })));
    let entry = user_entries(&used, "api")[0].clone();
    assert_eq!(entry["in_use"], json!(true), "{entry}");
    assert_eq!(ui.ok("/get/data/selected_openai_compatible_model", None), json!("lan-model"));

    server.join().unwrap();
    ui.stop();
}
