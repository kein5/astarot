//! Declarative non-secret parameter schemas and value resolution for protocol 2 plugin nodes.
//!
//! Only the five non-secret parameter types (`string`, `int`, `float`, `bool`, `select`) exist in
//! the schema. Secret types and unknown fields are rejected during deserialization, and runtime
//! resolution reads only keys declared on the node so app common settings and secrets never cross
//! into a plugin process (ADR-023, decision note of 2026-12-26).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Number, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, ErrorKind::InvalidData},
};

pub const MAX_PARAMS_PER_NODE: usize = 32;
pub const MAX_PARAM_LABEL_CHARS: usize = 64;
pub const MAX_PARAM_DESC_CHARS: usize = 200;
pub const MAX_PARAM_STRING_CHARS: usize = 512;
pub const MAX_PARAM_OPTION_VALUE_CHARS: usize = 64;
pub const MAX_PARAM_OPTIONS: usize = 64;

/// A finite IEEE-754 `f64` with `-0.0` normalized to `0.0`, providing sound `Eq`.
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy)]
pub struct FiniteF64(f64);

impl FiniteF64 {
    pub fn new(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        Some(Self(if value == 0.0 { 0.0 } else { value }))
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

impl PartialEq for FiniteF64 {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for FiniteF64 {}

impl Serialize for FiniteF64 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.0)
    }
}

impl<'de> Deserialize<'de> for FiniteF64 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = f64::deserialize(deserializer)?;
        Self::new(value).ok_or_else(|| serde::de::Error::custom("float parameter value must be finite"))
    }
}

/// One selectable choice for a `select` parameter.
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ParamOption {
    pub value: String,
    pub label: String,
}

/// Type-specific constraints and default value for a declared non-secret parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamKind {
    String {
        default: String,
        max_length: Option<usize>,
        placeholder: String,
    },
    Int {
        default: i64,
        min: Option<i64>,
        max: Option<i64>,
        step: Option<i64>,
    },
    Float {
        default: FiniteF64,
        min: Option<FiniteF64>,
        max: Option<FiniteF64>,
        step: Option<FiniteF64>,
    },
    Bool {
        default: bool,
    },
    Select {
        default: String,
        options: Vec<ParamOption>,
    },
}

/// One non-secret parameter declared on a `protocol: 2` plugin node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamSpec {
    pub key: String,
    pub label: String,
    pub description: String,
    pub kind: ParamKind,
}

#[cfg_attr(test, derive(schemars::JsonSchema))]
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(test, schemars(deny_unknown_fields))]
pub(super) enum ParamSpecWire {
    String {
        key: String,
        label: String,
        #[cfg_attr(test, schemars(default))]
        #[serde(skip_serializing_if = "String::is_empty")]
        description: String,
        #[cfg_attr(test, schemars(default))]
        default: String,
        #[cfg_attr(test, schemars(default, with = "usize"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        max_length: Option<usize>,
        #[cfg_attr(test, schemars(default))]
        #[serde(skip_serializing_if = "String::is_empty")]
        placeholder: String,
    },
    Int {
        key: String,
        label: String,
        #[cfg_attr(test, schemars(default))]
        #[serde(skip_serializing_if = "String::is_empty")]
        description: String,
        default: i64,
        #[cfg_attr(test, schemars(default, with = "i64"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        #[cfg_attr(test, schemars(default, with = "i64"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
        #[cfg_attr(test, schemars(default, with = "i64"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        step: Option<i64>,
    },
    Float {
        key: String,
        label: String,
        #[cfg_attr(test, schemars(default))]
        #[serde(skip_serializing_if = "String::is_empty")]
        description: String,
        default: FiniteF64,
        #[cfg_attr(test, schemars(default, with = "FiniteF64"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<FiniteF64>,
        #[cfg_attr(test, schemars(default, with = "FiniteF64"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<FiniteF64>,
        #[cfg_attr(test, schemars(default, with = "FiniteF64"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        step: Option<FiniteF64>,
    },
    Bool {
        key: String,
        label: String,
        #[cfg_attr(test, schemars(default))]
        #[serde(skip_serializing_if = "String::is_empty")]
        description: String,
        default: bool,
    },
    Select {
        key: String,
        label: String,
        #[cfg_attr(test, schemars(default))]
        #[serde(skip_serializing_if = "String::is_empty")]
        description: String,
        default: String,
        options: Vec<ParamOption>,
    },
}

impl Serialize for ParamSpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let wire = match &self.kind {
            ParamKind::String {
                default,
                max_length,
                placeholder,
            } => ParamSpecWire::String {
                key: self.key.clone(),
                label: self.label.clone(),
                description: self.description.clone(),
                default: default.clone(),
                max_length: *max_length,
                placeholder: placeholder.clone(),
            },
            ParamKind::Int {
                default,
                min,
                max,
                step,
            } => ParamSpecWire::Int {
                key: self.key.clone(),
                label: self.label.clone(),
                description: self.description.clone(),
                default: *default,
                min: *min,
                max: *max,
                step: *step,
            },
            ParamKind::Float {
                default,
                min,
                max,
                step,
            } => ParamSpecWire::Float {
                key: self.key.clone(),
                label: self.label.clone(),
                description: self.description.clone(),
                default: *default,
                min: *min,
                max: *max,
                step: *step,
            },
            ParamKind::Bool { default } => ParamSpecWire::Bool {
                key: self.key.clone(),
                label: self.label.clone(),
                description: self.description.clone(),
                default: *default,
            },
            ParamKind::Select { default, options } => ParamSpecWire::Select {
                key: self.key.clone(),
                label: self.label.clone(),
                description: self.description.clone(),
                default: default.clone(),
                options: options.clone(),
            },
        };
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ParamSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        let mut obj = match Value::deserialize(deserializer)? {
            Value::Object(map) => map,
            _ => return Err(D::Error::custom("parameter spec must be a JSON object")),
        };
        let take_str = |obj: &mut serde_json::Map<String, Value>, k: &str| -> Result<String, D::Error> {
            match obj.remove(k) {
                Some(Value::String(s)) => Ok(s),
                Some(_) => Err(D::Error::custom(format!("field '{k}' must be a string"))),
                None => Err(D::Error::custom(format!("missing field '{k}'"))),
            }
        };
        let take_opt_str =
            |obj: &mut serde_json::Map<String, Value>, k: &str| -> Result<String, D::Error> {
                match obj.remove(k) {
                    Some(Value::String(s)) => Ok(s),
                    None => Ok(String::new()),
                    Some(_) => Err(D::Error::custom(format!("field '{k}' must be a string"))),
                }
            };
        let take_i64 = |obj: &mut serde_json::Map<String, Value>, k: &str| -> Result<i64, D::Error> {
            match obj.remove(k) {
                Some(Value::Number(n)) => n
                    .as_i64()
                    .ok_or_else(|| D::Error::custom(format!("field '{k}' must be an integer"))),
                Some(_) => Err(D::Error::custom(format!("field '{k}' must be an integer"))),
                None => Err(D::Error::custom(format!("missing field '{k}'"))),
            }
        };
        let take_opt_i64 =
            |obj: &mut serde_json::Map<String, Value>, k: &str| -> Result<Option<i64>, D::Error> {
                match obj.remove(k) {
                    None => Ok(None),
                    Some(Value::Number(n)) => n
                        .as_i64()
                        .map(Some)
                        .ok_or_else(|| D::Error::custom(format!("field '{k}' must be an integer"))),
                    Some(_) => Err(D::Error::custom(format!("field '{k}' must be an integer"))),
                }
            };
        let take_f64 =
            |obj: &mut serde_json::Map<String, Value>, k: &str| -> Result<FiniteF64, D::Error> {
                match obj.remove(k) {
                    Some(Value::Number(n)) => n
                        .as_f64()
                        .and_then(FiniteF64::new)
                        .ok_or_else(|| {
                            D::Error::custom(format!("field '{k}' must be a finite number"))
                        }),
                    Some(_) => Err(D::Error::custom(format!("field '{k}' must be a number"))),
                    None => Err(D::Error::custom(format!("missing field '{k}'"))),
                }
            };
        let take_opt_f64 = |obj: &mut serde_json::Map<String, Value>,
                            k: &str|
         -> Result<Option<FiniteF64>, D::Error> {
            match obj.remove(k) {
                None => Ok(None),
                Some(Value::Number(n)) => n
                    .as_f64()
                    .and_then(FiniteF64::new)
                    .map(Some)
                    .ok_or_else(|| {
                        D::Error::custom(format!("field '{k}' must be a finite number"))
                    }),
                Some(_) => Err(D::Error::custom(format!("field '{k}' must be a number"))),
            }
        };

        let ty = match obj.remove("type") {
            Some(Value::String(s)) => s,
            Some(_) => return Err(D::Error::custom("field 'type' must be a string")),
            None => return Err(D::Error::missing_field("type")),
        };
        let key = match obj.remove("key") {
            Some(Value::String(s)) => s,
            Some(_) => return Err(D::Error::custom("field 'key' must be a string")),
            None => return Err(D::Error::missing_field("key")),
        };
        let label = match obj.remove("label") {
            Some(Value::String(s)) => s,
            Some(_) => return Err(D::Error::custom("field 'label' must be a string")),
            None => return Err(D::Error::missing_field("label")),
        };
        let description = take_opt_str(&mut obj, "description")?;

        let kind = match ty.as_str() {
            "string" => {
                let default = take_opt_str(&mut obj, "default")?;
                let max_length = match obj.remove("max_length") {
                    None => None,
                    Some(Value::Number(n)) => Some(
                        n.as_u64()
                            .and_then(|v| usize::try_from(v).ok())
                            .ok_or_else(|| {
                                D::Error::custom("field 'max_length' must be a non-negative integer")
                            })?,
                    ),
                    Some(_) => {
                        return Err(D::Error::custom(
                            "field 'max_length' must be a non-negative integer",
                        ));
                    }
                };
                let placeholder = take_opt_str(&mut obj, "placeholder")?;
                ParamKind::String {
                    default,
                    max_length,
                    placeholder,
                }
            }
            "int" => ParamKind::Int {
                default: take_i64(&mut obj, "default")?,
                min: take_opt_i64(&mut obj, "min")?,
                max: take_opt_i64(&mut obj, "max")?,
                step: take_opt_i64(&mut obj, "step")?,
            },
            "float" => ParamKind::Float {
                default: take_f64(&mut obj, "default")?,
                min: take_opt_f64(&mut obj, "min")?,
                max: take_opt_f64(&mut obj, "max")?,
                step: take_opt_f64(&mut obj, "step")?,
            },
            "bool" => {
                let default = match obj.remove("default") {
                    Some(Value::Bool(b)) => b,
                    Some(_) => return Err(D::Error::custom("field 'default' must be a boolean")),
                    None => return Err(D::Error::missing_field("default")),
                };
                ParamKind::Bool { default }
            }
            "select" => {
                let default = take_str(&mut obj, "default")?;
                let raw_options = obj
                    .remove("options")
                    .ok_or_else(|| D::Error::missing_field("options"))?;
                let options: Vec<ParamOption> =
                    serde_json::from_value(raw_options).map_err(D::Error::custom)?;
                ParamKind::Select { default, options }
            }
            other => {
                return Err(D::Error::custom(format!(
                    "unsupported parameter type '{other}' (allowed: string, int, float, bool, select)"
                )));
            }
        };

        if let Some((unknown, _)) = obj.into_iter().next() {
            return Err(D::Error::custom(format!(
                "unknown field '{unknown}' in parameter spec"
            )));
        }

        Ok(Self {
            key,
            label,
            description,
            kind,
        })
    }
}

pub(crate) fn param_token(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}

fn plain_text(s: &str, max_chars: usize, allow_empty: bool) -> bool {
    let trimmed = s.trim();
    (allow_empty || !trimmed.is_empty())
        && s.chars().count() <= max_chars
        && !s.chars().any(char::is_control)
}

fn string_value_valid(s: &str, max_chars: usize) -> bool {
    s.chars().count() <= max_chars && !s.chars().any(char::is_control)
}

impl ParamSpec {
    pub fn check(&self) -> io::Result<()> {
        if !param_token(&self.key)
            || !plain_text(&self.label, MAX_PARAM_LABEL_CHARS, false)
            || !plain_text(&self.description, MAX_PARAM_DESC_CHARS, true)
        {
            return Err(InvalidData.into());
        }
        match &self.kind {
            ParamKind::String {
                default,
                max_length,
                placeholder,
            } => {
                if let Some(limit) = max_length
                    && !(1..=MAX_PARAM_STRING_CHARS).contains(limit)
                {
                    return Err(InvalidData.into());
                }
                let effective_max = max_length.unwrap_or(MAX_PARAM_STRING_CHARS);
                if !string_value_valid(default, effective_max)
                    || !plain_text(placeholder, MAX_PARAM_LABEL_CHARS, true)
                {
                    return Err(InvalidData.into());
                }
            }
            ParamKind::Int {
                default,
                min,
                max,
                step,
            } => {
                if let (Some(lo), Some(hi)) = (min, max)
                    && lo > hi
                {
                    return Err(InvalidData.into());
                }
                if min.is_some_and(|lo| *default < lo)
                    || max.is_some_and(|hi| *default > hi)
                    || step.is_some_and(|s| s <= 0)
                {
                    return Err(InvalidData.into());
                }
            }
            ParamKind::Float {
                default,
                min,
                max,
                step,
            } => {
                let d = default.get();
                if let (Some(lo), Some(hi)) = (min, max)
                    && lo.get() > hi.get()
                {
                    return Err(InvalidData.into());
                }
                if min.is_some_and(|lo| d < lo.get())
                    || max.is_some_and(|hi| d > hi.get())
                    || step.is_some_and(|s| s.get() <= 0.0)
                {
                    return Err(InvalidData.into());
                }
            }
            ParamKind::Bool { .. } => {}
            ParamKind::Select { default, options } => {
                if !(1..=MAX_PARAM_OPTIONS).contains(&options.len()) {
                    return Err(InvalidData.into());
                }
                let mut seen = BTreeSet::new();
                for opt in options {
                    if !plain_text(&opt.value, MAX_PARAM_OPTION_VALUE_CHARS, false)
                        || !plain_text(&opt.label, MAX_PARAM_LABEL_CHARS, false)
                        || !seen.insert(opt.value.as_str())
                    {
                        return Err(InvalidData.into());
                    }
                }
                if !seen.contains(default.as_str()) {
                    return Err(InvalidData.into());
                }
            }
        }
        Ok(())
    }

    /// The declared default value serialized as a JSON value.
    pub fn default_value(&self) -> Value {
        match &self.kind {
            ParamKind::String { default, .. } => Value::String(default.clone()),
            ParamKind::Int { default, .. } => Value::Number(Number::from(*default)),
            ParamKind::Float { default, .. } => {
                Value::Number(Number::from_f64(default.get()).expect("FiniteF64 is finite"))
            }
            ParamKind::Bool { default } => Value::Bool(*default),
            ParamKind::Select { default, .. } => Value::String(default.clone()),
        }
    }

    /// Validates and canonicalizes a candidate parameter value against this schema.
    pub fn normalize_value(&self, value: &Value) -> Option<Value> {
        match &self.kind {
            ParamKind::String { max_length, .. } => {
                let s = value.as_str()?;
                let effective_max = max_length.unwrap_or(MAX_PARAM_STRING_CHARS);
                string_value_valid(s, effective_max).then(|| Value::String(s.to_owned()))
            }
            ParamKind::Int { min, max, .. } => {
                let n = value.as_i64()?;
                let ok = min.is_none_or(|lo| n >= lo) && max.is_none_or(|hi| n <= hi);
                ok.then(|| Value::Number(Number::from(n)))
            }
            ParamKind::Float { min, max, .. } => {
                let n = value.as_f64().and_then(FiniteF64::new)?;
                let v = n.get();
                let ok = min.is_none_or(|lo| v >= lo.get()) && max.is_none_or(|hi| v <= hi.get());
                ok.then(|| Value::Number(Number::from_f64(v).expect("FiniteF64 is finite")))
            }
            ParamKind::Bool { .. } => value.as_bool().map(Value::Bool),
            ParamKind::Select { options, .. } => {
                let s = value.as_str()?;
                options
                    .iter()
                    .any(|opt| opt.value == s)
                    .then(|| Value::String(s.to_owned()))
            }
        }
    }
}

/// Validates a node's parameter schema list.
pub fn check_specs(specs: &[ParamSpec]) -> io::Result<()> {
    if specs.len() > MAX_PARAMS_PER_NODE {
        return Err(InvalidData.into());
    }
    let mut seen = BTreeSet::new();
    for spec in specs {
        spec.check()?;
        if !seen.insert(spec.key.as_str()) {
            return Err(InvalidData.into());
        }
    }
    Ok(())
}

/// Resolves the runtime `params` map for a declared node.
///
/// Iterates strictly over `specs` so undeclared keys, app common settings and secrets can never
/// appear in the resolved map. Invalid or missing values fall back to each parameter's default.
pub fn resolve_params(specs: &[ParamSpec], stored: Option<&Value>) -> BTreeMap<String, Value> {
    let map = stored.and_then(Value::as_object);
    specs
        .iter()
        .map(|spec| {
            let value = map
                .and_then(|obj| obj.get(&spec.key))
                .and_then(|raw| spec.normalize_value(raw))
                .unwrap_or_else(|| spec.default_value());
            (spec.key.clone(), value)
        })
        .collect()
}

/// Keeps only stored parameter values that are declared and valid for `specs`.
pub fn filter_valid_stored_params(
    specs: &[ParamSpec],
    stored: Option<&Value>,
) -> BTreeMap<String, Value> {
    let Some(map) = stored.and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    specs
        .iter()
        .filter_map(|spec| {
            let value = map.get(&spec.key).and_then(|raw| spec.normalize_value(raw))?;
            Some((spec.key.clone(), value))
        })
        .collect()
}

/// Whether `value` is a valid non-secret `pluginParams` map suitable for workflow sharing
/// (`share.rs`), checked without requiring the plugin manifest to be installed on this device.
pub fn is_shareable_param_map(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if map.is_empty() || map.len() > MAX_PARAMS_PER_NODE {
        return false;
    }
    map.iter().all(|(key, val)| {
        param_token(key)
            && match val {
                Value::String(s) => string_value_valid(s, MAX_PARAM_STRING_CHARS),
                Value::Bool(_) => true,
                Value::Number(n) => {
                    n.is_i64()
                        || n.as_f64()
                            .is_some_and(|f| f.is_finite() && !(f == 0.0 && f.is_sign_negative()))
                }
                Value::Null | Value::Array(_) | Value::Object(_) => false,
            }
    })
}
