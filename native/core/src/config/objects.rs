//! The settings whose value is an object of the core's own, as Rust types (#1477): the
//! experimental features and the avatar link's parameters.
//!
//! Each setting's check in [`schema`](super::schema) keeps the rules: which fields a request may
//! change and what the value keeps of a saved file. A type here reads the value the check left,
//! field by field, as the readers of the JSON did: a field that is missing or of another type
//! gives the field's empty value or its default, which no checked value has. It writes the form
//! the check keeps, so the check passes it as it is.

use super::schema::{AVATAR_PARAMETER_NAMES, EXPERIMENTAL_FEATURE_IDS};
use super::typed::SettingValue;
use serde_json::{Map, Value, json};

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
