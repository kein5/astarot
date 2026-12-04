//! The translation settings as Rust types (#1477): each tab's engine
//! (`SELECTED_TRANSLATION_ENGINES`), its own and its target languages (`SELECTED_YOUR_LANGUAGES`,
//! `SELECTED_TARGET_LANGUAGES`), the translation services' keys (`AUTH_KEYS`) and the device the
//! local translation runs on (`SELECTED_TRANSLATION_COMPUTE_DEVICE`).
//!
//! Each setting's check in [`schema`](super::schema) keeps the rules: which engines, languages and
//! devices there are, what a request may change and what the value keeps of a saved file. A type
//! here reads the value the check left, field by field: a field that is missing or of another type
//! reads as the field's default, which no checked value has. It writes the form the check keeps,
//! so the check passes it as it is and `config.json` holds the same bytes. The check keeps a
//! language slot as it was written, its three fields in the order they came in, and so does
//! [`LanguageChoice`].

use super::typed::SettingValue;
use serde_json::{Map, Value, json};
use std::marker::PhantomData;

/// The tabs of the translation settings, in their order (`SELECTABLE_TAB_NO_LIST`).
pub const TABS: [&str; 3] = ["1", "2", "3"];

/// The target language slots of a tab, in their order (`SELECTED_TAB_TARGET_LANGUAGES_NO_LIST`).
pub const TARGET_SLOTS: [&str; 3] = ["1", "2", "3"];

/// The one slot of a tab's own language.
pub const OWN_SLOT: &str = "1";

/// The engine of a tab by default: the local translation (CTranslate2, now ONNX).
pub const LOCAL_ENGINE: &str = "CTranslate2";

/// The translation services that take a key (`AUTH_KEYS`), in the order of the setting.
pub const KEY_SERVICES: [&str; 9] = [
    "DeepL_API",
    "Plamo_API",
    "Gemini_API",
    "OpenAI_API",
    "OpenAI_Compatible",
    "Groq_API",
    "OpenRouter_API",
    "Google_Cloud_API",
    "Papago_API",
];

/// The compute types of the CPU (`Environment::cpu_device`).
const CPU_COMPUTE_TYPES: [&str; 4] = ["auto", "float32", "int8", "int8_float32"];

fn tab_index(tab: &str) -> Option<usize> {
    TABS.iter().position(|known| *known == tab)
}

// ------------------------------------------------------------------------- the engines

/// `SELECTED_TRANSLATION_ENGINES`: the translation engine of each tab, one of
/// `SELECTABLE_TRANSLATION_ENGINE_LIST`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabEngines {
    /// In the order of [`TABS`].
    engines: [String; TABS.len()],
}

impl TabEngines {
    /// The engine of `tab`: empty for a tab that is not one of [`TABS`].
    pub fn engine(&self, tab: &str) -> &str {
        tab_index(tab).map_or("", |index| self.engines[index].as_str())
    }

    /// Gives `tab` the engine `engine`. A tab that is not one of [`TABS`] has no engine to give.
    pub fn set(&mut self, tab: &str, engine: &str) {
        if let Some(index) = tab_index(tab) {
            self.engines[index] = engine.to_owned();
        }
    }

    /// Each tab and its engine, in the order of [`TABS`].
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        TABS.iter().copied().zip(self.engines.iter().map(String::as_str))
    }
}

impl Default for TabEngines {
    /// The local translation in every tab.
    fn default() -> Self {
        Self { engines: TABS.map(|_| LOCAL_ENGINE.to_owned()) }
    }
}

impl SettingValue for TabEngines {
    fn from_stored(value: &Value) -> Self {
        Self { engines: TABS.map(|tab| value.get(tab).and_then(Value::as_str).unwrap_or(LOCAL_ENGINE).to_owned()) }
    }
    fn to_stored(&self) -> Value {
        Value::Object(self.iter().map(|(tab, engine)| (tab.to_owned(), json!(engine))).collect())
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

// ------------------------------------------------------------------------- the languages

/// A field of a language slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Language,
    Country,
    Enable,
}

impl Field {
    /// In the order of a new slot.
    const ALL: [Field; 3] = [Field::Language, Field::Country, Field::Enable];

    fn name(self) -> &'static str {
        match self {
            Field::Language => "language",
            Field::Country => "country",
            Field::Enable => "enable",
        }
    }

    fn from_name(name: &str) -> Option<Field> {
        Field::ALL.into_iter().find(|field| field.name() == name)
    }
}

/// One language slot of a tab (`{"language", "country", "enable"}`): a language of the
/// transcription table, its country, and whether the tab uses it.
///
/// It keeps the order its fields were written in, as the check keeps a slot: a slot the core
/// moves (a swap) or changes (a fallback) is written back in that order. Two slots that hold the
/// same are equal whatever that order.
#[derive(Clone, Debug)]
pub struct LanguageChoice {
    pub language: String,
    pub country: String,
    /// The tab uses the slot. A tab's own language is always used.
    pub enable: bool,
    order: [Field; 3],
}

impl LanguageChoice {
    /// A new slot, its fields in the order `language`, `country`, `enable`.
    pub fn new(language: impl Into<String>, country: impl Into<String>, enable: bool) -> Self {
        Self { language: language.into(), country: country.into(), enable, order: Field::ALL }
    }

    /// The slot `value` as the check left it; a field that is missing or of another type is
    /// `default`'s.
    fn read(value: &Value, default: &LanguageChoice) -> Self {
        let text = |field: Field, default: &str| value.get(field.name()).and_then(Value::as_str).unwrap_or(default).to_owned();
        // The fields in the order they were written, then those that are missing.
        let mut order: Vec<Field> = value.as_object().into_iter().flat_map(Map::keys).filter_map(|name| Field::from_name(name)).collect();
        for field in Field::ALL {
            if !order.contains(&field) {
                order.push(field);
            }
        }
        Self {
            language: text(Field::Language, &default.language),
            country: text(Field::Country, &default.country),
            enable: value.get(Field::Enable.name()).and_then(Value::as_bool).unwrap_or(default.enable),
            order: [order[0], order[1], order[2]],
        }
    }

    /// The slot with its fields in the order of `names`, as a request wrote them: `None` unless
    /// `names` are `language`, `country` and `enable`, each once.
    pub fn ordered_as<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let order: Vec<Field> = names.into_iter().map(Field::from_name).collect::<Option<_>>()?;
        if !Field::ALL.iter().all(|field| order.contains(field)) {
            return None;
        }
        self.order = order.try_into().ok()?;
        Some(self)
    }

    /// The slot as the setting stores it, its fields in their order.
    pub fn to_value(&self) -> Value {
        let field = |field: Field| match field {
            Field::Language => json!(self.language),
            Field::Country => json!(self.country),
            Field::Enable => json!(self.enable),
        };
        Value::Object(self.order.iter().map(|name| (name.name().to_owned(), field(*name))).collect())
    }
}

impl PartialEq for LanguageChoice {
    fn eq(&self, other: &Self) -> bool {
        (&self.language, &self.country, self.enable) == (&other.language, &other.country, other.enable)
    }
}

impl Eq for LanguageChoice {}

/// The language slots of one tab, in their order: a tab's own language in its one slot, or its
/// three target languages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabSlots {
    slots: Vec<(&'static str, LanguageChoice)>,
}

/// The slots of a tab that is not one of [`TABS`].
static NO_SLOTS: TabSlots = TabSlots { slots: Vec::new() };

impl TabSlots {
    /// The slot named `slot`, if the tab has it.
    pub fn get(&self, slot: &str) -> Option<&LanguageChoice> {
        self.slots.iter().find(|(name, _)| *name == slot).map(|(_, choice)| choice)
    }

    /// The slot named `slot`, to change.
    pub fn get_mut(&mut self, slot: &str) -> Option<&mut LanguageChoice> {
        self.slots.iter_mut().find(|(name, _)| *name == slot).map(|(_, choice)| choice)
    }

    /// The first slot: a tab's own language, or its first target.
    pub fn first(&self) -> Option<&LanguageChoice> {
        self.slots.first().map(|(_, choice)| choice)
    }

    /// The first slot, to change or to swap.
    pub fn first_mut(&mut self) -> Option<&mut LanguageChoice> {
        self.slots.first_mut().map(|(_, choice)| choice)
    }

    /// Each slot by its name, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &LanguageChoice)> {
        self.slots.iter().map(|(name, choice)| (*name, choice))
    }

    /// Each slot by its name, in order, to change.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&'static str, &mut LanguageChoice)> {
        self.slots.iter_mut().map(|(name, choice)| (*name, choice))
    }

    /// The slots the tab uses, by name, in order.
    pub fn enabled(&self) -> impl Iterator<Item = (&'static str, &LanguageChoice)> {
        self.iter().filter(|(_, choice)| choice.enable)
    }

    /// The slots as the setting stores them: `{slot: {"language", "country", "enable"}}`.
    pub fn to_value(&self) -> Value {
        Value::Object(self.slots.iter().map(|(name, choice)| ((*name).to_owned(), choice.to_value())).collect())
    }
}

/// What a language setting holds in each tab: its slots, and what each holds by default.
pub trait SlotsOfTab {
    /// The slots of a tab, in their order.
    const SLOTS: &'static [&'static str];
    /// What `slot` holds in a new install.
    fn default_slot(slot: &str) -> LanguageChoice;
}

/// `SELECTED_YOUR_LANGUAGES`: a tab's own language, in its one slot. Japanese by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {}

impl SlotsOfTab for Own {
    const SLOTS: &'static [&'static str] = &[OWN_SLOT];
    fn default_slot(_: &str) -> LanguageChoice {
        LanguageChoice::new("Japanese", "Japan", true)
    }
}

/// `SELECTED_TARGET_LANGUAGES`: a tab's three target languages. English by default, the first slot
/// used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Targets {}

impl SlotsOfTab for Targets {
    const SLOTS: &'static [&'static str] = &TARGET_SLOTS;
    fn default_slot(slot: &str) -> LanguageChoice {
        LanguageChoice::new("English", "United States", slot == TARGET_SLOTS[0])
    }
}

/// A language setting: the slots of each tab of [`TABS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabLanguages<S> {
    /// In the order of [`TABS`], each with every slot of `S`.
    tabs: [TabSlots; TABS.len()],
    side: PhantomData<fn() -> S>,
}

/// `SELECTED_YOUR_LANGUAGES`.
pub type YourLanguages = TabLanguages<Own>;
/// `SELECTED_TARGET_LANGUAGES`.
pub type TargetLanguages = TabLanguages<Targets>;

impl<S: SlotsOfTab> TabLanguages<S> {
    /// The slots of `tab`: none for a tab that is not one of [`TABS`].
    pub fn tab(&self, tab: &str) -> &TabSlots {
        tab_index(tab).map_or(&NO_SLOTS, |index| &self.tabs[index])
    }

    /// The slots of `tab`, to change.
    pub fn tab_mut(&mut self, tab: &str) -> Option<&mut TabSlots> {
        tab_index(tab).map(|index| &mut self.tabs[index])
    }

    /// Each tab and its slots, in the order of [`TABS`].
    pub fn tabs(&self) -> impl Iterator<Item = (&'static str, &TabSlots)> {
        TABS.iter().copied().zip(&self.tabs)
    }
}

impl<S: SlotsOfTab> Default for TabLanguages<S> {
    fn default() -> Self {
        Self::from_stored(&Value::Null)
    }
}

impl<S: SlotsOfTab> SettingValue for TabLanguages<S> {
    fn from_stored(value: &Value) -> Self {
        let tabs = TABS.map(|tab| TabSlots {
            slots: S::SLOTS.iter().map(|slot| (*slot, LanguageChoice::read(&value[tab][*slot], &S::default_slot(slot)))).collect(),
        });
        Self { tabs, side: PhantomData }
    }
    fn to_stored(&self) -> Value {
        Value::Object(self.tabs().map(|(tab, slots)| (tab.to_owned(), slots.to_value())).collect())
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

// ------------------------------------------------------------------------- the keys

/// `AUTH_KEYS`: the key of each translation service of [`KEY_SERVICES`], or none. The key store
/// keeps them (`secrets`); in memory the setting holds them all. Its `Debug` names the services
/// that have a key, never a key.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AuthKeys {
    /// In the order of [`KEY_SERVICES`].
    keys: [Option<String>; KEY_SERVICES.len()],
}

impl AuthKeys {
    fn index(service: &str) -> Option<usize> {
        KEY_SERVICES.iter().position(|known| *known == service)
    }

    /// The key saved for `service`: none if there is none, or if the service takes no key here.
    pub fn get(&self, service: &str) -> Option<&str> {
        Self::index(service).and_then(|index| self.keys[index].as_deref())
    }

    /// Whether a key that is not empty is saved for `service`.
    pub fn has(&self, service: &str) -> bool {
        self.get(service).is_some_and(|key| !key.is_empty())
    }

    /// Sets the key of `service`, or removes it. `false`, and nothing changed, for a service that
    /// takes no key here.
    pub fn set(&mut self, service: &str, key: Option<&str>) -> bool {
        let Some(index) = Self::index(service) else { return false };
        self.keys[index] = key.map(str::to_owned);
        true
    }
}

impl std::fmt::Debug for AuthKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kept: Vec<&str> = KEY_SERVICES.iter().zip(&self.keys).filter(|(_, key)| key.is_some()).map(|(service, _)| *service).collect();
        f.debug_struct("AuthKeys").field("kept", &kept).finish()
    }
}

impl SettingValue for AuthKeys {
    fn from_stored(value: &Value) -> Self {
        Self { keys: KEY_SERVICES.map(|service| value.get(service).and_then(Value::as_str).map(str::to_owned)) }
    }
    fn to_stored(&self) -> Value {
        Value::Object(KEY_SERVICES.iter().zip(&self.keys).map(|(service, key)| ((*service).to_owned(), json!(key))).collect())
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

// ------------------------------------------------------------------------- the device

/// `SELECTED_TRANSLATION_COMPUTE_DEVICE`: one device of `SELECTABLE_COMPUTE_DEVICE_LIST`, as the
/// list gives it (the check stores the list's entry). A field that is missing or of another type
/// is the CPU's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeDevice {
    /// `cpu`, or the ONNX Runtime execution provider (`cuda`, `directml`).
    pub device: String,
    pub device_index: u32,
    /// What the UI shows.
    pub device_name: String,
    /// The compute types the local translation takes on it.
    pub compute_types: Vec<String>,
    /// A GPU build set up during this run: the next start loads it. The list writes it only when
    /// it is true.
    pub restart_required: bool,
}

impl ComputeDevice {
    /// The CPU, the first device of every list.
    pub fn cpu() -> Self {
        Self {
            device: "cpu".into(),
            device_index: 0,
            device_name: "cpu".into(),
            compute_types: CPU_COMPUTE_TYPES.map(str::to_owned).to_vec(),
            restart_required: false,
        }
    }
}

impl Default for ComputeDevice {
    fn default() -> Self {
        Self::cpu()
    }
}

impl SettingValue for ComputeDevice {
    fn from_stored(value: &Value) -> Self {
        let cpu = Self::cpu();
        let text = |field: &str, default: String| value.get(field).and_then(Value::as_str).map_or(default, str::to_owned);
        let compute_types = value
            .get("compute_types")
            .and_then(Value::as_array)
            .map_or(cpu.compute_types, |types| types.iter().filter_map(Value::as_str).map(str::to_owned).collect());
        Self {
            device: text("device", cpu.device),
            device_index: value.get("device_index").and_then(Value::as_u64).and_then(|index| u32::try_from(index).ok()).unwrap_or(cpu.device_index),
            device_name: text("device_name", cpu.device_name),
            compute_types,
            restart_required: value.get("restart_required") == Some(&Value::Bool(true)),
        }
    }
    fn to_stored(&self) -> Value {
        let mut device = Map::new();
        device.insert("device".into(), json!(self.device));
        device.insert("device_index".into(), json!(self.device_index));
        device.insert("device_name".into(), json!(self.device_name));
        device.insert("compute_types".into(), json!(self.compute_types));
        if self.restart_required {
            device.insert("restart_required".into(), json!(true));
        }
        Value::Object(device)
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}
