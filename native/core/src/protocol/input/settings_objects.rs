//! Object- and list-valued setting updates decoded at the IPC boundary (#1476).
//!
//! Each type decodes the JSON its `/set/data/*` endpoint takes, following the rule the setting's
//! check in [`crate::config::schema`] has always used: full-object settings keep or replace their
//! fields, partial-update settings carry only the fields the request names so the merge still runs
//! under the config lock (AR-07), and invalid requests decode to `None` (or carry the rejected
//! value when the endpoint echoes it).

use super::{FromRequest, ObjectSetting, exactly, merged};
use crate::config::schema::{
    AVATAR_PARAMETER_NAMES, EXPERIMENTAL_FEATURE_IDS, EXTRA_HOTKEYS, SAVED_PHRASE_IDS, SAVED_PHRASE_MAX_CHARS,
    breaks_a_line, is_known_hotkey, is_valid_avatar_parameter_name,
};
use crate::config::{MessageAffixes, MessageFormat, ROUTE_IDS, TranslationAffixes};
use astarot_talk_ai::proxy::address::{MAX_NAMES, valid_name};
use astarot_translation::cli::{
    CliEffort, CliOutputFormat, CliPreset, MAX_CUSTOM_ARGS, MAX_CUSTOM_ARG_CHARS, MAX_EXECUTABLE_CHARS,
    MAX_MODEL_CHARS, MAX_TIMEOUT_SECS, MIN_TIMEOUT_SECS,
};
use serde_json::{Map, Number, Value, json};
use std::collections::HashSet;

fn int_number(value: &Value) -> Option<Number> {
    match value {
        Value::Number(number) if number.is_i64() || number.is_u64() => Some(number.clone()),
        _ => None,
    }
}

fn is_safe_cli_string(value: &str, max_chars: usize) -> bool {
    value.chars().count() <= max_chars && !value.chars().any(char::is_control)
}

/// `/set/data/main_window_geometry` and `/set/data/settings_window_geometry`: an object with
/// `x_pos`, `y_pos`, `width` and `height`. A field that is not an integer is `None` and keeps the
/// saved value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowGeometryInput {
    pub x_pos: Option<Number>,
    pub y_pos: Option<Number>,
    pub width: Option<Number>,
    pub height: Option<Number>,
}

impl WindowGeometryInput {
    pub const FIELDS: [&str; 4] = ["x_pos", "y_pos", "width", "height"];
}

impl FromRequest for Option<WindowGeometryInput> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &WindowGeometryInput::FIELDS)?;
        Some(WindowGeometryInput {
            x_pos: int_number(&object["x_pos"]),
            y_pos: int_number(&object["y_pos"]),
            width: int_number(&object["width"]),
            height: int_number(&object["height"]),
        })
    }
}

impl ObjectSetting for WindowGeometryInput {
    fn setting(&self, saved: &Value) -> Value {
        let num = |n: &Option<Number>| n.clone().map(Value::Number);
        merged(saved, [
            ("x_pos", num(&self.x_pos)),
            ("y_pos", num(&self.y_pos)),
            ("width", num(&self.width)),
            ("height", num(&self.height)),
        ])
    }
}

/// `/set/data/selected_translation_compute_device`: a device object identifying one entry of
/// `SELECTABLE_COMPUTE_DEVICE_LIST` by `device`, `device_index` and `device_name`. Extra fields
/// (such as `compute_types` sent back from the list) are ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeDeviceChoice {
    pub device: String,
    pub device_index: Number,
    pub device_name: String,
}

impl ComputeDeviceChoice {
    pub fn to_value(&self) -> Value {
        json!({
            "device": self.device,
            "device_index": self.device_index,
            "device_name": self.device_name,
        })
    }
}

impl FromRequest for Option<ComputeDeviceChoice> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        Some(ComputeDeviceChoice {
            device: object.get("device")?.as_str()?.to_string(),
            device_index: int_number(object.get("device_index")?)?,
            device_name: object.get("device_name")?.as_str()?.to_string(),
        })
    }
}

/// One action update in `/set/data/hotkeys`: clear (`null`), bind (an array), or keep saved (any
/// other type, matching the schema check).
#[derive(Clone, Debug, PartialEq)]
pub enum HotkeyPatch {
    Clear,
    Binding(Vec<Value>),
}

/// `/set/data/hotkeys`: a partial update of known hotkey actions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HotkeysChange {
    pub updates: Vec<(String, HotkeyPatch)>,
}

impl HotkeysChange {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (action, patch) in &self.updates {
            let value = match patch {
                HotkeyPatch::Clear => Value::Null,
                HotkeyPatch::Binding(items) => Value::Array(items.clone()),
            };
            map.insert(action.clone(), value);
        }
        Value::Object(map)
    }
}

impl FromRequest for Option<HotkeysChange> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let mut updates = Vec::with_capacity(object.len());
        for (action, value) in object {
            if !is_known_hotkey(action) {
                return None;
            }
            if value.is_null() {
                updates.push((action.clone(), HotkeyPatch::Clear));
            } else if let Some(items) = value.as_array() {
                updates.push((action.clone(), HotkeyPatch::Binding(items.clone())));
            }
        }
        Some(HotkeysChange { updates })
    }
}

/// `/set/data/hotkeys_extra`: a partial update of [`EXTRA_HOTKEYS`], where every entry is either
/// `null` (clear) or a valid [`astarot_platform::Chord`] key list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HotkeysExtraChange {
    pub updates: Vec<(String, Option<Vec<String>>)>,
}

impl HotkeysExtraChange {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (action, chord) in &self.updates {
            let value = match chord {
                Some(keys) => json!(keys),
                None => Value::Null,
            };
            map.insert(action.clone(), value);
        }
        Value::Object(map)
    }
}

impl FromRequest for Option<HotkeysExtraChange> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let mut updates = Vec::with_capacity(object.len());
        for (action, value) in object {
            if !EXTRA_HOTKEYS.contains(&action.as_str()) {
                return None;
            }
            if value.is_null() {
                updates.push((action.clone(), None));
            } else {
                let names = value.as_array()?.iter().map(Value::as_str).collect::<Option<Vec<_>>>()?;
                astarot_platform::Chord::from_keys(&names).ok()?;
                updates.push((action.clone(), Some(names.into_iter().map(str::to_owned).collect())));
            }
        }
        Some(HotkeysExtraChange { updates })
    }
}

/// `/set/data/avatar_parameters`: partial update of the avatar-link switches and parameter names.
/// Duplicate non-empty names across parts are checked against the saved table under the config
/// lock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvatarParametersChange {
    pub state: Option<bool>,
    pub controls: Option<bool>,
    pub proxy: Option<bool>,
    pub names: Option<Vec<(String, String)>>,
}

impl AvatarParametersChange {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        if let Some(state) = self.state {
            map.insert("state".into(), Value::Bool(state));
        }
        if let Some(controls) = self.controls {
            map.insert("controls".into(), Value::Bool(controls));
        }
        if let Some(proxy) = self.proxy {
            map.insert("proxy".into(), Value::Bool(proxy));
        }
        if let Some(names) = &self.names {
            let mut inner = Map::new();
            for (part, name) in names {
                inner.insert(part.clone(), json!(name));
            }
            map.insert("names".into(), Value::Object(inner));
        }
        Value::Object(map)
    }
}

impl FromRequest for Option<AvatarParametersChange> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let mut change = AvatarParametersChange::default();
        for (field, value) in object {
            match field.as_str() {
                "state" => change.state = Some(value.as_bool()?),
                "controls" => change.controls = Some(value.as_bool()?),
                "proxy" => change.proxy = Some(value.as_bool()?),
                "names" => {
                    let given = value.as_object()?;
                    let mut names = Vec::with_capacity(given.len());
                    for (part, name) in given {
                        if !AVATAR_PARAMETER_NAMES.iter().any(|(known, _)| known == part) {
                            return None;
                        }
                        let name = name.as_str().filter(|s| is_valid_avatar_parameter_name(s))?;
                        names.push((part.clone(), name.to_string()));
                    }
                    change.names = Some(names);
                }
                _ => return None,
            }
        }
        Some(change)
    }
}

/// `/set/data/saved_phrases`: partial update of the text of one or more known phrase slots.
/// Unknown slots, invalid phrase text, or any `"audio"` field refuse the request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedPhrasesChange {
    pub slots: Vec<(String, String, Option<bool>)>,
}

impl SavedPhrasesChange {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (slot, text, draft) in &self.slots {
            let mut entry = json!({ "text": text });
            if let Some(mode) = draft {
                entry["draft"] = Value::Bool(*mode);
            }
            map.insert(slot.clone(), entry);
        }
        Value::Object(map)
    }
}

impl FromRequest for Option<SavedPhrasesChange> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let mut slots = Vec::with_capacity(object.len());
        for (id, given) in object {
            if !SAVED_PHRASE_IDS.contains(&id.as_str()) {
                return None;
            }
            let slot = given.as_object()?;
            if slot.get("audio").is_some() {
                return None;
            }
            let text = slot.get("text")?.as_str()?;
            if text.chars().count() > SAVED_PHRASE_MAX_CHARS || text.chars().any(breaks_a_line) {
                return None;
            }
            let draft = match slot.get("draft") {
                Some(value) => Some(value.as_bool()?),
                None => None,
            };
            slots.push((id.clone(), text.to_string(), draft));
        }
        Some(SavedPhrasesChange { slots })
    }
}

/// `/set/data/experimental_features`: partial update of known experimental feature flags.
/// Unlisted IDs are ignored (older or retired flags); any listed flag whose value is not a boolean
/// refuses the whole request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExperimentalFeaturesChange {
    pub flags: Vec<(&'static str, bool)>,
}

impl ExperimentalFeaturesChange {
    pub fn own_voice(&self) -> Option<bool> {
        self.flags.iter().find_map(|(id, on)| (*id == "own_voice").then_some(*on))
    }

    pub fn to_value(&self) -> Value {
        Value::Object(self.flags.iter().map(|(id, on)| ((*id).to_string(), Value::Bool(*on))).collect())
    }
}

impl FromRequest for Option<ExperimentalFeaturesChange> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let mut flags = Vec::new();
        for &id in EXPERIMENTAL_FEATURE_IDS {
            if let Some(given) = object.get(id) {
                flags.push((id, given.as_bool()?));
            }
        }
        Some(ExperimentalFeaturesChange { flags })
    }
}

/// One route's partial update in `/set/data/route_switches`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteSwitchPatch {
    pub on: Option<bool>,
    pub translate: Option<bool>,
}

/// `/set/data/route_switches`: partial update of known routes. Unknown route IDs are ignored; a
/// known route that is not an object, or an `on`/`translate` field that is not a boolean, refuses
/// the whole request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteSwitchesChange {
    pub routes: Vec<(&'static str, RouteSwitchPatch)>,
}

impl RouteSwitchesChange {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (id, patch) in &self.routes {
            let mut route = Map::new();
            if let Some(on) = patch.on {
                route.insert("on".into(), Value::Bool(on));
            }
            if let Some(translate) = patch.translate {
                route.insert("translate".into(), Value::Bool(translate));
            }
            map.insert((*id).to_string(), Value::Object(route));
        }
        Value::Object(map)
    }
}

impl FromRequest for Option<RouteSwitchesChange> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let mut routes = Vec::new();
        for &id in ROUTE_IDS {
            let Some(given) = object.get(id) else { continue };
            let route = given.as_object()?;
            let on = match route.get("on") {
                Some(flag) => Some(flag.as_bool()?),
                None => None,
            };
            let translate = match route.get("translate") {
                Some(flag) => Some(flag.as_bool()?),
                None => None,
            };
            routes.push((id, RouteSwitchPatch { on, translate }));
        }
        Some(RouteSwitchesChange { routes })
    }
}

/// `/set/data/theme`: `{ "preset", "custom": { "base", "accent" } }` with a valid preset ID and
/// lowercase `#rrggbb` colors. The custom object may also hold a background path and opacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeInput {
    pub background: Option<crate::config::ThemeBackground>,
    pub preset: String,
    pub base: String,
    pub accent: String,
}

impl ThemeInput {
    pub fn to_value(&self) -> Value {
        let mut value = json!({
            "preset": self.preset,
            "custom": { "base": self.base, "accent": self.accent },
        });
        if let Some(image) = &self.background {
            value["custom"]["background"] = json!(image);
        }
        value
    }
}

impl FromRequest for Option<ThemeInput> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["preset", "custom"])?;
        let preset = object["preset"].as_str()?;
        let preset_ok = preset.len() <= 32
            && preset.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
            && preset.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !preset_ok {
            return None;
        }
        let custom = object["custom"].as_object()?;
        let background = if let Some(value) = custom.get("background") {
            exactly(&object["custom"], &["base", "accent", "background"])?;
            let image: crate::config::ThemeBackground = serde_json::from_value(value.clone()).ok()?;
            if !image.valid() {
                return None;
            }
            Some(image)
        } else {
            exactly(&object["custom"], &["base", "accent"])?;
            None
        };
        let hex_color = |name: &str| {
            let hex = custom[name].as_str()?;
            let digits = hex.strip_prefix('#')?;
            (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
        };
        Some(ThemeInput {
            background,
            preset: preset.to_string(),
            base: hex_color("base")?,
            accent: hex_color("accent")?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MessageFormatKey {
    Message,
    Separator,
    Translation,
    TranslationFirst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MessageAffixKey {
    Prefix,
    Suffix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TranslationAffixKey {
    Prefix,
    Separator,
    Suffix,
}

/// `/set/data/send_message_format_parts` and `/set/data/received_message_format_parts`: decoded
/// into [`MessageFormat`] while preserving the request's field order so `config.json` stays
/// unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageFormatInput {
    pub format: MessageFormat,
    top_order: [MessageFormatKey; 4],
    message_order: [MessageAffixKey; 2],
    translation_order: [TranslationAffixKey; 3],
}

impl MessageFormatInput {
    pub fn to_value(&self) -> Value {
        let mut msg = Map::new();
        for key in self.message_order {
            match key {
                MessageAffixKey::Prefix => msg.insert("prefix".into(), json!(self.format.message.prefix)),
                MessageAffixKey::Suffix => msg.insert("suffix".into(), json!(self.format.message.suffix)),
            };
        }
        let mut tr = Map::new();
        for key in self.translation_order {
            match key {
                TranslationAffixKey::Prefix => tr.insert("prefix".into(), json!(self.format.translation.prefix)),
                TranslationAffixKey::Separator => tr.insert("separator".into(), json!(self.format.translation.separator)),
                TranslationAffixKey::Suffix => tr.insert("suffix".into(), json!(self.format.translation.suffix)),
            };
        }
        let mut root = Map::new();
        for key in self.top_order {
            match key {
                MessageFormatKey::Message => root.insert("message".into(), Value::Object(msg.clone())),
                MessageFormatKey::Separator => root.insert("separator".into(), json!(self.format.separator)),
                MessageFormatKey::Translation => root.insert("translation".into(), Value::Object(tr.clone())),
                MessageFormatKey::TranslationFirst => root.insert("translation_first".into(), Value::Bool(self.format.translation_first)),
            };
        }
        Value::Object(root)
    }
}

impl FromRequest for Option<MessageFormatInput> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["message", "separator", "translation", "translation_first"])?;
        let message = exactly(&object["message"], &["prefix", "suffix"])?;
        let translation = exactly(&object["translation"], &["prefix", "separator", "suffix"])?;

        let top_vec: Option<Vec<MessageFormatKey>> = object
            .keys()
            .map(|k| match k.as_str() {
                "message" => Some(MessageFormatKey::Message),
                "separator" => Some(MessageFormatKey::Separator),
                "translation" => Some(MessageFormatKey::Translation),
                "translation_first" => Some(MessageFormatKey::TranslationFirst),
                _ => None,
            })
            .collect();
        let top_order: [MessageFormatKey; 4] = top_vec?.try_into().ok()?;

        let msg_vec: Option<Vec<MessageAffixKey>> = message
            .keys()
            .map(|k| match k.as_str() {
                "prefix" => Some(MessageAffixKey::Prefix),
                "suffix" => Some(MessageAffixKey::Suffix),
                _ => None,
            })
            .collect();
        let message_order: [MessageAffixKey; 2] = msg_vec?.try_into().ok()?;

        let tr_vec: Option<Vec<TranslationAffixKey>> = translation
            .keys()
            .map(|k| match k.as_str() {
                "prefix" => Some(TranslationAffixKey::Prefix),
                "separator" => Some(TranslationAffixKey::Separator),
                "suffix" => Some(TranslationAffixKey::Suffix),
                _ => None,
            })
            .collect();
        let translation_order: [TranslationAffixKey; 3] = tr_vec?.try_into().ok()?;

        Some(MessageFormatInput {
            format: MessageFormat {
                message: MessageAffixes {
                    prefix: message["prefix"].as_str()?.to_string(),
                    suffix: message["suffix"].as_str()?.to_string(),
                },
                separator: object["separator"].as_str()?.to_string(),
                translation: TranslationAffixes {
                    prefix: translation["prefix"].as_str()?.to_string(),
                    separator: translation["separator"].as_str()?.to_string(),
                    suffix: translation["suffix"].as_str()?.to_string(),
                },
                translation_first: object["translation_first"].as_bool()?,
            },
            top_order,
            message_order,
            translation_order,
        })
    }
}

/// `/set/data/mic_word_filter`: a JSON array of words; non-string items are skipped and duplicate
/// words are removed while keeping first-seen order. Non-arrays refuse with `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordFilterList(pub Vec<String>);

impl FromRequest for Option<WordFilterList> {
    fn from_request(data: &Value) -> Self {
        let items = data.as_array()?;
        let mut seen = HashSet::new();
        let words = items
            .iter()
            .filter_map(Value::as_str)
            .filter(|word| seen.insert((*word).to_string()))
            .map(str::to_owned)
            .collect();
        Some(WordFilterList(words))
    }
}

/// `/set/data/talk_ai_proxy_names`: a list of at most [`MAX_NAMES`] valid call names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProxyNamesInput(pub Vec<String>);

impl FromRequest for Option<ProxyNamesInput> {
    fn from_request(data: &Value) -> Self {
        let items = data.as_array()?;
        if items.len() > MAX_NAMES {
            return None;
        }
        let mut names = Vec::with_capacity(items.len());
        for item in items {
            let name = item.as_str().filter(|s| valid_name(s))?;
            names.push(name.to_string());
        }
        Some(ProxyNamesInput(names))
    }
}

/// `/set/data/talk_ai_proxy_options`: partial update of the proxy's integer and boolean options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProxyOptionsChange {
    pub resume_seconds: Option<i64>,
    pub per_minute: Option<i64>,
    pub per_ten_minutes: Option<i64>,
    pub auto_stop_minutes: Option<i64>,
    pub quiet_greeting: Option<bool>,
    pub chatbox: Option<bool>,
}

impl ProxyOptionsChange {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        if let Some(v) = self.resume_seconds {
            map.insert("resume_seconds".into(), json!(v));
        }
        if let Some(v) = self.per_minute {
            map.insert("per_minute".into(), json!(v));
        }
        if let Some(v) = self.per_ten_minutes {
            map.insert("per_ten_minutes".into(), json!(v));
        }
        if let Some(v) = self.auto_stop_minutes {
            map.insert("auto_stop_minutes".into(), json!(v));
        }
        if let Some(v) = self.quiet_greeting {
            map.insert("quiet_greeting".into(), Value::Bool(v));
        }
        if let Some(v) = self.chatbox {
            map.insert("chatbox".into(), Value::Bool(v));
        }
        Value::Object(map)
    }
}

impl FromRequest for Option<ProxyOptionsChange> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let mut change = ProxyOptionsChange::default();
        for (name, value) in object {
            match name.as_str() {
                "resume_seconds" => change.resume_seconds = Some(value.as_i64().filter(|v| (5..=300).contains(v))?),
                "per_minute" => change.per_minute = Some(value.as_i64().filter(|v| (1..=20).contains(v))?),
                "per_ten_minutes" => change.per_ten_minutes = Some(value.as_i64().filter(|v| (1..=100).contains(v))?),
                "auto_stop_minutes" => change.auto_stop_minutes = Some(value.as_i64().filter(|v| (0..=480).contains(v))?),
                "quiet_greeting" => change.quiet_greeting = Some(value.as_bool()?),
                "chatbox" => change.chatbox = Some(value.as_bool()?),
                _ => return None,
            }
        }
        Some(change)
    }
}

/// Validated partial update for `/set/data/external_cli_translation`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalCliTranslationChange {
    pub preset: Option<CliPreset>,
    pub executable: Option<String>,
    pub args: Option<Vec<String>>,
    pub model: Option<String>,
    pub effort: Option<CliEffort>,
    pub output_format: Option<CliOutputFormat>,
    pub timeout_secs: Option<u64>,
    pub consent_confirmed: Option<bool>,
}

impl ExternalCliTranslationChange {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        if let Some(preset) = self.preset {
            map.insert("preset".into(), json!(preset.as_str()));
        }
        if let Some(executable) = &self.executable {
            map.insert("executable".into(), json!(executable));
        }
        if let Some(args) = &self.args {
            map.insert("args".into(), json!(args));
        }
        if let Some(model) = &self.model {
            map.insert("model".into(), json!(model));
        }
        if let Some(effort) = self.effort {
            map.insert("effort".into(), json!(effort.as_str()));
        }
        if let Some(output_format) = self.output_format {
            map.insert("output_format".into(), json!(output_format.as_str()));
        }
        if let Some(timeout_secs) = self.timeout_secs {
            map.insert("timeout_secs".into(), json!(timeout_secs));
        }
        if let Some(consent_confirmed) = self.consent_confirmed {
            map.insert("consent_confirmed".into(), Value::Bool(consent_confirmed));
        }
        Value::Object(map)
    }
}

/// `/set/data/external_cli_translation`: echoes the rejected JSON payload on error, so invalid
/// requests retain the raw value for the reply.
#[derive(Clone, Debug, PartialEq)]
pub enum ExternalCliTranslationRequest {
    Valid(ExternalCliTranslationChange),
    Invalid(Value),
}

fn parse_external_cli_translation(data: &Value) -> Option<ExternalCliTranslationChange> {
    let given = data.as_object()?;
    let mut change = ExternalCliTranslationChange::default();
    for (field, value) in given {
        match field.as_str() {
            "preset" => change.preset = Some(CliPreset::parse(value.as_str()?)?),
            "executable" => {
                let s = value.as_str().filter(|s| is_safe_cli_string(s, MAX_EXECUTABLE_CHARS))?;
                change.executable = Some(s.to_string());
            }
            "args" => {
                let list = value.as_array()?;
                if list.len() > MAX_CUSTOM_ARGS {
                    return None;
                }
                let mut args = Vec::with_capacity(list.len());
                for item in list {
                    let s = item.as_str().filter(|s| is_safe_cli_string(s, MAX_CUSTOM_ARG_CHARS))?;
                    args.push(s.to_string());
                }
                change.args = Some(args);
            }
            "model" => {
                let s = value.as_str().filter(|s| is_safe_cli_string(s, MAX_MODEL_CHARS))?;
                change.model = Some(s.to_string());
            }
            "effort" => change.effort = Some(CliEffort::parse(value.as_str()?)?),
            "output_format" => change.output_format = Some(CliOutputFormat::parse(value.as_str()?)?),
            "timeout_secs" => {
                let n = value.as_u64().filter(|n| (MIN_TIMEOUT_SECS..=MAX_TIMEOUT_SECS).contains(n))?;
                change.timeout_secs = Some(n);
            }
            "consent_confirmed" => change.consent_confirmed = Some(value.as_bool()?),
            _ => return None,
        }
    }
    Some(change)
}

impl FromRequest for ExternalCliTranslationRequest {
    fn from_request(data: &Value) -> Self {
        match parse_external_cli_translation(data) {
            Some(change) => Self::Valid(change),
            None => Self::Invalid(data.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_geometry_decodes_integers_and_keeps_saved_for_non_ints() {
        let saved = json!({ "x_pos": 10, "y_pos": 20, "width": 870, "height": 654 });
        let parsed = Option::<WindowGeometryInput>::from_request(&json!({
            "x_pos": -5, "y_pos": "bad", "width": 900, "height": 1.5
        }))
        .unwrap();
        assert_eq!(parsed.setting(&saved), json!({ "x_pos": -5, "y_pos": 20, "width": 900, "height": 654 }));

        assert_eq!(Option::<WindowGeometryInput>::from_request(&json!({ "x_pos": 0 })), None);
        assert_eq!(
            Option::<WindowGeometryInput>::from_request(&json!({
                "x_pos": 0, "y_pos": 0, "width": 800, "height": 600, "extra": 1
            })),
            None
        );
        assert_eq!(Option::<WindowGeometryInput>::from_request(&json!("bad")), None);
    }

    #[test]
    fn compute_device_choice_requires_identity_fields_and_ignores_extra() {
        let choice = Option::<ComputeDeviceChoice>::from_request(&json!({
            "device": "cuda",
            "device_index": 0,
            "device_name": "NVIDIA",
            "compute_types": ["auto", "float16"]
        }))
        .unwrap();
        assert_eq!(choice.to_value(), json!({ "device": "cuda", "device_index": 0, "device_name": "NVIDIA" }));

        assert_eq!(Option::<ComputeDeviceChoice>::from_request(&json!({ "device": "cpu" })), None);
        assert_eq!(
            Option::<ComputeDeviceChoice>::from_request(&json!({
                "device": "cpu", "device_index": 0.5, "device_name": "cpu"
            })),
            None
        );
    }

    #[test]
    fn hotkeys_and_extra_hotkeys_validate_actions_and_chords() {
        let change = Option::<HotkeysChange>::from_request(&json!({
            "stop_all": ["F9"],
            "toggle_tts": null,
            "toggle_rvc": 123
        }))
        .unwrap();
        assert_eq!(change.to_value(), json!({ "stop_all": ["F9"], "toggle_tts": null }));
        assert_eq!(Option::<HotkeysChange>::from_request(&json!({ "unknown_action": null })), None);

        let extra = Option::<HotkeysExtraChange>::from_request(&json!({
            "swap_translation_languages": ["Ctrl", "Shift", "S"],
            "hold_mic_input": null
        }))
        .unwrap();
        assert_eq!(
            extra.to_value(),
            json!({ "swap_translation_languages": ["Ctrl", "Shift", "S"], "hold_mic_input": null })
        );
        assert_eq!(Option::<HotkeysExtraChange>::from_request(&json!({ "stop_all": ["F9"] })), None);
        assert_eq!(Option::<HotkeysExtraChange>::from_request(&json!({ "hold_mic_input": [] })), None);
        assert_eq!(Option::<HotkeysExtraChange>::from_request(&json!({ "hold_mic_input": "F9" })), None);
    }

    #[test]
    fn avatar_parameters_decodes_partial_updates_and_rejects_bad_parts() {
        let change = Option::<AvatarParametersChange>::from_request(&json!({
            "proxy": false,
            "names": { "rvc": "Avatar/RVC", "speaking": "" }
        }))
        .unwrap();
        assert_eq!(change.to_value(), json!({ "proxy": false, "names": { "rvc": "Avatar/RVC", "speaking": "" } }));

        assert_eq!(Option::<AvatarParametersChange>::from_request(&json!({ "unknown": true })), None);
        assert_eq!(Option::<AvatarParametersChange>::from_request(&json!({ "state": "yes" })), None);
        assert_eq!(Option::<AvatarParametersChange>::from_request(&json!({ "names": { "bad": "A" } })), None);
        assert_eq!(Option::<AvatarParametersChange>::from_request(&json!({ "names": { "rvc": "/bad" } })), None);
    }

    #[test]
    fn saved_phrases_rejects_audio_unknown_slots_and_newlines() {
        let change = Option::<SavedPhrasesChange>::from_request(&json!({
            "saved_phrase_1": { "text": "hello" }
        }))
        .unwrap();
        assert_eq!(change.to_value(), json!({ "saved_phrase_1": { "text": "hello" } }));

        assert_eq!(Option::<SavedPhrasesChange>::from_request(&json!({ "saved_phrase_9": { "text": "a" } })), None);
        assert_eq!(
            Option::<SavedPhrasesChange>::from_request(&json!({ "saved_phrase_1": { "text": "a\nb" } })),
            None
        );
        assert_eq!(
            Option::<SavedPhrasesChange>::from_request(&json!({
                "saved_phrase_1": { "text": "a", "audio": null }
            })),
            None
        );
    }

    #[test]
    fn experimental_features_ignores_unlisted_and_rejects_non_bools() {
        let change = Option::<ExperimentalFeaturesChange>::from_request(&json!({
            "own_voice": true,
            "retired_trial": null
        }))
        .unwrap();
        assert_eq!(change.own_voice(), Some(true));
        assert_eq!(change.to_value(), json!({ "own_voice": true }));

        assert_eq!(Option::<ExperimentalFeaturesChange>::from_request(&json!({ "own_voice": "yes" })), None);
        assert_eq!(Option::<ExperimentalFeaturesChange>::from_request(&json!("on")), None);
    }

    #[test]
    fn route_switches_ignores_future_routes_and_validates_known_ones() {
        let change = Option::<RouteSwitchesChange>::from_request(&json!({
            "speaker_caption": { "on": false },
            "a_later_route": { "on": "ignored" }
        }))
        .unwrap();
        assert_eq!(change.to_value(), json!({ "speaker_caption": { "on": false } }));

        assert_eq!(Option::<RouteSwitchesChange>::from_request(&json!({ "speaker_caption": false })), None);
        assert_eq!(
            Option::<RouteSwitchesChange>::from_request(&json!({ "speaker_caption": { "on": 1 } })),
            None
        );
    }

    #[test]
    fn theme_and_message_format_validate_exact_shapes() {
        let mut data = json!({"preset":"custom","custom":{"base":"#14203a","accent":"#6ea8fe",
            "background":{"path":std::env::temp_dir().join("sky.png"),"opacity":25}}});
        assert_eq!(Option::<ThemeInput>::from_request(&data).unwrap().to_value(), data);
        for bad in [json!({"path":"relative.png","opacity":25}), json!({"path":std::env::temp_dir(),"opacity":101}),
                    json!({"path":"x","opacity":20,"extra":1}), Value::Null] {
            data["custom"]["background"] = bad;
            assert!(Option::<ThemeInput>::from_request(&data).is_none());
        }
        let theme = Option::<ThemeInput>::from_request(&json!({
            "preset": "nocturnal",
            "custom": { "base": "#14203A", "accent": "#6EA8FE" }
        }))
        .unwrap();
        assert_eq!(
            theme.to_value(),
            json!({ "preset": "nocturnal", "custom": { "base": "#14203a", "accent": "#6ea8fe" } })
        );
        assert_eq!(Option::<ThemeInput>::from_request(&json!({ "preset": "Bad", "custom": { "base": "#000000", "accent": "#ffffff" } })), None);
        assert_eq!(Option::<ThemeInput>::from_request(&json!({ "preset": "nocturnal", "custom": { "base": "red", "accent": "#ffffff" } })), None);

        let format = Option::<MessageFormatInput>::from_request(&json!({
            "separator": " ",
            "translation_first": true,
            "message": { "suffix": "]", "prefix": "[" },
            "translation": { "separator": "/", "suffix": ")", "prefix": "(" }
        }))
        .unwrap();
        assert!(format.format.translation_first);
        let stored = format.to_value();
        let keys: Vec<&str> = stored.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["separator", "translation_first", "message", "translation"]);
        assert_eq!(Option::<MessageFormatInput>::from_request(&json!({ "separator": " " })), None);
    }

    #[test]
    fn word_filter_proxy_names_options_and_external_cli_decode() {
        let words = Option::<WordFilterList>::from_request(&json!(["a", 1, "b", "a"])).unwrap();
        assert_eq!(words.0, vec!["a", "b"]);
        assert_eq!(Option::<WordFilterList>::from_request(&json!("ab")), None);

        let names = Option::<ProxyNamesInput>::from_request(&json!(["Mio", "みお"])).unwrap();
        assert_eq!(names.0, vec!["Mio", "みお"]);
        assert_eq!(Option::<ProxyNamesInput>::from_request(&json!(["a", "b", "c", "d", "e", "f"])), None);
        assert_eq!(Option::<ProxyNamesInput>::from_request(&json!([""])), None);

        let opts = Option::<ProxyOptionsChange>::from_request(&json!({ "auto_stop_minutes": 0, "chatbox": true })).unwrap();
        assert_eq!(opts.to_value(), json!({ "auto_stop_minutes": 0, "chatbox": true }));
        assert_eq!(Option::<ProxyOptionsChange>::from_request(&json!({ "per_minute": 0 })), None);
        assert_eq!(Option::<ProxyOptionsChange>::from_request(&json!({ "unknown": true })), None);

        let cli = ExternalCliTranslationRequest::from_request(&json!({
            "preset": "codex",
            "timeout_secs": 30,
            "consent_confirmed": true
        }));
        assert!(matches!(cli, ExternalCliTranslationRequest::Valid(_)));

        let bad_cli = ExternalCliTranslationRequest::from_request(&json!({ "preset": "agy" }));
        assert_eq!(bad_cli, ExternalCliTranslationRequest::Invalid(json!({ "preset": "agy" })));
        let bad_timeout = ExternalCliTranslationRequest::from_request(&json!({ "timeout_secs": 3 }));
        assert_eq!(bad_timeout, ExternalCliTranslationRequest::Invalid(json!({ "timeout_secs": 3 })));
    }
}
