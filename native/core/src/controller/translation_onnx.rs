//! The local translation on ONNX Runtime (`native/translate-onnx`), built with the
//! `onnx-translation` feature (on by default). ONNX Runtime is loaded at run time and shared
//! with chat reading; nothing is linked or fetched at build time.
//!
//! The settings keep their CTranslate2 names and values ("判断が要ること" 1 in
//! `docs/internals/core-integration.md`), read like this:
//!
//! - `CTRANSLATE2_WEIGHT_TYPE` names the model: a built-in name (`m2m100_418M-ct2-int8`, the
//!   model `m2m100_418M`) or an engine entry the user added to the translation catalog
//!   (`user:<id>`, #413), whose folder may be anywhere. Models placed in
//!   `<data>/translation-models/` (`custom:<folder>`) are no longer read (#597): a saved
//!   `custom:` selection is not in the list and goes back to the default model.
//! - `SELECTED_TRANSLATION_COMPUTE_DEVICE.device` is the ONNX Runtime execution provider
//!   (`cpu`, `directml`, `cuda`, `openvino`, `migraphx`, `webgpu`) and `device_index` its device.
//! - `SELECTED_TRANSLATION_COMPUTE_TYPE` chooses the quantization variant among the folders of
//!   the model that are on this PC (`auto`, `float32`, `float16`, `int8`, `int8_float32` = int8,
//!   `int4`). A user's model has one variant and runs it whatever the type says.
//!
//! A built-in model's folder is looked for as a verified download of the consent catalog
//! (`<state>/downloaded_models/<catalog id>/<revision>/`, none published yet), then as the
//! folder `tools/translation_onnx/export.py` writes, placed by hand in
//! `<data>/weights/translate-onnx/<model>-onnx-<variant>/`.

use super::translation::{LocalError, LocalSetup, LocalTranslation, Placement};
use super::translation_registry::{LocalRuntime, LocalTranslationBackend};
use crate::config::{ComputeDevice, Environment};
use crate::errors::UiErrorCode;
use crate::languages::{self, TRANSLATION_WEIGHTS};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use astarot_ops::downloads::catalog::{self, TRANSLATION_TARGET};
use astarot_ops::downloads::translation_catalog::{self, TranslationCatalog};
use astarot_translate_onnx::accelerate::{self, compute_types};
use astarot_translate_onnx::{codes, runtime, Accelerator, Bundle, Fallback, Manifest, Provider, Translator, Variant};

/// The fixed description sent with a GPU memory failure (`TRANSLATION_VRAM_*`).
const OUT_OF_MEMORY: &str = "The device ran out of memory while translating";

/// The model of a built-in weight (`m2m100_418M-ct2-int8` → `m2m100_418M`).
fn builtin_model(weight: &str) -> Option<&str> {
    TRANSLATION_WEIGHTS.contains(&weight).then(|| weight.strip_suffix("-ct2-int8")).flatten()
}

/// The download catalog's id of a model's variant: `m2m100-418m-onnx-int8`.
pub fn catalog_id(model: &str, variant: Variant) -> String {
    let model: String = model.chars().map(|c| if c == '_' || c == '.' { '-' } else { c.to_ascii_lowercase() }).collect();
    format!("{model}-onnx-{}", variant.name())
}

/// The built-in weight and variant a catalog entry installs, if it is a translation entry.
pub fn weight_of_catalog_id(id: &str) -> Option<(&'static str, Variant)> {
    TRANSLATION_WEIGHTS.iter().find_map(|weight| {
        let model = builtin_model(weight)?;
        Variant::ALL.into_iter().find(|v| catalog_id(model, *v) == id).map(|v| (*weight, v))
    })
}

/// The folders where a built-in model's variant may be, in the order they are tried: the
/// download of the shipped catalog's revision, any other revision the download manager
/// published under that id (its manifest pins every file), then the hand-placed folder.
fn builtin_folders(env: &Environment, model: &str, variant: Variant) -> Vec<PathBuf> {
    let id = catalog_id(model, variant);
    let downloads = env.state_dir.join("downloaded_models").join(&id);
    let mut folders: Vec<PathBuf> = catalog::catalog()
        .into_iter()
        .filter(|entry| entry.target == TRANSLATION_TARGET && entry.id == id)
        .map(|entry| downloads.join(&entry.revision))
        .collect();
    let mut published: Vec<PathBuf> = std::fs::read_dir(&downloads)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()) && !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|path| !folders.contains(path))
        .collect();
    published.sort();
    folders.extend(published);
    folders.push(env.data_dir.join("weights").join("translate-onnx").join(format!("{model}-onnx-{}", variant.name())));
    folders
}

/// A model family ONNX Runtime runs (`astarot_translate_onnx::ARCHITECTURES`), registered as
/// `onnx:<family>` ([`RUNTIME`]).
pub struct OnnxFamily {
    /// The manifest's `family`.
    pub family: &'static str,
    /// The built-in weights of the family (`languages::TRANSLATION_WEIGHTS`).
    pub weights: &'static [&'static str],
    /// The built-in weight whose language table a user's model of the family reads, when it does not
    /// name its languages itself.
    pub languages_of: &'static str,
}

/// The families, the one a model of an unknown family is read as first.
pub const FAMILIES: [OnnxFamily; 2] = [
    OnnxFamily { family: "m2m100", weights: &["m2m100_418M-ct2-int8", "m2m100_1.2B-ct2-int8"], languages_of: "m2m100_418M-ct2-int8" },
    OnnxFamily {
        family: "nllb",
        weights: &["nllb-200-distilled-600M-ct2-int8", "nllb-200-distilled-1.3B-ct2-int8"],
        languages_of: "nllb-200-distilled-600M-ct2-int8",
    },
];

/// The family a manifest names, or the first one for a family not registered here.
fn family(name: &str) -> &'static OnnxFamily {
    FAMILIES.iter().find(|family| family.family == name).unwrap_or(&FAMILIES[0])
}

/// The family of a built-in weight.
fn family_of_weight(weight: &str) -> Option<&'static OnnxFamily> {
    FAMILIES.iter().find(|family| family.weights.contains(&weight))
}

/// The variants of a built-in weight's model on this PC, each with its folder (sizes checked, not
/// hashes). A folder must hold what its name says: that variant of that architecture.
fn installed(env: &Environment, weight: &str) -> Vec<(Variant, Bundle)> {
    let (Some(model), Some(family)) = (builtin_model(weight), family_of_weight(weight)) else { return Vec::new() };
    Variant::ALL
        .into_iter()
        .filter_map(|variant| {
            builtin_folders(env, model, variant).into_iter().find_map(|folder| {
                let bundle = Bundle::open(&folder).ok()?;
                let fits = bundle.manifest().variant() == variant && bundle.manifest().family == family.family;
                fits.then_some((variant, bundle))
            })
        })
        .collect()
}

// ------------------------------------------------------------------------- the user's models

/// A model the user added to the translation catalog as an engine entry.
#[derive(Clone, Debug)]
pub struct CustomModel {
    /// `user:<id>`, the weight name the settings keep.
    pub id: String,
    pub bundle: Bundle,
    /// `{"source": {name: code}, "target": {name: code}}`, as the language table has it.
    pub languages: Value,
}

/// The language table of a user's model: its own names, else the built-in table of its
/// architecture limited to the codes it lists.
fn custom_languages(manifest: &Manifest) -> Value {
    let names: Map<String, Value> = match &manifest.language_names {
        Some(names) => names.iter().map(|(name, code)| (name.clone(), json!(code))).collect(),
        None => {
            let table = &languages::translation()["CTranslate2"][family(&manifest.family).languages_of];
            let pick = |side: &str| -> Map<String, Value> {
                table[side]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(_, code)| code.as_str().is_some_and(|c| manifest.languages.iter().any(|l| l == c)))
                    .map(|(name, code)| (name.clone(), code.clone()))
                    .collect()
            };
            return json!({ "source": pick("source"), "target": pick("target") });
        }
    };
    json!({ "source": names.clone(), "target": names })
}

/// The weight name of an engine entry of the translation catalog (#413): this and its id.
pub const USER_PREFIX: &str = "user:";

/// The weight name of a translation catalog entry.
pub fn entry_weight(id: &str) -> String {
    format!("{USER_PREFIX}{id}")
}

/// The language table of a model, limited to the codes an entry offers.
fn offered_table(manifest: &Manifest, entry: &Value) -> Value {
    let mut table = custom_languages(manifest);
    let offered = translation_catalog::offered_languages(entry, &manifest.languages);
    for side in ["source", "target"] {
        if let Some(names) = table[side].as_object_mut() {
            names.retain(|_, code| code.as_str().is_some_and(|c| offered.iter().any(|o| o == c)));
        }
    }
    table
}

/// Whether a folder holds a model the `onnx` runtime can run with at least one language the
/// entry offers: the check made before an engine entry is added. The error is a fixed code
/// (`astarot_translate_onnx::codes`, or `translation_languages_unknown` for a model whose languages
/// the app cannot name: no `language_names`, and none of its codes in the table of its
/// architecture). Sizes are checked; hashes when it loads.
pub fn inspect(folder: &Path, entry: &Value) -> Result<(), &'static str> {
    let bundle = Bundle::open(folder).map_err(|error| error.code)?;
    let table = offered_table(bundle.manifest(), entry);
    if table["source"].as_object().is_none_or(Map::is_empty) {
        return Err(UiErrorCode::TranslationLanguagesUnknown.as_str());
    }
    Ok(())
}

/// [`inspect`] for an engine entry, whose `folder` holds the model.
fn inspect_entry(row: &Value) -> Result<(), &'static str> {
    inspect(Path::new(row["folder"].as_str().unwrap_or_default()), row)
}

/// The engine entries of the translation catalog that the `onnx` runtime runs, and the entries
/// refused with their reason (keyed by the entry's id, never its name or folder).
pub fn registered(env: &Environment) -> (Vec<CustomModel>, Vec<(String, &'static str)>) {
    let (mut models, mut refused) = (Vec::new(), Vec::new());
    let rows = TranslationCatalog::new(env.state_dir.join(translation_catalog::FILE_NAME)).rows();
    for row in rows.iter().filter(|row| row["group"] == "engine" && row["runtime"] == "onnx") {
        let Some(id) = row["id"].as_str() else { continue };
        let folder = Path::new(row["folder"].as_str().unwrap_or_default());
        let bundle = match Bundle::open(folder) {
            Ok(bundle) => bundle,
            Err(error) => {
                refused.push((id.to_string(), error.code));
                continue;
            }
        };
        let languages = offered_table(bundle.manifest(), row);
        if languages["source"].as_object().is_none_or(Map::is_empty) {
            refused.push((id.to_string(), UiErrorCode::TranslationLanguagesUnknown.as_str()));
            continue;
        }
        models.push(CustomModel { id: entry_weight(id), bundle, languages });
    }
    (models, refused)
}

/// The user's models: the engine entries of the translation catalog that can run.
fn every_custom(env: &Environment) -> Vec<CustomModel> {
    registered(env).0
}

/// The engine entries refused, by id.
fn refused(env: &Environment) -> Vec<(String, &'static str)> {
    registered(env).1
}

/// ONNX Runtime among the local translation's runtimes: the built-in models and the user's ONNX
/// folders, of the families in [`FAMILIES`].
pub const RUNTIME: LocalRuntime = LocalRuntime {
    name: "onnx",
    families: &["onnx:m2m100", "onnx:nllb"],
    offered,
    inspect: inspect_entry,
    weight_ids,
    weight_available,
    refused,
    make,
};

/// This build has the runtime (the `onnx-translation` feature).
fn offered() -> bool {
    true
}

fn make(env: &Environment) -> Arc<dyn LocalTranslationBackend> {
    Arc::new(OnnxTranslation::new(env))
}

/// Every weight the settings may name: the built-in ones, then the user's models.
pub fn weight_ids(env: &Environment) -> Vec<String> {
    let mut ids: Vec<String> = TRANSLATION_WEIGHTS.iter().map(|w| w.to_string()).collect();
    ids.extend(every_custom(env).into_iter().map(|m| m.id));
    ids
}

/// Whether a weight's model is on this PC: some variant of a built-in model, or a user's
/// model that passed [`registered`].
pub fn weight_available(env: &Environment, weight: &str) -> bool {
    if weight.starts_with(USER_PREFIX) {
        return registered(env).0.iter().any(|m| m.id == weight);
    }
    !installed(env, weight).is_empty()
}

/// Whether a weight is one of the user's models (a catalog entry).
pub fn is_users(weight: &str) -> bool {
    weight.starts_with(USER_PREFIX)
}

// ------------------------------------------------------------------------- devices

/// The accelerator a saved compute device names; anything unknown is the CPU.
pub fn accelerator(device: &ComputeDevice) -> Accelerator {
    let provider = Provider::from_name(&device.device).unwrap_or(Provider::Cpu);
    if provider == Provider::Cpu { Accelerator::CPU } else { Accelerator::new(provider, device.device_index) }
}

/// One entry of `SELECTABLE_COMPUTE_DEVICE_LIST`. The CPU keeps the name the settings always
/// saved (`cpu`).
pub fn device_entry(provider: Provider, index: u32) -> Value {
    json!({ "device": provider.name(), "device_index": index, "device_name": provider.label(), "compute_types": compute_types(provider) })
}

/// The devices the local translation can run on: the CPU, and the GPU providers of the ONNX
/// Runtime library the process loads. The shipped library is the CPU build, which brings no
/// other, and the GPU build the start chose brings its own
/// ([`crate::shipped_libraries::use_libraries`]); neither is loaded to ask. Any other library
/// (`ORT_DYLIB_PATH`, or one beside the executable) is loaded and asked; without one only the CPU
/// is listed. A provider listed here may still fail to start, and then the model runs on the CPU
/// and the user is told ([`Placement::fallback`]).
pub fn compute_devices() -> Vec<Value> {
    use crate::shipped_libraries::{onnx_runtime_library, OnnxRuntimeLibrary};
    let mut devices = vec![device_entry(Provider::Cpu, 0)];
    match onnx_runtime_library() {
        OnnxRuntimeLibrary::Shipped => {}
        OnnxRuntimeLibrary::Gpu(device) => devices.extend(Provider::from_name(device).map(|p| device_entry(p, 0))),
        OnnxRuntimeLibrary::Other => {
            if astarot_onnx_runtime::library_present()
                && let Ok(providers) = runtime::available_providers()
            {
                devices.extend(providers.into_iter().filter(|p| p.offered() && *p != Provider::Cpu).map(|p| device_entry(p, 0)));
            }
        }
    }
    devices
}

/// `devices`, then the devices of the GPU builds the user set up under `state_dir` that it lacks
/// ([`crate::shipped_libraries::gpu_builds`]): those this run did not load. These carry
/// `restart_required`: the app loads its ONNX Runtime library when it starts, so choosing one
/// takes effect at the next start, and until then the model runs on the CPU.
pub fn with_gpu_builds(devices: Vec<Value>, state_dir: &Path) -> Vec<Value> {
    with_restart_devices(devices, crate::shipped_libraries::gpu_builds(state_dir).iter().map(|build| build.device))
}

/// The devices of `builds` that `devices` lacks, added with `restart_required`.
fn with_restart_devices<'a>(mut devices: Vec<Value>, builds: impl IntoIterator<Item = &'a str>) -> Vec<Value> {
    for provider in builds.into_iter().filter_map(Provider::from_name) {
        if devices.iter().any(|device| device["device"] == provider.name()) {
            continue;
        }
        let mut entry = device_entry(provider, 0);
        entry["restart_required"] = json!(true);
        devices.push(entry);
    }
    devices
}

// ------------------------------------------------------------------------- loading

struct Loaded {
    setup: LocalSetup,
    translator: Translator,
    placement: Placement,
}

pub struct OnnxTranslation {
    env: Environment,
    /// The user's models as last found: at start and after the catalog changes ([`refresh`]).
    ///
    /// [`refresh`]: LocalTranslation::refresh
    custom: Mutex<Vec<CustomModel>>,
    loaded: Mutex<Option<Loaded>>,
}

impl OnnxTranslation {
    pub fn new(env: &Environment) -> Self {
        Self { env: env.clone(), custom: Mutex::new(every_custom(env)), loaded: Mutex::new(None) }
    }

    fn custom(&self, weight: &str) -> Option<CustomModel> {
        self.custom.lock().unwrap().iter().find(|m| m.id == weight).cloned()
    }

    /// The folder to load for a setup, where to run it, and a fallback already decided (a
    /// GPU without a variant for it runs a CPU variant).
    fn choose(&self, setup: &LocalSetup) -> Result<(Bundle, Accelerator, Option<Fallback>), LocalError> {
        let requested = accelerator(&setup.device);
        if is_users(&setup.weight) {
            let model = self.custom(&setup.weight).ok_or(LocalError::Missing)?;
            let variant = model.bundle.manifest().variant();
            if accelerate::support(variant, requested.provider) == astarot_translate_onnx::Support::No {
                let fallback = Fallback { requested, code: codes::VARIANT_UNSUPPORTED };
                return Ok((model.bundle, Accelerator::CPU, Some(fallback)));
            }
            return Ok((model.bundle, requested, None));
        }
        builtin_model(&setup.weight).ok_or(LocalError::Missing)?;
        let mut installed = installed(&self.env, &setup.weight);
        let variants: Vec<Variant> = installed.iter().map(|(v, _)| *v).collect();
        let (variant, at, fallback) = match accelerate::choose_variant(&setup.compute_type, requested.provider, &variants) {
            Some(variant) => (variant, requested, None),
            None if requested.provider != Provider::Cpu => {
                let variant = accelerate::choose_variant("auto", Provider::Cpu, &variants).ok_or(LocalError::Missing)?;
                (variant, Accelerator::CPU, Some(Fallback { requested, code: codes::VARIANT_UNSUPPORTED }))
            }
            None => return Err(LocalError::Missing),
        };
        let index = installed.iter().position(|(v, _)| *v == variant).ok_or(LocalError::Missing)?;
        Ok((installed.swap_remove(index).1, at, fallback))
    }
}

impl LocalTranslationBackend for OnnxTranslation {
    fn runs(&self, weight: &str) -> bool {
        if is_users(weight) { self.custom(weight).is_some() } else { builtin_model(weight).is_some() }
    }
}

fn local_error(code: &str) -> LocalError {
    if code == codes::OUT_OF_MEMORY { LocalError::OutOfMemory(OUT_OF_MEMORY.into()) } else { LocalError::LoadFailed }
}

impl LocalTranslation for OnnxTranslation {
    fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
        let mut loaded = self.loaded.lock().unwrap();
        // Never two models at once: the old one goes first, even if the new one fails.
        *loaded = None;
        let (bundle, at, chosen_fallback) = self.choose(setup)?;
        bundle.verify().map_err(|_| LocalError::Missing)?;
        let translator = Translator::load(&bundle, at).map_err(|error| local_error(error.code))?;
        let fallback = chosen_fallback.or_else(|| translator.fallback().cloned());
        let used = translator.backend();
        let placement = Placement {
            device: used.provider.name().into(),
            device_index: used.device,
            variant: translator.variant().name().into(),
            fallback: fallback.map(|f| (f.requested.provider.name().to_string(), f.code)),
        };
        *loaded = Some(Loaded { setup: setup.clone(), translator, placement });
        Ok(())
    }

    fn loaded(&self) -> Option<LocalSetup> {
        self.loaded.lock().unwrap().as_ref().map(|l| l.setup.clone())
    }

    fn placement(&self) -> Option<Placement> {
        self.loaded.lock().unwrap().as_ref().map(|l| l.placement.clone())
    }

    fn try_loaded(&self) -> Option<Option<(LocalSetup, Option<Placement>)>> {
        let loaded = self.loaded.try_lock().ok()?;
        Some(loaded.as_ref().map(|l| (l.setup.clone(), Some(l.placement.clone()))))
    }

    fn starts_on_cpu(&self, setup: &LocalSetup) -> Option<bool> {
        // A model that is not on this PC tells nothing: its start fails before it runs.
        self.choose(setup).ok().map(|(_, at, _)| at.provider == Provider::Cpu)
    }

    fn languages(&self, weight: &str) -> Option<Value> {
        self.custom(weight).map(|m| m.languages)
    }

    fn refresh(&self) {
        *self.custom.lock().unwrap() = every_custom(&self.env);
    }

    fn unload(&self) {
        *self.loaded.lock().unwrap() = None;
    }

    fn translate(&self, text: &str, source: &str, target: &str) -> Result<String, LocalError> {
        let mut loaded = self.loaded.lock().unwrap();
        let loaded = loaded.as_mut().ok_or(LocalError::Failed)?;
        loaded.translator.translate(text, source, target).map_err(|error| match error.code {
            codes::LANGUAGE_UNSUPPORTED => LocalError::Unsupported,
            codes::OUT_OF_MEMORY => LocalError::OutOfMemory(OUT_OF_MEMORY.into()),
            _ => LocalError::Failed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpu_build_this_run_did_not_load_is_listed_for_after_a_restart() {
        let cpu = device_entry(Provider::Cpu, 0);
        let directml = device_entry(Provider::DirectMl, 0);
        // The CUDA build loaded, the DirectML build set up too.
        let devices = with_restart_devices(vec![cpu.clone(), device_entry(Provider::Cuda, 0)], ["cuda", "directml"]);
        assert_eq!(devices.len(), 3);
        assert_eq!(devices[1].get("restart_required"), None);
        assert_eq!(devices[2]["device"], "directml");
        assert_eq!(devices[2]["device_name"], directml["device_name"]);
        assert_eq!(devices[2]["compute_types"], directml["compute_types"]);
        assert_eq!(devices[2]["restart_required"], true);
        // The shipped CPU build loaded: both wait for a restart, in the order they were found.
        let devices = with_restart_devices(vec![cpu.clone()], ["cuda", "directml"]);
        assert_eq!(devices.iter().map(|d| (d["device"].as_str().unwrap(), d["restart_required"] == true)).collect::<Vec<_>>(), [("cpu", false), ("cuda", true), ("directml", true)]);
        // Nothing set up: the list is as it was.
        assert_eq!(with_restart_devices(vec![cpu.clone()], []), vec![cpu]);
    }

    #[test]
    fn catalog_ids_are_lower_case_and_map_back_to_their_weight() {
        assert_eq!(catalog_id("m2m100_418M", Variant::Int8), "m2m100-418m-onnx-int8");
        assert_eq!(catalog_id("nllb-200-distilled-1.3B", Variant::Float16), "nllb-200-distilled-1-3b-onnx-float16");
        assert_eq!(weight_of_catalog_id("m2m100-1-2b-onnx-int4"), Some(("m2m100_1.2B-ct2-int8", Variant::Int4)));
        assert_eq!(weight_of_catalog_id("ppocrv6-small"), None);
        for weight in TRANSLATION_WEIGHTS {
            let id = catalog_id(builtin_model(weight).unwrap(), Variant::Int8);
            assert!(id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{id}");
        }
    }

    #[test]
    fn a_saved_device_names_its_provider_and_anything_else_is_the_cpu() {
        use crate::config::SettingValue;
        let saved = |value: Value| accelerator(&ComputeDevice::from_stored(&value));
        assert_eq!(saved(json!({"device": "directml", "device_index": 1})), Accelerator::new(Provider::DirectMl, 1));
        assert_eq!(saved(json!({"device": "cuda", "device_index": 0, "device_name": "RTX"})), Accelerator::new(Provider::Cuda, 0));
        assert_eq!(saved(json!({"device": "cpu", "device_index": 3})), Accelerator::CPU);
        assert_eq!(saved(json!({"device": "rocm"})), Accelerator::CPU);
        assert_eq!(saved(Value::Null), Accelerator::CPU);
    }

    #[test]
    fn the_cpu_entry_matches_what_the_settings_saved() {
        let cpu = device_entry(Provider::Cpu, 0);
        let saved = crate::config::Environment::cpu_device();
        for key in ["device", "device_index", "device_name"] {
            assert_eq!(cpu[key], saved[key], "{key}");
        }
        for compute_type in saved["compute_types"].as_array().unwrap() {
            assert!(cpu["compute_types"].as_array().unwrap().contains(compute_type));
        }
    }

    #[test]
    fn each_built_in_weight_is_of_one_registered_family() {
        // The families are the architectures the decoder runs, each registered once.
        let mut names: Vec<&str> = FAMILIES.iter().map(|family| family.family).collect();
        names.sort_unstable();
        let mut architectures = astarot_translate_onnx::ARCHITECTURES.to_vec();
        architectures.sort_unstable();
        assert_eq!(names, architectures);
        assert_eq!(RUNTIME.families.to_vec(), FAMILIES.iter().map(|family| format!("onnx:{}", family.family)).collect::<Vec<String>>());
        // The family is the one the weight's model name gives, as `family_of` read it until #1349.
        for weight in TRANSLATION_WEIGHTS {
            let families: Vec<&str> = FAMILIES.iter().filter(|family| family.weights.contains(&weight)).map(|family| family.family).collect();
            let named = if builtin_model(weight).unwrap().starts_with("nllb") { "nllb" } else { "m2m100" };
            assert_eq!(families, [named], "{weight}");
        }
        for family in &FAMILIES {
            assert!(family.weights.iter().all(|weight| TRANSLATION_WEIGHTS.contains(weight)), "{}", family.family);
            assert!(TRANSLATION_WEIGHTS.contains(&family.languages_of) && family.weights.contains(&family.languages_of), "{}", family.family);
        }
        // A user's model of a family not registered here reads M2M100's table, as before.
        assert_eq!(family("gemma3").family, "m2m100");
        assert_eq!(family("nllb").languages_of, "nllb-200-distilled-600M-ct2-int8");
    }

    #[test]
    fn a_folder_weight_of_earlier_versions_is_not_the_users_model() {
        assert!(is_users("user:tr-1"));
        assert!(!is_users("custom:mine"));
        assert!(!is_users("m2m100_418M-ct2-int8"));
    }
}
