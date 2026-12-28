//! The settings whose value is an object of the core's own, as Rust types (#1477): the
//! experimental features, the route switches, each speech engine's voice, the avatar link's parameters
//! and the message formats.
//!
//! Each setting's check in [`schema`](super::schema) keeps the rules: which fields a request may
//! change and what the value keeps of a saved file. A type here reads the value the check left,
//! field by field, as the readers of the JSON did: a field that is missing or of another type
//! gives the field's empty value or its default, which no checked value has. It writes the form
//! the check keeps, so the check passes it as it is.

use super::bootstrap::{Theme, ThemeColors};
use super::schema::{AVATAR_PARAMETER_NAMES, EXPERIMENTAL_FEATURE_IDS, SAVED_PHRASE_IDS};
use super::typed::SettingValue;
use super::{Config, keys};
use astarot_tts::settings::{ENGINES, EngineVoice, IRODORI_CPU, SPEECHCPP, VoiceSettings};
use serde_json::{Map, Number, Value, json};

/// `LEGACY_MODEL_DOWNLOAD_CONSENTS` (#1477): consent timestamps or markers for downloads from
/// earlier versions, by model id, preserving entry order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LegacyModelConsents {
    entries: Vec<(String, String)>,
}

impl LegacyModelConsents {
    pub fn get(&self, model: &str) -> Option<&str> {
        self.entries.iter().find(|(id, _)| id == model).map(|(_, consent)| consent.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(id, consent)| (id.as_str(), consent.as_str()))
    }
}

impl SettingValue for LegacyModelConsents {
    fn from_stored(value: &Value) -> Self {
        let entries = value
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
            .collect();
        Self { entries }
    }

    fn to_stored(&self) -> Value {
        let map: Map<String, Value> = self.entries.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        Value::Object(map)
    }

    fn holds(value: &Value) -> bool {
        value.as_object().is_some_and(|object| object.values().all(Value::is_string))
    }
}

/// Live availability map (`SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT`,
/// `SELECTABLE_TRANSLATION_ENGINE_STATUS`, `SELECTABLE_TRANSCRIPTION_ENGINE_STATUS`, #1477),
/// preserving entry order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvailabilityMap {
    entries: Vec<(String, bool)>,
}

impl AvailabilityMap {
    pub fn get(&self, name: &str) -> Option<bool> {
        self.entries.iter().find(|(id, _)| id == name).map(|(_, available)| *available)
    }

    pub fn is_available(&self, name: &str) -> bool {
        self.get(name) == Some(true)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, bool)> {
        self.entries.iter().map(|(id, available)| (id.as_str(), *available))
    }
}

impl SettingValue for AvailabilityMap {
    fn from_stored(value: &Value) -> Self {
        let entries = value
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.as_bool().unwrap_or(false)))
            .collect();
        Self { entries }
    }

    fn to_stored(&self) -> Value {
        let map: Map<String, Value> = self.entries.iter().map(|(k, v)| (k.clone(), Value::Bool(*v))).collect();
        Value::Object(map)
    }

    fn holds(value: &Value) -> bool {
        value.as_object().is_some_and(|object| object.values().all(Value::is_boolean))
    }
}

/// `DEEPGRAM_MODEL_LANGUAGES` (#1477): supported language codes per Deepgram model, preserving
/// entry order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelLanguages {
    entries: Vec<(String, Vec<String>)>,
}

impl ModelLanguages {
    pub fn get(&self, model: &str) -> Option<&[String]> {
        self.entries.iter().find(|(id, _)| id == model).map(|(_, langs)| langs.as_slice())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.entries.iter().map(|(id, langs)| (id.as_str(), langs.as_slice()))
    }
}

impl SettingValue for ModelLanguages {
    fn from_stored(value: &Value) -> Self {
        let entries = value
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| {
                let langs = v.as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect();
                Some((k.clone(), langs))
            })
            .collect();
        Self { entries }
    }

    fn to_stored(&self) -> Value {
        let map: Map<String, Value> = self.entries.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        Value::Object(map)
    }

    fn holds(value: &Value) -> bool {
        value
            .as_object()
            .is_some_and(|object| object.values().all(|v| v.as_array().is_some_and(|a| a.iter().all(Value::is_string))))
    }
}

/// A window's saved place and size (`MAIN_WINDOW_GEOMETRY` and `SETTINGS_WINDOW_GEOMETRY`, #1477):
/// four whole numbers (`x_pos`, `y_pos`, `width`, `height`), defaulting to the built-in size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedWindowGeometry {
    pub x_pos: i64,
    pub y_pos: i64,
    pub width: i64,
    pub height: i64,
}

impl Default for SavedWindowGeometry {
    fn default() -> Self {
        Self { x_pos: 0, y_pos: 0, width: 870, height: 654 }
    }
}

impl SettingValue for SavedWindowGeometry {
    fn from_stored(value: &Value) -> Self {
        let default = Self::default();
        let int = |key: &str, fallback: i64| value.get(key).and_then(Value::as_i64).unwrap_or(fallback);
        Self {
            x_pos: int("x_pos", default.x_pos),
            y_pos: int("y_pos", default.y_pos),
            width: int("width", default.width),
            height: int("height", default.height),
        }
    }

    fn to_stored(&self) -> Value {
        json!({ "x_pos": self.x_pos, "y_pos": self.y_pos, "width": self.width, "height": self.height })
    }

    fn holds(value: &Value) -> bool {
        let Some(object) = value.as_object() else { return false };
        object.len() == 4
            && ["x_pos", "y_pos", "width", "height"]
                .iter()
                .all(|key| object.get(*key).is_some_and(|v| v.as_i64().is_some()))
    }
}

/// `THEME` (#965, #1477): the active preset id and the user's own base and accent `#rrggbb`
/// colours in lower case.
impl SettingValue for Theme {
    fn from_stored(value: &Value) -> Self {
        let text = |part: Option<&Value>| part.and_then(Value::as_str).unwrap_or_default().to_owned();
        let custom = value.get("custom");
        Theme {
            preset: text(value.get("preset")),
            custom: ThemeColors {
                base: text(custom.and_then(|c| c.get("base"))),
                accent: text(custom.and_then(|c| c.get("accent"))),
            },
        }
    }

    fn to_stored(&self) -> Value {
        json!({
            "preset": self.preset,
            "custom": { "base": self.custom.base, "accent": self.custom.accent },
        })
    }

    fn holds(value: &Value) -> bool {
        super::schema::normalize_theme(value).is_some_and(|normalized| normalized == *value)
    }
}

/// One entry in [`HotkeyBindings`]: unbound (`null`), a chord of key names, or another JSON shape
/// preserved from a newer version for lossless round-trips.
#[derive(Clone, Debug, PartialEq)]
pub enum HotkeyEntry {
    Unbound,
    Keys(Vec<String>),
    Other(Value),
}

impl HotkeyEntry {
    fn from_value(value: &Value) -> Self {
        match value {
            Value::Null => Self::Unbound,
            Value::Array(items) if items.iter().all(Value::is_string) => {
                Self::Keys(items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            }
            other => Self::Other(other.clone()),
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Unbound => Value::Null,
            Self::Keys(keys) => json!(keys),
            Self::Other(value) => value.clone(),
        }
    }

    pub fn keys(&self) -> Option<&[String]> {
        match self {
            Self::Keys(keys) => Some(keys),
            Self::Unbound | Self::Other(_) => None,
        }
    }
}

/// `HOTKEYS` and `HOTKEYS_EXTRA` (#1477): action ids mapped to their hotkey bindings, preserving
/// entry order and unknown entries loaded from newer versions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HotkeyBindings {
    entries: Vec<(String, HotkeyEntry)>,
}

impl HotkeyBindings {
    pub fn get(&self, action: &str) -> Option<&HotkeyEntry> {
        self.entries.iter().find(|(id, _)| id == action).map(|(_, entry)| entry)
    }

    pub fn keys(&self, action: &str) -> Option<&[String]> {
        self.get(action).and_then(HotkeyEntry::keys)
    }

    pub fn set_keys(&mut self, action: impl Into<String>, keys: Option<Vec<String>>) {
        let action = action.into();
        let entry = keys.map_or(HotkeyEntry::Unbound, HotkeyEntry::Keys);
        if let Some((_, existing)) = self.entries.iter_mut().find(|(id, _)| *id == action) {
            *existing = entry;
        } else {
            self.entries.push((action, entry));
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &HotkeyEntry)> {
        self.entries.iter().map(|(id, entry)| (id.as_str(), entry))
    }
}

impl SettingValue for HotkeyBindings {
    fn from_stored(value: &Value) -> Self {
        let entries = value
            .as_object()
            .into_iter()
            .flatten()
            .map(|(id, entry)| (id.clone(), HotkeyEntry::from_value(entry)))
            .collect();
        Self { entries }
    }

    fn to_stored(&self) -> Value {
        let map: Map<String, Value> = self
            .entries
            .iter()
            .map(|(id, entry)| (id.clone(), entry.to_value()))
            .collect();
        Value::Object(map)
    }

    fn holds(value: &Value) -> bool {
        value
            .as_object()
            .is_some_and(|object| object.values().all(|entry| entry.is_null() || entry.is_array()))
    }
}

/// Audio attached to a [`SavedPhrase`] (#1746): either a user-chosen WAV file or a recording of
/// the slot's phrase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavedPhraseAudio {
    File { file: String, name: String, ms: u64 },
    Recording { file: String, text: String, converted: bool, ms: u64 },
}

impl SavedPhraseAudio {
    pub fn file(&self) -> &str {
        match self {
            Self::File { file, .. } | Self::Recording { file, .. } => file,
        }
    }

    fn from_value(value: &Value) -> Option<Self> {
        let audio = value.as_object()?;
        let file = audio.get("file")?.as_str()?.to_owned();
        let ms = audio.get("ms")?.as_u64()?;
        match audio.get("source")?.as_str()? {
            "file" => Some(Self::File {
                file,
                name: audio.get("name")?.as_str()?.to_owned(),
                ms,
            }),
            "recording" => Some(Self::Recording {
                file,
                text: audio.get("text")?.as_str()?.to_owned(),
                converted: audio.get("converted")?.as_bool()?,
                ms,
            }),
            _ => None,
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::File { file, name, ms } => json!({ "file": file, "source": "file", "name": name, "ms": ms }),
            Self::Recording { file, text, converted, ms } => {
                json!({ "file": file, "source": "recording", "text": text, "converted": converted, "ms": ms })
            }
        }
    }
}

/// One slot of [`SavedPhrases`]: its phrase text and optional attached audio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedPhrase {
    pub text: String,
    pub audio: Option<SavedPhraseAudio>,
}

/// `SAVED_PHRASES` (#445, #1746, #1477): the eight saved-phrase slots in [`SAVED_PHRASE_IDS`]
/// order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedPhrases {
    slots: [SavedPhrase; SAVED_PHRASE_IDS.len()],
}

impl SavedPhrases {
    pub fn get(&self, slot: &str) -> Option<&SavedPhrase> {
        let index = SAVED_PHRASE_IDS.iter().position(|id| *id == slot)?;
        self.slots.get(index)
    }

    pub fn get_mut(&mut self, slot: &str) -> Option<&mut SavedPhrase> {
        let index = SAVED_PHRASE_IDS.iter().position(|id| *id == slot)?;
        self.slots.get_mut(index)
    }
}

impl SettingValue for SavedPhrases {
    fn from_stored(value: &Value) -> Self {
        let slots = std::array::from_fn(|index| {
            let entry = value.get(SAVED_PHRASE_IDS[index]);
            let text = entry
                .and_then(|slot| slot.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let audio = entry
                .and_then(|slot| slot.get("audio"))
                .and_then(SavedPhraseAudio::from_value);
            SavedPhrase { text, audio }
        });
        Self { slots }
    }

    fn to_stored(&self) -> Value {
        let map: Map<String, Value> = SAVED_PHRASE_IDS
            .iter()
            .zip(&self.slots)
            .map(|(id, slot)| {
                let mut entry = json!({ "text": slot.text });
                if let Some(audio) = &slot.audio {
                    entry["audio"] = audio.to_value();
                }
                ((*id).to_owned(), entry)
            })
            .collect();
        Value::Object(map)
    }

    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// A checked OCR capture area (desktop or VR). Keep integers and decimals distinct in config.json.
/// An unreadable area selects the whole view, as it did before typed reads.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureRegion(Option<[Number; 4]>);

impl CaptureRegion {
    fn parts(value: &Value) -> Option<[Number; 4]> {
        let part = |key: &str| value.get(key)?.as_number().cloned();
        Some([part("x")?, part("y")?, part("width")?, part("height")?])
    }

    /// Left, top, width and height as fractions of the view.
    pub fn coordinates(&self) -> Option<[f64; 4]> {
        let [x, y, width, height] = self.0.as_ref()?;
        Some([x.as_f64()?, y.as_f64()?, width.as_f64()?, height.as_f64()?])
    }
}

impl SettingValue for CaptureRegion {
    fn from_stored(value: &Value) -> Self {
        Self(Self::parts(value))
    }

    fn to_stored(&self) -> Value {
        let Some([x, y, width, height]) = &self.0 else { return Value::Null };
        json!({"x": x, "y": y, "width": width, "height": height})
    }

    fn holds(value: &Value) -> bool {
        super::schema::valid_ocr_region(value)
    }
}

/// `EXPERIMENTAL_FEATURES`: the experimental features the user turned on (#361), one switch per
/// id of [`EXPERIMENTAL_FEATURE_IDS`]. Only a `true` turns a feature on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExperimentalFeatures {
    /// The ids of the features that are on, in the order of the list.
    on: Vec<&'static str>,
}

impl ExperimentalFeatures {
    /// Whether the user turned the feature `id` on.
    pub fn is_on(&self, id: &str) -> bool {
        self.on.contains(&id)
    }

    pub fn talk_ai_enabled(&self) -> bool {
        self.is_on("talk_ai_conversation")
    }

    /// The saved proxy preference is dormant while Talk AI is off.
    pub fn talk_ai_proxy_enabled(&self) -> bool {
        self.talk_ai_enabled() && self.is_on("talk_ai_proxy")
    }

    /// The saved Codex Talk AI preference is dormant while Talk AI is off (Issue #3038, ADR-043).
    pub fn talk_ai_codex_enabled(&self) -> bool {
        self.talk_ai_enabled() && self.is_on("talk_ai_codex")
    }

    pub fn external_cli_translation_enabled(&self) -> bool {
        self.is_on("external_cli_translation")
    }
}

impl SettingValue for ExperimentalFeatures {
    fn from_stored(value: &Value) -> Self {
        let on = EXPERIMENTAL_FEATURE_IDS.iter().copied().filter(|id| value.get(*id).and_then(Value::as_bool) == Some(true));
        Self { on: on.collect() }
    }
    fn to_stored(&self) -> Value {
        Value::Object(EXPERIMENTAL_FEATURE_IDS.iter().map(|id| (id.to_string(), Value::Bool(self.is_on(id)))).collect())
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// The routes of [`RouteSwitches`] (#1077), in the order the setting keeps them: the user's own voice
/// and typed chat to VRChat's chatbox, and the other party's voice and chatbox to the VR subtitles.
pub const ROUTE_IDS: &[&str] = &["mic_chatbox", "chat_chatbox", "speaker_caption", "ocr_caption"];

/// One route of [`RouteSwitches`]: whether its output takes the input, and whether it takes the
/// translation as well as the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteSwitch {
    pub on: bool,
    pub translate: bool,
}

impl Default for RouteSwitch {
    /// On and translated: what every route did before it had a switch.
    fn default() -> Self {
        Self { on: true, translate: true }
    }
}

/// `ROUTE_SWITCHES` (#1077): the switches of the routes whose output had none of its own. The main switches still turn the inputs (mic input,
/// listening, chat reading) and translation as a whole; a route here only chooses whether its output
/// takes what the input gives, and whether with the translation. A route that is missing, or a field
/// of another type, reads as on and translated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteSwitches {
    routes: [RouteSwitch; ROUTE_IDS.len()],
}

impl RouteSwitches {
    pub fn get_mut(&mut self, id: &str) -> Option<&mut RouteSwitch> {
        let index = ROUTE_IDS.iter().position(|known| *known == id)?;
        self.routes.get_mut(index)
    }

    /// Apply a plan without widening the device's live settings.
    pub(crate) fn limit_to(&mut self, plan: &Self) {
        for (gate, edge) in self.routes.iter_mut().zip(&plan.routes) {
            gate.on &= edge.on;
            gate.translate &= edge.translate;
        }
    }

    /// The switch of route `id`; a route this version does not know reads as on and translated.
    pub fn get(&self, id: &str) -> RouteSwitch {
        ROUTE_IDS.iter().position(|known| *known == id).map(|index| self.routes[index]).unwrap_or_default()
    }
}

impl SettingValue for RouteSwitches {
    fn from_stored(value: &Value) -> Self {
        let routes = std::array::from_fn(|index| {
            let route = &value[ROUTE_IDS[index]];
            let field = |name: &str| route.get(name).and_then(Value::as_bool).unwrap_or(true);
            RouteSwitch { on: field("on"), translate: field("translate") }
        });
        Self { routes }
    }
    fn to_stored(&self) -> Value {
        let routes: Map<String, Value> = ROUTE_IDS
            .iter()
            .zip(&self.routes)
            .map(|(id, route)| (id.to_string(), json!({ "on": route.on, "translate": route.translate })))
            .collect();
        Value::Object(routes)
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// `TTS_ENGINE_VOICES`: the voice last chosen for each engine but speech.cpp. The speech settings hold
/// a voice for the engine they use alone, and a node of a workflow may read with another engine: it
/// takes the voice here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineVoices(std::collections::BTreeMap<String, EngineVoice>);

impl EngineVoices {
    /// The voice last chosen for each engine, with the one the speech settings read with now.
    pub fn of(config: &Config) -> Self {
        let mut voices = config.read(keys::TTS_ENGINE_VOICES);
        voices.remember(&config.read(keys::VOICE_SETTINGS));
        voices
    }

    pub fn get(&self, engine: &str) -> Option<&EngineVoice> {
        self.0.get(engine)
    }

    /// Keeps the voice `settings` read Japanese with, where their engine has voices of its own and
    /// one is chosen. Answers whether that changed anything.
    pub(crate) fn remember(&mut self, settings: &VoiceSettings) -> bool {
        if settings.japanese_engine == SPEECHCPP || settings.engine_voice_id.is_empty() {
            return false;
        }
        let voice = EngineVoice {
            id: settings.engine_voice_id.clone(),
            speaker: settings.engine_voice_speaker.clone(),
            style: settings.engine_voice_style.clone(),
        };
        self.0.insert(settings.japanese_engine.clone(), voice.clone()) != Some(voice)
    }

    /// Whether the speech settings take `voice` as their own.
    pub(crate) fn takes(voice: &EngineVoice) -> bool {
        let settings = json!({ "engine_voice_id": voice.id, "engine_voice_speaker": voice.speaker, "engine_voice_style": voice.style });
        VoiceSettings::from_value(&settings).is_ok_and(|settings| !settings.engine_voice_id.is_empty())
    }

    /// The same voices with `voice` for `engine`.
    pub fn with(mut self, engine: &str, voice: EngineVoice) -> Self {
        self.0.insert(engine.to_owned(), voice);
        self
    }

    /// The value as the setting keeps it, or `None` for one of another shape. An engine this
    /// version does not know is left out, so a file saved by a later version still loads.
    pub(crate) fn normalize(value: &Value) -> Option<Value> {
        let mut voices = Self::default();
        for (engine, voice) in value.as_object()? {
            let text = |field: &str| voice.get(field).and_then(Value::as_str).map(str::to_owned);
            let voice = EngineVoice { id: text("id")?, speaker: text("speaker")?, style: text("style")? };
            if engine == SPEECHCPP || engine == IRODORI_CPU || !ENGINES.contains(&engine.as_str()) {
                continue;
            }
            if !Self::takes(&voice) {
                return None;
            }
            voices.0.insert(engine.clone(), voice);
        }
        Some(voices.to_stored())
    }
}

impl SettingValue for EngineVoices {
    fn from_stored(value: &Value) -> Self {
        let voice = |value: &Value| {
            let text = |field: &str| value.get(field).and_then(Value::as_str).unwrap_or_default().to_owned();
            EngineVoice { id: text("id"), speaker: text("speaker"), style: text("style") }
        };
        Self(value.as_object().into_iter().flatten().map(|(engine, value)| (engine.clone(), voice(value))).collect())
    }
    fn to_stored(&self) -> Value {
        let voices = self.0.iter().map(|(engine, voice)| (engine.clone(), json!({ "id": voice.id, "speaker": voice.speaker, "style": voice.style })));
        Value::Object(voices.collect())
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// `AVATAR_PARAMETERS` (#382): the avatar link's parts and the parameter name of each part. A
/// part's switch is on unless the value says `false`, and a part's name is its default unless the
/// value gives one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvatarParameters {
    /// The app's state goes to the avatar.
    pub state: bool,
    /// The avatar's toggles work the app.
    pub controls: bool,
    /// The badge of the talk AI's proxy conversation (#1566).
    pub proxy: bool,
    /// Each part's parameter name, in the order of [`AVATAR_PARAMETER_NAMES`].
    names: [String; AVATAR_PARAMETER_NAMES.len()],
}

impl AvatarParameters {
    /// The parameter name of `part`, below `/avatar/parameters/`. `None` for an empty name, which
    /// sends and hears nothing, and for a part the link does not have.
    pub fn name(&self, part: &str) -> Option<&str> {
        let index = AVATAR_PARAMETER_NAMES.iter().position(|(known, _)| *known == part)?;
        Some(self.names[index].as_str()).filter(|name| !name.is_empty())
    }
}

impl Default for AvatarParameters {
    /// Every part on, under its default name.
    fn default() -> Self {
        Self::from_stored(&Value::Null)
    }
}

impl SettingValue for AvatarParameters {
    fn from_stored(value: &Value) -> Self {
        let switch = |part: &str| value.get(part).and_then(Value::as_bool).unwrap_or(true);
        let names = std::array::from_fn(|index| {
            let (part, default) = AVATAR_PARAMETER_NAMES[index];
            value.get("names").and_then(|names| names.get(part)).and_then(Value::as_str).unwrap_or(default).to_string()
        });
        Self { state: switch("state"), controls: switch("controls"), proxy: switch("proxy"), names }
    }
    fn to_stored(&self) -> Value {
        let names: Map<String, Value> =
            AVATAR_PARAMETER_NAMES.iter().zip(&self.names).map(|((part, _), name)| (part.to_string(), json!(name))).collect();
        json!({ "state": self.state, "controls": self.controls, "proxy": self.proxy, "names": names })
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// `SEND_MESSAGE_FORMAT_PARTS` and `RECEIVED_MESSAGE_FORMAT_PARTS`: how a message and its
/// translations are joined (`messageFormatter`). A text that is missing reads as empty.
///
/// The check keeps a format in the order of its fields as it was given, and this type writes
/// them in the order of the default. Both have the same fields, and `config.json` keeps the order
/// of the value that was set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageFormat {
    /// Around the original.
    pub message: MessageAffixes,
    /// Between the original and the translations.
    pub separator: String,
    /// Around the translations, and between them.
    pub translation: TranslationAffixes,
    /// The translations come before the original.
    pub translation_first: bool,
}

/// The texts around the original of a [`MessageFormat`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAffixes {
    pub prefix: String,
    pub suffix: String,
}

/// The texts around and between the translations of a [`MessageFormat`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslationAffixes {
    pub prefix: String,
    pub separator: String,
    pub suffix: String,
}

impl SettingValue for MessageFormat {
    fn from_stored(value: &Value) -> Self {
        let text = |part: &Value| part.as_str().unwrap_or_default().to_string();
        let message = &value["message"];
        let translation = &value["translation"];
        Self {
            message: MessageAffixes { prefix: text(&message["prefix"]), suffix: text(&message["suffix"]) },
            separator: text(&value["separator"]),
            translation: TranslationAffixes {
                prefix: text(&translation["prefix"]),
                separator: text(&translation["separator"]),
                suffix: text(&translation["suffix"]),
            },
            translation_first: value["translation_first"] == true,
        }
    }
    fn to_stored(&self) -> Value {
        let MessageFormat { message, separator, translation, translation_first } = self;
        json!({
            "message": { "prefix": message.prefix, "suffix": message.suffix },
            "separator": separator,
            "translation": { "prefix": translation.prefix, "separator": translation.separator, "suffix": translation.suffix },
            "translation_first": translation_first,
        })
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// `EXTERNAL_CLI_TRANSLATION`: experimental external CLI translation provider settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalCliTranslation(pub astarot_translation::cli::CliConfig);

impl SettingValue for ExternalCliTranslation {
    fn from_stored(value: &Value) -> Self {
        use astarot_translation::cli::{CliConfig, CliEffort, CliOutputFormat, CliPreset, DEFAULT_TIMEOUT_SECS};
        let preset = value
            .get("preset")
            .and_then(Value::as_str)
            .and_then(CliPreset::parse)
            .unwrap_or_default();
        let executable = value.get("executable").and_then(Value::as_str).unwrap_or("").to_string();
        let args = value
            .get("args")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let model = value.get("model").and_then(Value::as_str).unwrap_or("").to_string();
        let effort = value
            .get("effort")
            .and_then(Value::as_str)
            .and_then(CliEffort::parse)
            .unwrap_or_default();
        let output_format = value
            .get("output_format")
            .and_then(Value::as_str)
            .and_then(CliOutputFormat::parse)
            .unwrap_or_else(|| preset.default_output_format());
        let timeout_secs = value
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_TIMEOUT_SECS);
        let consent_confirmed = value.get("consent_confirmed").and_then(Value::as_bool).unwrap_or(false);
        Self(CliConfig {
            preset,
            executable,
            args,
            model,
            effort,
            output_format,
            timeout_secs,
            consent_confirmed,
        })
    }

    fn to_stored(&self) -> Value {
        let c = &self.0;
        json!({
            "preset": c.preset.as_str(),
            "executable": c.executable,
            "args": c.args,
            "model": c.model,
            "effort": c.effort.as_str(),
            "output_format": c.output_format.as_str(),
            "timeout_secs": c.clamped_timeout_secs(),
            "consent_confirmed": c.consent_confirmed,
        })
    }

    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}
