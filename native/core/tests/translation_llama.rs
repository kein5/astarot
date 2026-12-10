//! A translation LLM (TranslateGemma) on llama.cpp's server as the local translation (ADR-015):
//! the app's registry of local runtimes (#1349) with [`LlamaTranslation`] over a stand-in server
//! (`fake-llama-core`, which answers the prompt's text in upper case) set up as the runtime setup
//! leaves it, and its server stopped at the end of the run (#1341). No model, GPU or network.

mod common;

use common::{Setup, Ui};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use astarot_core::config::{ComputeDevice, Environment, Platform};
use astarot_core::controller::translation::{LocalError, LocalSetup, LocalTranslation};
use astarot_core::controller::translation_llama::{self, LlamaTranslation};
use astarot_core::controller::translation_registry::LocalTranslationRegistry;
use astarot_ops::downloads::translation_catalog::{TranslationCatalog, FILE_NAME};
use astarot_voice_conversion::runtime::{llama_server_name, llamacpp_runtime, version_of, Target};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-llama-core");

fn environment(dir: &Path) -> Environment {
    Environment {
        version: "test".into(),
        state_dir: dir.join("state"),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform: Platform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    }
}

/// A folder for one test, beside the stand-in on its file system, so that `place` can link it.
/// Cargo does not make `CARGO_TARGET_TMPDIR` again once it was removed, so it is made here.
fn folder() -> tempfile::TempDir {
    let parent = env!("CARGO_TARGET_TMPDIR");
    std::fs::create_dir_all(parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

/// Puts the stand-in at `to`. On Unix as a hard link, never as a copy (#1073): a copy is open for
/// writing while it is written, a server another test of this process starts at that moment holds
/// that descriptor until it runs its own program, and starting the copied server then fails with
/// "Text file busy" (ETXTBSY), so its load fails. Windows has no such failure, and a file a running
/// stand-in was started from cannot be removed there under any of its names, so it is a copy there.
fn place(to: &Path) {
    #[cfg(unix)]
    std::fs::hard_link(FAKE, to).unwrap();
    #[cfg(not(unix))]
    std::fs::copy(FAKE, to).unwrap();
}

/// What a finished setup of llama.cpp's server leaves, with the stand-in as the server.
fn set_up_server(env: &Environment) {
    let target = Target::current().expect("Windows or Linux on x86-64");
    let runtime = llamacpp_runtime(target);
    let folder = env.state_dir.join("vc_runtimes").join(runtime.id);
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    let server = llama_server_name(target);
    // The server is one of the files: the stand-in is put in its place.
    for (_, name) in runtime.libraries.iter().flat_map(|l| &l.members).filter(|(_, name)| *name != server) {
        std::fs::write(folder.join("lib").join(name), "library").unwrap();
    }
    place(&folder.join("lib").join(server));
    std::fs::write(folder.join("receipt.json"), json!({ "version": version_of(&runtime), "id": runtime.id }).to_string()).unwrap();
}

/// A GGUF header naming Gemma 3's architecture. The stand-in reads its mode from the file's stem.
fn gguf(dir: &Path, stem: &str) -> PathBuf {
    let mut data = b"GGUF".to_vec();
    data.extend(3u32.to_le_bytes());
    data.extend(0u64.to_le_bytes());
    data.extend(1u64.to_le_bytes());
    let (key, value) = ("general.architecture", "gemma3");
    data.extend((key.len() as u64).to_le_bytes());
    data.extend(key.as_bytes());
    data.extend(8u32.to_le_bytes());
    data.extend((value.len() as u64).to_le_bytes());
    data.extend(value.as_bytes());
    let path = dir.join(format!("{stem}.gguf"));
    std::fs::write(&path, data).unwrap();
    path
}

/// Adds the file as a `llamacpp` entry and returns its weight.
fn add(env: &Environment, file: &Path, device: &str) -> String {
    std::fs::create_dir_all(&env.state_dir).unwrap();
    let catalog = TranslationCatalog::new(env.state_dir.join(FILE_NAME));
    let request = json!({ "group": "engine", "name": file.file_stem().unwrap().to_string_lossy(), "runtime": "llamacpp", "file": file.to_string_lossy(), "languages": ["en", "ja"], "device": device });
    let (id, _) = catalog.add(TranslationCatalog::normalize(&request).unwrap()).unwrap();
    format!("user:{id}")
}

fn setup(weight: &str) -> LocalSetup {
    LocalSetup { weight: weight.into(), device: ComputeDevice::cpu(), compute_type: "auto".into() }
}

/// The app's local translation, with `inner` as the runtime of the built-in models.
fn routed(env: &Environment, inner: Arc<Inner>) -> LocalTranslationRegistry {
    LocalTranslationRegistry::new(inner, vec![Arc::new(LlamaTranslation::new(env))])
}

/// The ONNX translation the registry hands every other weight to, as a recorder.
#[derive(Default)]
struct Inner {
    calls: Mutex<Vec<String>>,
}

impl LocalTranslation for Inner {
    fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
        self.calls.lock().unwrap().push(format!("load {}", setup.weight));
        Ok(())
    }
    fn loaded(&self) -> Option<LocalSetup> {
        None
    }
    fn translate(&self, _: &str, _: &str, _: &str) -> Result<String, LocalError> {
        self.calls.lock().unwrap().push("translate".into());
        Ok("onnx".into())
    }
    fn unload(&self) {
        self.calls.lock().unwrap().push("unload".into());
    }
}

#[test]
fn a_translation_llm_runs_on_the_server_it_starts_and_hands_other_models_back() {
    let dir = folder();
    let env = environment(dir.path());
    let weight = add(&env, &gguf(dir.path(), "ok"), "cpu");
    let inner = Arc::new(Inner::default());
    let routed = routed(&env, inner.clone());
    // Without llama.cpp's server set up, the model is there but cannot run.
    assert!(!translation_llama::weight_available(&env, &weight));
    assert_eq!(routed.load(&setup(&weight)), Err(LocalError::Missing));
    set_up_server(&env);
    assert!(translation_llama::weight_available(&env, &weight));
    assert_eq!(routed.languages(&weight).unwrap()["source"], json!({ "English": "en", "Japanese": "ja" }));

    routed.load(&setup(&weight)).unwrap();
    assert_eq!(routed.loaded(), Some(setup(&weight)));
    let placement = routed.placement().unwrap();
    assert_eq!((placement.device.as_str(), placement.variant.as_str()), ("cpu", "gguf"));
    // The prompt reached the server and its answer came back (the stand-in answers in upper case).
    assert_eq!(routed.translate("hello there", "en", "ja"), Ok("HELLO THERE".into()));
    assert_eq!(routed.translate("hello", "en", "xx"), Err(LocalError::Unsupported));
    // The ONNX model was dropped for it (at each load, even the one that failed), and is asked
    // for nothing else meanwhile.
    assert_eq!(*inner.calls.lock().unwrap(), ["unload", "unload"]);

    // Another weight: the server stops and the ONNX translation loads it.
    routed.load(&setup("m2m100_418M-ct2-int8")).unwrap();
    assert_eq!(routed.translate("x", "en", "ja"), Ok("onnx".into()));
    assert_eq!(*inner.calls.lock().unwrap(), ["unload", "unload", "load m2m100_418M-ct2-int8", "translate"]);
    assert_eq!(routed.placement(), None);
}

#[test]
fn a_server_that_ended_is_started_again_once() {
    let dir = folder();
    let env = environment(dir.path());
    set_up_server(&env);
    // The stand-in ends after each translation.
    let weight = add(&env, &gguf(dir.path(), "die"), "auto");
    let routed = routed(&env, Arc::new(Inner::default()));
    routed.load(&setup(&weight)).unwrap();
    assert_eq!(routed.translate("one", "en", "ja"), Ok("ONE".into()));
    std::thread::sleep(std::time::Duration::from_millis(800));
    assert_eq!(routed.translate("two", "en", "ja"), Ok("TWO".into()));
    assert_eq!(routed.loaded(), Some(setup(&weight)));
}

#[test]
fn a_model_the_server_cannot_load_is_a_load_failure() {
    let dir = folder();
    let env = environment(dir.path());
    set_up_server(&env);
    let routed = routed(&env, Arc::new(Inner::default()));
    let bad = add(&env, &gguf(dir.path(), "bad_model"), "auto");
    let oom = add(&env, &gguf(dir.path(), "oom"), "auto");
    routed.refresh();
    assert_eq!(routed.load(&setup(&bad)), Err(LocalError::LoadFailed));
    assert!(matches!(routed.load(&setup(&oom)), Err(LocalError::OutOfMemory(_))));
    assert_eq!(routed.loaded(), None);
    // A GPU asked for by name that the server does not list (the stand-in lists none).
    let named = add(&env, &gguf(dir.path(), "ok"), "Vulkan1");
    routed.refresh();
    assert_eq!(routed.load(&setup(&named)), Err(LocalError::LoadFailed));
}

/// Whether a process runs with `model` on its command line (Linux, where `/proc` lists them).
#[cfg(target_os = "linux")]
fn runs(model: &Path) -> bool {
    let model = model.to_string_lossy().into_owned();
    std::fs::read_dir("/proc").into_iter().flatten().flatten().any(|entry| {
        std::fs::read(entry.path().join("cmdline"))
            .is_ok_and(|line| line.split(|byte| *byte == 0).any(|arg| arg == model.as_bytes()))
    })
}

// #1341: the end of the run stops the server of a loaded translation LLM while the run's core is
// still held, as the end's 30 s deadline holds it when the UI closes. Before, the server ran on
// until the core was dropped.
#[test]
fn the_end_of_the_run_stops_the_server_of_a_translation_llm() {
    let dir = folder();
    let env = environment(dir.path());
    set_up_server(&env);
    let model = gguf(dir.path(), "ok");
    let weight = add(&env, &model, "cpu");
    let inner = Arc::new(Inner::default());
    let routed = Arc::new(routed(&env, inner.clone()));
    let local = Arc::clone(&routed);
    let services = Setup::default().services.with(|s| s.translation.local = Arc::new(move |_| local.clone() as Arc<dyn LocalTranslation>));
    let ui = Ui::with(Setup { services, ..Setup::default() });
    ui.ready();
    routed.load(&setup(&weight)).unwrap();
    assert_eq!(routed.translate("hello", "en", "ja"), Ok("HELLO".into()));
    #[cfg(target_os = "linux")]
    assert!(runs(&model), "the server runs the model");

    assert_eq!(ui.ok("/run/shutdown", None), true);
    assert_eq!(routed.loaded(), None, "the server stopped with the run");
    assert_eq!(routed.placement(), None);
    #[cfg(target_os = "linux")]
    assert!(!runs(&model), "no process runs the model any more");
    // The ONNX model was dropped too: once for the load, once at the end.
    assert_eq!(*inner.calls.lock().unwrap(), ["unload", "unload"]);
    ui.stop();
}
