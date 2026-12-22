//! The runtimes of the local translation, each registered once (#1349).
//!
//! A runtime runs one kind of local model: ONNX Runtime the encoder–decoder models (M2M100 and
//! NLLB-200, built in or added by the user as engine entries of the translation catalog), and
//! llama.cpp's server the translation LLMs the user adds (TranslateGemma, ADR-015). Each one is a
//! [`LocalRuntime`] in [`runtimes`], under the translation catalog's name for it and the model
//! families it runs (`onnx:m2m100`, `onnx:nllb`, `llamacpp:translategemma`). What the settings,
//! the catalog's add form and the start-up ask of the local translation (the weights, whether one
//! can run, the entries refused, which runtimes the form offers and how it checks an entry) is
//! answered by going through that list, and the run's model is a [`LocalTranslationRegistry`] of
//! the runtimes it makes. A new runtime is one more entry and one [`LocalTranslationBackend`].
//!
//! The first runtime is the one of the built-in models: ONNX Runtime with the `onnx-translation`
//! feature, else none. It also takes every weight and entry that no other runtime claims, as the
//! ONNX translation took every weight that was not a translation LLM's.
//!
//! One model is loaded at a time across the runtimes: a load drops the model of every other
//! runtime first, even when the new one then fails (ADR-015). The end of the run unloads every
//! runtime ([`super::Core::close_local_translation`], #1341), whichever one holds a model.

use super::translation::{LocalError, LocalSetup, LocalTranslation, Placement};
use crate::config::Environment;
use serde_json::Value;
use std::sync::Arc;

/// One runtime of the local translation, as a run holds it.
pub trait LocalTranslationBackend: LocalTranslation {
    /// Whether this runtime runs `weight` (a built-in weight or `user:<id>`), among the models it
    /// found last ([`LocalTranslation::refresh`]).
    fn runs(&self, weight: &str) -> bool;
}

/// What is registered of a runtime: its names, and what is asked of it before a run's model is
/// made.
pub struct LocalRuntime {
    /// The translation catalog's `runtime` of the engine entries it runs
    /// (`astarot_ops::downloads::translation_catalog::RUNTIMES`).
    pub name: &'static str,
    /// The model families it runs, as `<runtime>:<family>`.
    pub families: &'static [&'static str],
    /// Whether this build and platform can run it, so that the catalog's add form offers it.
    pub offered: fn() -> bool,
    /// The check made before an engine entry of this runtime is added; the error is a fixed code.
    pub inspect: fn(&Value) -> Result<(), &'static str>,
    /// The weights it runs: the built-in ones first, then the user's entries that can run.
    pub weight_ids: fn(&Environment) -> Vec<String>,
    /// Whether a weight it runs can run now (its model is on this PC, and what it runs on).
    pub weight_available: fn(&Environment, &str) -> bool,
    /// The engine entries of this runtime that were refused, by id, with the fixed reason.
    pub refused: fn(&Environment) -> Vec<(String, &'static str)>,
    /// Makes the runtime for a run.
    pub make: fn(&Environment) -> Arc<dyn LocalTranslationBackend>,
}

/// The runtime of the built-in models in this build.
#[cfg(feature = "onnx-translation")]
const BUILT_IN: LocalRuntime = super::translation_onnx::RUNTIME;
#[cfg(not(feature = "onnx-translation"))]
const BUILT_IN: LocalRuntime = NO_ONNX;

/// The registered runtimes, the built-in one first: the order their weights are listed in.
static RUNTIMES: [LocalRuntime; 2] = [BUILT_IN, super::translation_llama::RUNTIME];

/// The registered runtimes, the one of the built-in models first.
pub fn runtimes() -> &'static [LocalRuntime] {
    &RUNTIMES
}

/// The runtime of a catalog entry's `runtime`: the one registered under that name, else the one of
/// the built-in models.
pub fn runtime(name: &str) -> &'static LocalRuntime {
    let (built_in, others) = RUNTIMES.split_first().expect("the built-in runtime is registered");
    others.iter().find(|runtime| runtime.name == name).unwrap_or(built_in)
}

/// The weights the settings may name, in the runtimes' order.
pub fn weight_ids(env: &Environment) -> Vec<String> {
    runtimes().iter().flat_map(|runtime| (runtime.weight_ids)(env)).collect()
}

/// Whether some runtime can run `weight` now.
pub fn weight_available(env: &Environment, weight: &str) -> bool {
    runtimes().iter().any(|runtime| (runtime.weight_available)(env, weight))
}

/// The engine entries the runtimes refused, in the runtimes' order.
pub fn refused(env: &Environment) -> Vec<(String, &'static str)> {
    runtimes().iter().flat_map(|runtime| (runtime.refused)(env)).collect()
}

/// The local translation of a run: the runtimes it made, one model loaded at a time across them.
pub struct LocalTranslationRegistry {
    /// The runtime of the built-in models, which runs every weight no other runtime runs.
    built_in: Arc<dyn LocalTranslation>,
    /// The other runtimes, asked in this order before it whether they run a weight.
    others: Vec<Arc<dyn LocalTranslationBackend>>,
}

impl LocalTranslationRegistry {
    pub fn new(built_in: Arc<dyn LocalTranslation>, others: Vec<Arc<dyn LocalTranslationBackend>>) -> LocalTranslationRegistry {
        LocalTranslationRegistry { built_in, others }
    }

    /// Every registered runtime, made for the run of `env`.
    pub fn for_run(env: &Environment) -> LocalTranslationRegistry {
        let (built_in, others) = runtimes().split_first().expect("the built-in runtime is registered");
        let built_in: Arc<dyn LocalTranslation> = (built_in.make)(env);
        LocalTranslationRegistry::new(built_in, others.iter().map(|runtime| (runtime.make)(env)).collect())
    }

    /// The other runtime that runs `weight`, by its place, or None for the built-in one.
    fn runner(&self, weight: &str) -> Option<usize> {
        self.others.iter().position(|backend| backend.runs(weight))
    }

    /// The runtimes in the order they are asked: the others, then the built-in one.
    fn asked(&self) -> impl Iterator<Item = &dyn LocalTranslation> {
        self.others.iter().map(|backend| &**backend as &dyn LocalTranslation).chain(std::iter::once(&*self.built_in))
    }

    /// The runtime that holds the loaded model, else the built-in one.
    fn current(&self) -> &dyn LocalTranslation {
        self.others.iter().find(|backend| backend.loaded().is_some()).map_or(&*self.built_in, |backend| &**backend as &dyn LocalTranslation)
    }
}

impl LocalTranslation for LocalTranslationRegistry {
    fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
        // Never two models at once: every other runtime's model goes first, even if the new one
        // fails. The runtime that loads drops its own old model itself.
        let runner = self.runner(&setup.weight);
        for (place, backend) in self.others.iter().enumerate() {
            if runner != Some(place) && !backend.unload_confirmed() {
                return Err(LocalError::LoadFailed);
            }
        }
        match runner {
            Some(place) => {
                if !self.built_in.unload_confirmed() { return Err(LocalError::LoadFailed); }
                self.others[place].load(setup)
            }
            None => self.built_in.load(setup),
        }
    }

    fn loaded(&self) -> Option<LocalSetup> {
        self.asked().find_map(|backend| backend.loaded())
    }

    fn translate(&self, text: &str, source: &str, target: &str) -> Result<String, LocalError> {
        self.current().translate(text, source, target)
    }

    fn placement(&self) -> Option<Placement> {
        self.current().placement()
    }

    fn try_loaded(&self) -> Option<Option<(LocalSetup, Option<Placement>)>> {
        // Busy if any runtime is: the one that is may hold the model.
        let mut found = None;
        for backend in self.asked() {
            if let Some(loaded) = backend.try_loaded()? {
                found.get_or_insert(loaded);
            }
        }
        Some(found)
    }

    fn starts_on_cpu(&self, setup: &LocalSetup) -> Option<bool> {
        match self.runner(&setup.weight) {
            Some(place) => self.others[place].starts_on_cpu(setup),
            None => self.built_in.starts_on_cpu(setup),
        }
    }

    fn languages(&self, weight: &str) -> Option<Value> {
        self.asked().find_map(|backend| backend.languages(weight))
    }

    fn refresh(&self) {
        self.asked().for_each(|backend| backend.refresh());
    }

    fn unload(&self) {
        self.unload_confirmed();
    }

    fn unload_confirmed(&self) -> bool {
        let mut confirmed = true;
        for backend in self.asked() {
            confirmed &= backend.unload_confirmed();
        }
        confirmed
    }
}

/// Without the `onnx-translation` feature: the built-in weights are listed, none of them runs, and
/// an ONNX entry cannot be added.
#[cfg(not(feature = "onnx-translation"))]
const NO_ONNX: LocalRuntime = LocalRuntime {
    name: "onnx",
    families: &[],
    offered: no_onnx::offered,
    inspect: no_onnx::inspect,
    weight_ids: no_onnx::weight_ids,
    weight_available: no_onnx::weight_available,
    refused: no_onnx::refused,
    make: no_onnx::make,
};

#[cfg(not(feature = "onnx-translation"))]
mod no_onnx {
    use super::{Arc, Environment, LocalTranslationBackend, Value};
    use crate::controller::translation::NoLocalTranslation;

    pub(super) fn offered() -> bool {
        false
    }

    pub(super) fn inspect(_row: &Value) -> Result<(), &'static str> {
        Err(astarot_ops::downloads::translation_catalog::codes::RUNTIME_UNSUPPORTED)
    }

    pub(super) fn weight_ids(_env: &Environment) -> Vec<String> {
        crate::languages::TRANSLATION_WEIGHTS.iter().map(|weight| weight.to_string()).collect()
    }

    pub(super) fn weight_available(_env: &Environment, _weight: &str) -> bool {
        false
    }

    pub(super) fn refused(_env: &Environment) -> Vec<(String, &'static str)> {
        Vec::new()
    }

    pub(super) fn make(_env: &Environment) -> Arc<dyn LocalTranslationBackend> {
        Arc::new(NoLocalTranslation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A runtime that records what it is asked, and runs the weights it is given.
    struct Recorder {
        name: &'static str,
        weights: Vec<&'static str>,
        loaded: Mutex<Option<LocalSetup>>,
        refuses_stop: std::sync::atomic::AtomicBool,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Recorder {
        fn new(name: &'static str, weights: &[&'static str], calls: &Arc<Mutex<Vec<String>>>) -> Arc<Recorder> {
            Arc::new(Recorder { refuses_stop: Default::default(), name, weights: weights.to_vec(), loaded: Mutex::new(None), calls: Arc::clone(calls) })
        }

        fn note(&self, call: &str) {
            self.calls.lock().unwrap().push(format!("{} {call}", self.name));
        }
    }

    impl LocalTranslation for Recorder {
        fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
            self.note(&format!("load {}", setup.weight));
            let mut loaded = self.loaded.lock().unwrap();
            *loaded = None;
            if setup.weight.ends_with("broken") {
                return Err(LocalError::LoadFailed);
            }
            *loaded = Some(setup.clone());
            Ok(())
        }
        fn loaded(&self) -> Option<LocalSetup> {
            self.loaded.lock().unwrap().clone()
        }
        fn translate(&self, _: &str, _: &str, _: &str) -> Result<String, LocalError> {
            self.note("translate");
            Ok(self.name.into())
        }
        fn placement(&self) -> Option<Placement> {
            self.loaded().map(|_| Placement { device: self.name.into(), device_index: 0, variant: "x".into(), fallback: None })
        }
        fn languages(&self, weight: &str) -> Option<Value> {
            self.weights.contains(&weight).then(|| serde_json::json!(self.name))
        }
        fn refresh(&self) {
            self.note("refresh");
        }
        fn unload_confirmed(&self) -> bool {
            self.unload();
            !self.refuses_stop.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn unload(&self) {
            self.note("unload");
            *self.loaded.lock().unwrap() = None;
        }
    }

    impl LocalTranslationBackend for Recorder {
        fn runs(&self, weight: &str) -> bool {
            self.weights.contains(&weight)
        }
    }

    fn setup(weight: &str) -> LocalSetup {
        LocalSetup { weight: weight.into(), device: crate::config::ComputeDevice::cpu(), compute_type: "auto".into() }
    }

    #[test]
    fn unconfirmed_child_prevents_success_even_when_no_model_remains() {
        use std::sync::atomic::Ordering;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let owner = Recorder::new("server", &["llm"], &calls);
        let built_in = Recorder::new("local", &[], &calls);
        let registry = LocalTranslationRegistry::new(built_in, vec![owner.clone()]);
        owner.refuses_stop.store(true, Ordering::SeqCst);
        assert!(!registry.unload_confirmed());
        assert!(registry.loaded().is_none());
        assert!(registry.load(&setup("local")).is_err());
        owner.refuses_stop.store(false, Ordering::SeqCst);
        assert!(registry.unload_confirmed());
        assert!(registry.load(&setup("local")).is_ok());
    }

    #[test]
    fn a_weight_loads_on_the_runtime_that_runs_it_after_the_others_dropped_theirs() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let onnx = Recorder::new("onnx", &["m2m100", "user:a"], &calls);
        let llama = Recorder::new("llama", &["user:b"], &calls);
        let registry = LocalTranslationRegistry::new(onnx.clone(), vec![llama.clone()]);
        let taken = || std::mem::take(&mut *calls.lock().unwrap());

        registry.load(&setup("user:b")).unwrap();
        assert_eq!(taken(), ["onnx unload", "llama load user:b"]);
        assert_eq!(registry.loaded(), Some(setup("user:b")));
        assert_eq!(registry.translate("x", "en", "ja"), Ok("llama".into()));
        assert_eq!(registry.placement().unwrap().device, "llama");
        assert_eq!(taken(), ["llama translate"]);

        // A built-in weight, and one no runtime claims, go to the built-in runtime.
        registry.load(&setup("m2m100")).unwrap();
        assert_eq!(taken(), ["llama unload", "onnx load m2m100"]);
        assert_eq!(registry.translate("x", "en", "ja"), Ok("onnx".into()));
        assert_eq!(taken(), ["onnx translate"]);
        registry.load(&setup("custom:gone")).unwrap();
        assert_eq!(taken(), ["llama unload", "onnx load custom:gone"]);

        // A load that fails still dropped the model of every other runtime.
        registry.load(&setup("user:b")).unwrap();
        taken();
        assert_eq!(registry.load(&setup("broken")), Err(LocalError::LoadFailed));
        assert_eq!(taken(), ["llama unload", "onnx load broken"]);
        assert_eq!(registry.loaded(), None);
        // With nothing loaded, the built-in runtime answers (as the ONNX translation did).
        assert_eq!(registry.translate("x", "en", "ja"), Ok("onnx".into()));
        assert_eq!(registry.placement(), None);
    }

    #[test]
    fn every_runtime_is_asked_for_languages_refreshed_and_unloaded_the_others_first() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let onnx = Recorder::new("onnx", &["user:a"], &calls);
        let llama = Recorder::new("llama", &["user:b"], &calls);
        let registry = LocalTranslationRegistry::new(onnx, vec![llama]);
        assert_eq!(registry.languages("user:a"), Some(serde_json::json!("onnx")));
        assert_eq!(registry.languages("user:b"), Some(serde_json::json!("llama")));
        assert_eq!(registry.languages("user:c"), None);
        registry.refresh();
        registry.unload();
        assert_eq!(*calls.lock().unwrap(), ["llama refresh", "onnx refresh", "llama unload", "onnx unload"]);
    }

    #[test]
    fn each_runtime_is_registered_once_under_its_catalog_name_and_families() {
        let names: Vec<&str> = runtimes().iter().map(|runtime| runtime.name).collect();
        assert_eq!(names, astarot_ops::downloads::translation_catalog::RUNTIMES);
        assert_eq!(runtime("llamacpp").name, "llamacpp");
        // An entry of a runtime nobody registered is the built-in runtime's, as before.
        assert_eq!(runtime("other").name, runtimes()[0].name);
        let mut families: Vec<&str> = runtimes().iter().flat_map(|runtime| runtime.families.iter().copied()).collect();
        assert!(runtimes().iter().all(|runtime| runtime.families.iter().all(|family| family.starts_with(&format!("{}:", runtime.name)))));
        families.sort_unstable();
        let count = families.len();
        families.dedup();
        assert_eq!(families.len(), count, "a family is registered once");
    }
}
