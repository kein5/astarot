//! Languages, tabs and the translation and recognition engines (the language parts of
//! [`controller.py`] and [`model.py`]).
//!
//! An engine is offered for a tab only when it is available and supports every enabled
//! language of the tab. When a language changes to one the selected engine cannot take, the
//! engine falls back to the local translation (CTranslate2, now ONNX); when an engine changes to
//! one that cannot take a selected language, the language is reset and the UI told why.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py

use super::audio_devices::Source;
use super::{Core, ok};
use crate::errors::{ErrorReply, UiErrorCode};
use crate::languages::{self, transcription};
use crate::protocol::Reply;
use crate::protocol::input::controls::TabNoChoice;
use crate::protocol::input::{EnginesChoice, LanguagesChoice, ObjectSetting};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use crate::config::{Config, LanguageChoice, Setting, SettingValue, SlotsOfTab, TABS, TabSlots, keys};

const SOURCES: [Source; 2] = [Source::Mic, Source::Speaker];

pub use crate::config::LOCAL_ENGINE;

/// The languages of the slots a tab uses, in order.
fn enabled(slots: &TabSlots) -> Vec<String> {
    slots.enabled().map(|(_, choice)| choice.language.clone()).collect()
}

/// Whether a tab translates into its own language: a target it uses is the language it speaks.
fn same_language(your: &TabSlots, target: &TabSlots) -> bool {
    your.first().is_some_and(|own| target.enabled().any(|(_, choice)| choice.language == own.language))
}

fn base_code(code: &str) -> String {
    code.split(['-', '_']).next().unwrap_or(code).to_lowercase()
}

/// `resolveDeepgramLanguageCode`: the code a Deepgram model lists for the language, if any.
pub fn deepgram_code(language: &str, country: &str, model_languages: &[String]) -> Option<String> {
    let entry = transcription().get(language)?.get(country)?;
    let mut normalized: Vec<(String, String)> = Vec::new();
    for code in model_languages.iter().filter(|c| !c.is_empty()) {
        if !normalized.iter().any(|(n, _)| *n == code.to_lowercase()) {
            normalized.push((code.to_lowercase(), code.clone()));
        }
    }
    if normalized.is_empty() || normalized.iter().any(|(n, _)| n == "multi") {
        return None;
    }
    if let Some(google) = entry.get("Google").and_then(Value::as_str) {
        if let Some((_, original)) = normalized.iter().find(|(n, _)| *n == google.to_lowercase()) {
            return Some(original.clone());
        }
    }
    let whisper = base_code(entry.get("Whisper").and_then(Value::as_str)?);
    normalized.iter().find(|(n, _)| base_code(n) == whisper).map(|(_, o)| o.clone())
}

impl Core {
    /// The languages an engine takes as a source (`getTranslationLanguagesForEngine`).
    pub fn translation_languages(&self, engine: &str) -> Vec<String> {
        let table = if engine == LOCAL_ENGINE {
            // A built-in weight's table, or that of a model the user added.
            self.translation.local_table(&self.config().read(keys::CTRANSLATE2_WEIGHT_TYPE))
        } else {
            languages::translation().get(engine).cloned()
        };
        table.as_ref().and_then(|t| t["source"].as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default()
    }

    fn engine_supports(&self, engine: &str, language: &str) -> bool {
        self.translation_languages(engine).iter().any(|l| l == language)
    }

    /// `findTranslationEngines`.
    pub fn find_translation_engines(&self, your: &TabSlots, target: &TabSlots, status: &Value) -> Vec<String> {
        let available: HashSet<&str> =
            status.as_object().map(|o| o.iter().filter(|(_, v)| **v == true).map(|(k, _)| k.as_str()).collect()).unwrap_or_default();
        let sources = enabled(your);
        let targets = enabled(target);
        languages::translation_engines()
            .into_iter()
            .filter(|engine| {
                let list = self.translation_languages(engine);
                available.contains(engine.as_str())
                    && sources.iter().all(|l| list.contains(l))
                    && targets.iter().all(|l| list.contains(l))
            })
            .collect()
    }

    fn selectable_translation_engines_for(&self, your: &TabSlots, target: &TabSlots, status: &Value) -> Vec<String> {
        if same_language(your, target) {
            return if status[LOCAL_ENGINE] == true { vec![LOCAL_ENGINE.to_string()] } else { Vec::new() };
        }
        self.find_translation_engines(your, target, status)
    }

    /// `getTranslationEngines`: the engines offered for the current tab.
    pub fn selectable_translation_engines(&self) -> Vec<String> {
        let config = self.config();
        let tab = config.read(keys::SELECTED_TAB_NO);
        let (your, target) = (config.read(keys::SELECTED_YOUR_LANGUAGES), config.read(keys::SELECTED_TARGET_LANGUAGES));
        let status = config.read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS);
        self.selectable_translation_engines_for(your.tab(&tab), target.tab(&tab), &status)
    }

    /// Whether a recognition engine can listen for the language (`isLanguageSupportedByTranscriptionEngine`).
    pub fn transcription_supports(&self, engine: &str, language: &str, country: &str) -> bool {
        if !languages::known_language(language, country) {
            return false;
        }
        if engine != "Deepgram" {
            return true;
        }
        let config = self.config();
        let model = config.read(keys::SELECTED_DEEPGRAM_MODEL).unwrap_or_default();
        // Decision 74 (b): languages of a model not checked yet (no key, no answer from the
        // service at start-up) are unknown, and every language of the table is offered rather
        // than none.
        let Some(codes) = config.read_json(keys::DEEPGRAM_MODEL_LANGUAGES)[&model].as_array().cloned() else {
            return true;
        };
        let codes: Vec<String> = codes.iter().filter_map(|c| c.as_str().map(str::to_string)).collect();
        codes.iter().any(|c| c.to_lowercase() == "multi") || deepgram_code(language, country, &codes).is_some()
    }

    /// `getListLanguageAndCountry`: every language some engine translates and the recognition
    /// engine can listen for, sorted by name.
    pub fn language_and_country_list(&self) -> Vec<Value> {
        let engine = self.config().read(keys::SELECTED_TRANSCRIPTION_ENGINE).unwrap_or_default();
        let mut translatable = HashSet::new();
        for engine in languages::translation_engines() {
            translatable.extend(self.translation_languages(&engine));
        }
        let mut list = Vec::new();
        for (language, countries) in transcription() {
            if !translatable.contains(language) {
                continue;
            }
            for country in countries.as_object().into_iter().flat_map(|c| c.keys()) {
                if self.transcription_supports(&engine, language, country) {
                    list.push(json!({ "language": language, "country": country }));
                }
            }
        }
        // Decision 74 (c): an own language the engine cannot hear, kept because every language it
        // hears is an enabled target, is listed too, so that the UI can show what is selected.
        let your = self.config().read(keys::SELECTED_YOUR_LANGUAGES);
        for own in your.tabs().filter_map(|(_, slots)| slots.first()) {
            let (language, country) = (own.language.as_str(), own.country.as_str());
            let kept = json!({ "language": language, "country": country });
            if languages::known_language(language, country) && translatable.contains(language) && !list.contains(&kept) {
                list.push(kept);
            }
        }
        list.sort_by(|a, b| a["language"].as_str().cmp(&b["language"].as_str()));
        list
    }

    /// `pickDefaultLanguageForEngine`: a language and its country.
    fn default_language_for(&self, engine: &str, avoid: &HashSet<String>) -> Option<(String, String)> {
        for (language, country) in [("Japanese", "Japan"), ("English", "United States")] {
            if !avoid.contains(language) && self.engine_supports(engine, language) {
                return Some((language.to_owned(), country.to_owned()));
            }
        }
        for language in self.translation_languages(engine) {
            if avoid.contains(&language) {
                continue;
            }
            if let Some(country) = transcription().get(&language).and_then(Value::as_object).and_then(|c| c.keys().next()) {
                return Some((language.clone(), country.clone()));
            }
        }
        None
    }

    /// `fallbackUnsupportedLanguagesForEngine`.
    pub fn fallback_unsupported_languages(&self, tab: &str, engine: &str) -> bool {
        let config = self.config();
        let mut your = config.read(keys::SELECTED_YOUR_LANGUAGES);
        let mut target = config.read(keys::SELECTED_TARGET_LANGUAGES);
        let mut changed = false;
        let mut reset = Vec::new();
        let enabled_targets: HashSet<String> = enabled(target.tab(tab)).into_iter().collect();
        let mut source_language = your.tab(tab).first().map(|own| own.language.clone()).unwrap_or_default();
        if !self.engine_supports(engine, &source_language)
            && let Some((language, country)) = self.default_language_for(engine, &enabled_targets)
            && let Some(own) = your.tab_mut(tab).and_then(TabSlots::first_mut)
        {
            // A new own language: its fields in the order of a new slot.
            *own = LanguageChoice::new(language, country, true);
            reset.push(std::mem::replace(&mut source_language, own.language.clone()));
            let _ = config.write(keys::SELECTED_YOUR_LANGUAGES, your);
            changed = true;
        }
        let mut taken: HashSet<String> = [source_language].into();
        let mut target_changed = false;
        if let Some(slots) = target.tab_mut(tab) {
            for (_, entry) in slots.iter_mut() {
                if !entry.enable {
                    continue;
                }
                if self.engine_supports(engine, &entry.language) {
                    taken.insert(entry.language.clone());
                    continue;
                }
                if let Some((language, country)) = self.default_language_for(engine, &taken) {
                    // The slot keeps its place and the order of its fields.
                    reset.push(std::mem::replace(&mut entry.language, language));
                    entry.country = country;
                    target_changed = true;
                }
                taken.insert(entry.language.clone());
            }
        }
        if target_changed {
            let _ = config.write(keys::SELECTED_TARGET_LANGUAGES, target);
            changed = true;
        }
        if changed {
            self.notify("selected_your_languages", config.read_json(keys::SELECTED_YOUR_LANGUAGES));
            self.notify("selected_target_languages", config.read_json(keys::SELECTED_TARGET_LANGUAGES));
            let mut unique = Vec::new();
            for language in reset {
                if !unique.contains(&language) {
                    unique.push(language);
                }
            }
            if !unique.is_empty() {
                let weight = if engine == LOCAL_ENGINE { config.read_json(keys::CTRANSLATE2_WEIGHT_TYPE) } else { Value::Null };
                let error = ErrorReply::new(
                    UiErrorCode::TranslationLanguageUnsupported,
                    json!({ "engine": engine, "weight_type": weight, "languages": unique }),
                );
                self.notify_error(super::run_endpoint("translation_language_unsupported"), error);
            }
        }
        changed
    }

    /// `updateTranslationEngineAndEngineList`: the tab's engine, falling back when it cannot be
    /// used, and both told to the UI.
    ///
    /// The engines are written only when the tab's engine falls back. Python wrote them back
    /// every time, which made the start drop the engines a newer version saved and this one
    /// cannot read: such a value stays in the file until it is changed here (#560, #1821).
    ///
    /// Every write of the languages or of the tab comes here after it, and so does what follows
    /// their change in recognition on this PC.
    pub fn update_translation_engine_and_list(&self) {
        self.settle_translation_engine();
        self.preset_languages_changed();
    }

    // Before setup there may be no usable fallback either. Remember a compatible choice
    // without advertising it as ready to a running workflow or a language shortcut.
    fn keep_engine(&self, engine: &str, ready: &[String], own: &TabSlots, targets: &TabSlots) -> bool {
        if same_language(own, targets) { return engine == LOCAL_ENGINE; }
        if !ready.is_empty() { return ready.iter().any(|id| id == engine); }
        let supported = self.translation_languages(engine);
        own.enabled().chain(targets.enabled()).all(|(_, slot)| supported.contains(&slot.language))
    }

    fn settle_translation_engine(&self) {
        let _guard = self.language_lock.lock().unwrap();
        let config = self.config();
        let tab = config.read(keys::SELECTED_TAB_NO);
        let mut engine = config.read(keys::SELECTED_TRANSLATION_ENGINES).engine(&tab).to_owned();
        let mut selectable = self.selectable_translation_engines();
        let (your, target) = (config.read(keys::SELECTED_YOUR_LANGUAGES), config.read(keys::SELECTED_TARGET_LANGUAGES));
        if !self.keep_engine(&engine, &selectable, your.tab(&tab), target.tab(&tab)) {
            engine = LOCAL_ENGINE.to_string();
        }
        if engine == LOCAL_ENGINE {
            self.put_local_in_place(&tab);
        }
        if self.fallback_unsupported_languages(&tab, &engine) {
            selectable = self.selectable_translation_engines();
        }
        if let Some(project) = self.language_project() {
            let status = config.read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS);
            let engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
            for preset in project.presets_in_use() {
                let preset_engine = engines.engine(preset);
                if preset_engine == LOCAL_ENGINE {
                    continue;
                }
                let (own, targets, _) = project.shared_preset(preset);
                // An active workflow must fall back even on a machine with no ready engines.
                if !self.selectable_translation_engines_for(own, targets, &status).iter().any(|e| e == preset_engine) {
                    self.put_local_in_place(preset);
                }
            }
        }
        self.notify("selected_translation_engines", config.read_json(keys::SELECTED_TRANSLATION_ENGINES));
        self.notify("translation_engines", json!(selectable));
    }

    /// `pickDefaultLanguageAndCountryForTranscriptionEngine`: a language and its country.
    fn default_transcription_language(&self, engine: &str, avoid: &HashSet<String>) -> Option<(String, String)> {
        for (language, country) in [("Japanese", "Japan"), ("English", "United States")] {
            if !avoid.contains(language) && self.transcription_supports(engine, language, country) {
                return Some((language.to_owned(), country.to_owned()));
            }
        }
        for (language, countries) in transcription() {
            for country in countries.as_object().into_iter().flat_map(|c| c.keys()) {
                if self.transcription_supports(engine, language, country) && !avoid.contains(language) {
                    return Some((language.clone(), country.clone()));
                }
            }
        }
        None
    }

    /// `fallbackUnsupportedLanguagesForTranscriptionEngine`, on every tab. Under the language
    /// lock, as the user's language changes are: read outside it, a language the user chose
    /// meanwhile was put back by the fallback's write (`docs/spec/atomicity.md`, RV-07). Its
    /// callers may hold the credential and engine locks, which come before it. `engine` is the engine
    /// its caller saw selected; when another one is selected by the time the lock is free,
    /// nothing changes, as that engine's own fallback comes after it.
    pub fn fallback_unsupported_transcription_languages(&self, engine: &str) -> bool {
        let changed = self.fall_back_transcription_languages_locked(engine);
        if changed {
            let config = self.config();
            self.notify("selected_your_languages", config.read_json(keys::SELECTED_YOUR_LANGUAGES));
            self.notify("selected_target_languages", config.read_json(keys::SELECTED_TARGET_LANGUAGES));
        }
        changed
    }

    /// What [`Core::fallback_unsupported_transcription_languages`] changes, read and written
    /// under the language lock.
    fn fall_back_transcription_languages_locked(&self, engine: &str) -> bool {
        let _guard = self.language_lock.lock().unwrap();
        let config = self.config();
        // A fallback that waited for the lock while the engine changed would hold the next
        // engine's languages to what the earlier one hears.
        if config.read(keys::SELECTED_TRANSCRIPTION_ENGINE).unwrap_or_default() != engine {
            return false;
        }
        let mut your = config.read(keys::SELECTED_YOUR_LANGUAGES);
        let mut target = config.read(keys::SELECTED_TARGET_LANGUAGES);
        let mut changed = false;
        for tab in TABS {
            let enabled_targets: HashSet<String> = enabled(target.tab(tab)).into_iter().collect();
            if let Some(own) = your.tab_mut(tab).and_then(TabSlots::first_mut)
                && !self.transcription_supports(engine, &own.language, &own.country)
                && let Some((language, country)) = self.default_transcription_language(engine, &enabled_targets)
            {
                // A new own language: its fields in the order of a new slot.
                *own = LanguageChoice::new(language, country, true);
                changed = true;
            }
            let mut taken: HashSet<String> = [your.tab(tab).first().map(|own| own.language.clone()).unwrap_or_default()].into();
            if let Some(slots) = target.tab_mut(tab) {
                for (_, entry) in slots.iter_mut() {
                    if !entry.enable {
                        continue;
                    }
                    if self.transcription_supports(engine, &entry.language, &entry.country) {
                        taken.insert(entry.language.clone());
                        continue;
                    }
                    if let Some((language, country)) = self.default_transcription_language(engine, &taken) {
                        // The slot keeps its place and the order of its fields.
                        entry.language = language;
                        entry.country = country;
                        changed = true;
                    }
                    taken.insert(entry.language.clone());
                }
            }
        }
        if changed {
            let pairs = [(keys::SELECTED_YOUR_LANGUAGES.name(), your.to_stored()), (keys::SELECTED_TARGET_LANGUAGES.name(), target.to_stored())];
            let _ = config.set_many(&pairs);
        }
        changed
    }

    /// `updateTranscriptionEngine`.
    pub fn update_transcription_engine(&self, requested: Option<Value>) {
        let _engine = self.transcription_engine_lock.lock().unwrap();
        let config = self.config();
        let previous = config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE);
        let previous_realtime = SOURCES.map(|source| self.realtime_toggles(source));
        if let Some(requested) = requested {
            let _ = config.write_json(keys::SELECTED_TRANSCRIPTION_ENGINE, requested);
        }
        self.transcription_engine_changed(previous, previous_realtime);
    }

    /// The model picker may only fill an empty choice. A cloud engine saved during
    /// verification must neither be replaced nor have its session stopped.
    pub(crate) fn select_local_engine_if_empty(&self) -> bool {
        let _engine = self.transcription_engine_lock.lock().unwrap();
        let previous_realtime = SOURCES.map(|source| self.realtime_toggles(source));
        let saved = self.config().write_json_when(keys::SELECTED_TRANSCRIPTION_ENGINE, |current| {
            current.is_null().then(|| json!(crate::languages::LOCAL_SPEECH_ENGINE))
        });
        if let Ok(Some(_)) = saved {
            self.transcription_engine_changed(Value::Null, previous_realtime);
        }
        saved.is_ok()
    }

    fn transcription_engine_changed(&self, previous: Value, previous_realtime: [bool; 2]) {
        let current = self.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE);
        // What listens through the engine that is no longer selected stops (#394). Python
        // stopped it only when the route changed; the recorder also kept its old engine. A source
        // whose node has an engine of its own goes on.
        for (source, realtime) in SOURCES.into_iter().zip(previous_realtime) {
            let follows = self.transcription.node_engine(source).is_none();
            if follows && (self.realtime_toggles(source) != realtime || (current != previous && !realtime)) {
                self.leave_transcription_route(source, realtime);
            }
        }
        if current != previous {
            self.fallback_unsupported_transcription_languages(current.as_str().unwrap_or(""));
            self.notify("selectable_language_list", json!(self.language_and_country_list()));
        }
    }

    /// `getTranscriptionEngines`: the available recognition engines.
    pub fn selectable_transcription_engines(&self) -> Vec<String> {
        self.config()
            .read_json(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS)
            .as_object()
            .map(|o| o.iter().filter(|(_, v)| **v == true).map(|(k, _)| k.clone()).collect())
            .unwrap_or_default()
    }
}

/// The tabs' engines from the UI ([`EnginesChoice`]), stored through the key's check, which keeps
/// the saved engine of a tab whose engine cannot be selected; then each is checked and the engine
/// follows. A refused input, or a value the check refuses, answers `VALIDATION_CONFIG_VALUE_INVALID`
/// with the saved value.
pub fn set_engines(core: &Core, engines: Option<EnginesChoice>) -> Reply {
    let key = keys::SELECTED_TRANSLATION_ENGINES;
    // The saved value is read as the new one is written, under the language lock that the core's
    // own engine choices take too: a tab the request leaves keeps what is saved.
    language_write(core, key, |config| {
        let choice = engines?;
        let stored = config.write_json_from(key, |saved| choice.setting(saved)).ok()?;
        core.keep_chosen_translators(&config.read(key));
        Some(stored)
    })
}

/// The tabs' own or target languages from the UI ([`LanguagesChoice`]): the value the input makes
/// of the saved one, stored through the key's check; then the engine follows. A refused input, or
/// a value the check refuses, answers `VALIDATION_CONFIG_VALUE_INVALID` with the saved value.
pub fn set_languages<T, S: SlotsOfTab>(core: &Core, key: Setting<T>, languages: Option<LanguagesChoice<S>>) -> Reply {
    // The saved value is read as the new one is written, under the language lock that every
    // write of the languages takes (the recognition engine's fallback included): a slot the
    // request leaves keeps what is saved.
    language_write(core, key, |config| languages.and_then(|languages| config.write_json_from(key, |saved| languages.setting(saved)).ok()))
}

/// A write of the tabs' engines or languages under the language lock (`write` gives the value
/// stored, or `None` for a refusal), then what follows it.
fn language_write<T>(core: &Core, key: Setting<T>, write: impl FnOnce(&Config) -> Option<Value>) -> Reply {
    {
        let _guard = core.language_lock.lock().unwrap();
        let config = core.config();
        if write(&config).is_none() {
            return super::error(UiErrorCode::ValidationConfigValueInvalid, config.read_json(key));
        }
    }
    core.cancel_mic_voice();
    core.refresh_local_speech();
    if key.name() == keys::SELECTED_TRANSLATION_ENGINES.name() {
        // An engine the start-up left unchecked is checked once a tab selects it (#457). One
        // that fails is no longer selectable, so the update below falls back.
        let engines = core.config().read(keys::SELECTED_TRANSLATION_ENGINES);
        for (tab, engine) in engines.iter() {
            let configured = core.translator_has_connection_to_check(engine);
            if !core.ensure_translator(engine) && configured {
                // A configured engine failed its first check. This is distinct from choosing
                // an unconfigured engine before setup. A newer choice or connection wins.
                let _guard = core.language_lock.lock().unwrap();
                let config = core.config();
                if config.read(keys::SELECTED_TRANSLATION_ENGINES).engine(tab) == engine
                    && config.read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS)[engine] != true
                {
                    core.put_local_in_place(tab);
                }
            }
        }
    }
    core.update_translation_engine_and_list();
    ok(core.config().read_json(key))
}

pub fn set_tab(core: &Core, tab: Option<TabNoChoice>) -> Reply {
    // Python stored the value without catching a refusal: an unknown tab answered 500.
    let Some(TabNoChoice(tab)) = tab else {
        return Reply::status(500, "Internal error");
    };
    {
        let _guard = core.language_lock.lock().unwrap();
        if core.config().write(keys::SELECTED_TAB_NO, tab.to_owned()).is_err() {
            return Reply::status(500, "Internal error");
        }
    }
    core.cancel_mic_voice();
    core.refresh_local_speech();
    core.update_translation_engine_and_list();
    ok(core.config().read_json(keys::SELECTED_TAB_NO))
}

pub(super) fn next_tab(tab: &str) -> Option<&'static str> {
    let index = TABS.iter().position(|item| *item == tab)?;
    Some(TABS[(index + 1) % TABS.len()])
}

pub(super) fn swap_first(own: &mut crate::config::YourLanguages, targets: &mut crate::config::TargetLanguages, tab: &str) -> Option<()> {
    let from = own.tab_mut(tab)?.first_mut()?;
    let to = targets.tab_mut(tab)?.first_mut()?;
    if !from.enable || !to.enable { return None }
    std::mem::swap(from, to);
    Some(())
}

/// A shortcut must never silently select a fallback translator or rewrite another target.
pub(super) fn language_hotkey(core: &Core, next: bool, expected: Option<crate::protocol::input::actions::LanguageHotkeyRequest>) -> Reply {
    let refused = || super::error(UiErrorCode::ValidationConfigValueInvalid, Value::Null);
    let Some(expected) = expected else { return refused() };
    // Read Talk AI before taking the language lock. A start or stop invalidates the generation.
    if expected.to_value() != core.language_hotkey_context() { return refused() }
    let (epoch, generation) = (expected.epoch, expected.generation);
    let guard = core.language_lock.lock().unwrap();
    if epoch != core.delivery_epoch() { return refused() }
    let config = core.config();
    let (_, selected, mut own, mut targets, engines) = config.delivery_settings();
    if expected.tab != selected { return refused() }
    let status = config.read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS);
    let before = [
        (keys::SELECTED_TAB_NO.name(), json!(selected)),
        (keys::SELECTED_TRANSLATION_ENGINES.name(), engines.to_stored()),
        (keys::SELECTED_YOUR_LANGUAGES.name(), own.to_stored()),
        (keys::SELECTED_TARGET_LANGUAGES.name(), targets.to_stored()),
        (keys::SELECTABLE_TRANSLATION_ENGINE_STATUS.name(), status.clone()),
    ];
    let validate = |tab: &str, from: &TabSlots, to: &TabSlots, engine: &str| {
        let selectable = core.find_translation_engines(from, to, &status);
        if engines.engine(tab) != engine || !selectable.iter().any(|item| item == engine)
            || (same_language(from, to) && engine != LOCAL_ENGINE)
        {
            return None;
        }
        let languages = format!("{} → {}", enabled(from).join(", "), enabled(to).join(", "));
        Some((json!({"tab": tab, "languages": languages, "engine": engine}), selectable))
    };
    let (result, notify) = if expected.running && let Some(mut project) = core.language_project() {
        if project.change_run_languages(next).is_none() { return refused() }
        let mut presets = Vec::new();
        for tab in project.presets_in_use() {
            let (from, to, engine) = project.shared_preset(tab);
            let Some((result, _)) = validate(tab, from, to, engine) else { return refused() };
            presets.push(result);
        }
        if config.set_many_if(&[], &before).is_err() || !core.apply_run_languages(epoch, generation, project) {
            return refused();
        }
        (json!({"presets": presets}), None)
    } else {
        let tab = if next {
            let Some(tab) = next_tab(&selected) else { return refused() };
            tab
        } else {
            if swap_first(&mut own, &mut targets, &selected).is_none() { return refused() }
            &selected
        };
        let Some((result, selectable)) = validate(tab, own.tab(tab), targets.tab(tab), engines.engine(tab)) else { return refused() };
        let changes = if next {
            vec![(keys::SELECTED_TAB_NO.name(), json!(tab))]
        } else {
            vec![(keys::SELECTED_YOUR_LANGUAGES.name(), own.to_stored()), (keys::SELECTED_TARGET_LANGUAGES.name(), targets.to_stored())]
        };
        if config.set_many_if(&changes, &before).is_err() { return refused() }
        (result, Some(selectable))
    };
    core.invalidate_language_results();
    for source in SOURCES {
        core.transcription().revoke(source);
    }
    drop(guard);
    core.cancel_mic_voice();
    core.refresh_local_speech();
    if let Some(selectable) = notify { core.notify("translation_engines", json!(selectable)); }
    core.preset_languages_changed();
    ok(result)
}

pub fn swap_languages(core: &Core) -> Reply {
    {
        let _guard = core.language_lock.lock().unwrap();
        let config = core.config();
        let tab = config.read(keys::SELECTED_TAB_NO);
        let mut your = config.read(keys::SELECTED_YOUR_LANGUAGES);
        let mut target = config.read(keys::SELECTED_TARGET_LANGUAGES);
        // Each slot moves whole, with the order of its fields.
        if let (Some(own), Some(first)) =
            (your.tab_mut(&tab).and_then(TabSlots::first_mut), target.tab_mut(&tab).and_then(TabSlots::first_mut))
        {
            std::mem::swap(own, first);
        }
        let pairs = [(keys::SELECTED_YOUR_LANGUAGES.name(), your.to_stored()), (keys::SELECTED_TARGET_LANGUAGES.name(), target.to_stored())];
        if config.set_many(&pairs).is_err() {
            return Reply::status(500, "Internal error");
        }
    }
    core.cancel_mic_voice();
    core.refresh_local_speech();
    core.update_translation_engine_and_list();
    let config = core.config();
    let mut result = Map::new();
    result.insert("your".into(), config.read_json(keys::SELECTED_YOUR_LANGUAGES));
    result.insert("target".into(), config.read_json(keys::SELECTED_TARGET_LANGUAGES));
    ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use crate::config::{Config, Environment, LanguageChoice, Platform, TABS, TabSlots, keys};
    use crate::controller::{Core, Services};
    use crate::dispatch::Output;
    use crate::log::Log;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    struct Silent;

    impl Output for Silent {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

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

    #[test]
    fn an_empty_install_keeps_a_compatible_choice_without_marking_it_ready() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let config = core.config();
        for engine in crate::languages::translation_engines() {
            core.set_engine_status(&engine, false);
        }
        let tab = config.read(keys::SELECTED_TAB_NO);
        let change = json!({(tab.clone()): "DeepL_API"});
        let reply = super::set_engines(&core, crate::protocol::input::FromRequest::from_request(&change));
        assert_eq!(reply.status, 200);
        core.update_translation_engine_and_list();
        assert_eq!(config.read(keys::SELECTED_TRANSLATION_ENGINES).engine(&tab), "DeepL_API");
        assert!(core.selectable_translation_engines().is_empty());
    }

    #[test]
    fn language_hotkeys_validate_before_saving_and_never_skip_a_preset() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let config = core.config();
        let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
        for tab in TABS { engines.set(tab, "DeepL_API"); }
        config.write(keys::SELECTED_TRANSLATION_ENGINES, engines).unwrap();
        let press = |next, tab: &str| {
            let mut request = core.language_hotkey_context();
            request["tab"] = json!(tab);
            super::language_hotkey(&core, next, crate::protocol::input::FromRequest::from_request(&request))
        };
        let before = config.delivery_settings();
        core.set_engine_status("DeepL_API", false);
        assert_ne!(press(true, "1").status, 200);
        assert_eq!(before, config.delivery_settings());
        core.set_engine_status("DeepL_API", true);
        assert_ne!(press(true, "3").status, 200);
        assert_eq!(before, config.delivery_settings());
        assert_eq!(press(false, "1").status, 200);
        assert_eq!(own_language(&core), "English");
        assert_eq!(config.read(keys::SELECTED_TARGET_LANGUAGES).tab("1").first().unwrap().language, "Japanese");
        for (now, after) in [("1", "2"), ("2", "3"), ("3", "1")] {
            assert_eq!(press(true, now).status, 200);
            assert_eq!(config.read(keys::SELECTED_TAB_NO), after);
        }
        let mut targets = config.read(keys::SELECTED_TARGET_LANGUAGES);
        *targets.tab_mut("2").unwrap().get_mut("3").unwrap() = LanguageChoice::new("Unsupported", "Test", true);
        config.store_computed(keys::SELECTED_TARGET_LANGUAGES, targets);
        let before = config.delivery_settings();
        assert_ne!(press(true, "1").status, 200);
        assert_eq!(before, config.delivery_settings());
    }

    fn own_language(core: &Core) -> String {
        core.config().read(keys::SELECTED_YOUR_LANGUAGES).tab("1").first().map(|own| own.language.clone()).unwrap_or_default()
    }

    /// Every tab's own language Korean, and a Deepgram model that hears Japanese only, chosen
    /// as the recognition engine.
    fn korean_under_a_japanese_only_deepgram(core: &Core) {
        let config = core.config();
        config.store_json(keys::DEEPGRAM_MODEL_LANGUAGES, json!({ "nova-3": ["ja"] }));
        config.store_json(keys::SELECTED_DEEPGRAM_MODEL, json!("nova-3"));
        config.write_json(keys::SELECTED_TRANSCRIPTION_ENGINE, json!("Deepgram")).unwrap();
        let mut your = config.read(keys::SELECTED_YOUR_LANGUAGES);
        for tab in TABS {
            if let Some(own) = your.tab_mut(tab).and_then(TabSlots::first_mut) {
                *own = LanguageChoice::new("Korean", "South Korea", true);
            }
        }
        config.write(keys::SELECTED_YOUR_LANGUAGES, your).unwrap();
    }

    /// Waits until `fallback` asks for the language lock that the test holds. From then on,
    /// nothing it does under the lock can have happened yet, however slowly it was started.
    fn wait_until_asked<T>(core: &Core, fallback: &JoinHandle<T>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.language_lock.waiting() == 0 {
            assert!(!fallback.is_finished(), "the fallback ended without asking for the language lock");
            assert!(Instant::now() < deadline, "the fallback did not ask for the language lock within 10 s");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_manual_engine_change_waits_until_automatic_selection_finishes_its_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let selected = keys::SELECTED_TRANSCRIPTION_ENGINE;
        core.config().write_json(selected, Value::Null).unwrap();
        let held = core.language_lock.lock().unwrap();
        let automatic = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.select_local_engine_if_empty()
        });
        wait_until_asked(&core, &automatic);
        let manual = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.update_transcription_engine(Some(json!("Deepgram")))
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.transcription_engine_lock.waiting() == 0 {
            assert!(!manual.is_finished() && core.language_lock.waiting() == 1, "the manual setter bypassed the engine lock");
            assert!(Instant::now() < deadline, "the setter did not reach the engine lock");
            std::thread::yield_now();
        }
        assert_eq!(core.config().read_json(selected), "SpeechCpp");
        drop(held);
        automatic.join().unwrap();
        manual.join().unwrap();
        core.select_local_engine_if_empty();
        assert_eq!(core.config().read_json(selected), "Deepgram");
    }

    // RV-07 (`docs/spec/atomicity.md`): the recognition engine's fallback read both language
    // settings, replaced what the engine cannot hear and wrote both back, without the language
    // lock the user's language changes are written under. A language the user chose between its
    // read and its write was put back. Nothing outside can stop the fallback between the two, so
    // the test holds the language lock as a language change does, and the fallback must wait for
    // it: once it asks for the lock, it has not written.
    #[test]
    fn the_recognition_fallback_waits_for_the_language_lock() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        korean_under_a_japanese_only_deepgram(&core);

        let held = core.language_lock.lock().unwrap();
        let fallback = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.fallback_unsupported_transcription_languages("Deepgram")
        });
        wait_until_asked(&core, &fallback);
        assert_eq!(own_language(&core), "Korean", "the fallback wrote before it had the language lock");
        drop(held);

        assert!(fallback.join().unwrap(), "the fallback replaced the language the engine cannot hear");
        assert_eq!(own_language(&core), "Japanese");
    }

    // A change of the Deepgram model checks that Deepgram is selected, then falls back. Waiting
    // for the language lock, it could see another engine chosen meanwhile, and still replaced
    // the languages Deepgram cannot hear: the next engine's own fallback, which hears them, did
    // not put them back.
    #[test]
    fn a_fallback_that_waited_while_another_engine_was_chosen_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        korean_under_a_japanese_only_deepgram(&core);

        let held = core.language_lock.lock().unwrap();
        let fallback = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.fallback_unsupported_transcription_languages("Deepgram")
        });
        wait_until_asked(&core, &fallback);
        core.config().write_json(keys::SELECTED_TRANSCRIPTION_ENGINE, json!("Groq_Whisper")).unwrap();
        drop(held);

        assert!(!fallback.join().unwrap(), "the fallback held the next engine to Deepgram's languages");
        assert_eq!(own_language(&core), "Korean");
    }
}
