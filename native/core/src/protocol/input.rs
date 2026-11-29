//! The typed values the endpoints take from a request.
//!
//! Each type decodes the request's value (the JSON the UI sent) by the rule its endpoint has
//! always used: the Python backend's `str(data)`, `int(data)` or `float(data)`, or its own shape.
//! A decoding never fails: where Python raised, the type holds `None`, and the endpoint answers as
//! it did then. A handler registered with `Builder::command` receives one of these and never sees
//! the JSON or the coercions.

use super::coerce::{python_float, python_int, python_str, truthy};
use serde_json::{Map, Number, Value, json};

/// How an endpoint reads the value its request carries.
pub trait FromRequest: Sized {
    fn from_request(data: &Value) -> Self;
}

/// The value as the UI sent it, for a key's own check to read.
impl FromRequest for Value {
    fn from_request(data: &Value) -> Self {
        data.clone()
    }
}

/// `str(data)`: the text of any value, as the Python backend made it (`null` is `"None"`).
#[derive(Clone, Debug, PartialEq)]
pub struct Text(pub String);

impl FromRequest for Text {
    fn from_request(data: &Value) -> Self {
        Text(python_str(data))
    }
}

/// `str(data).strip()`: a key or a title, without the spaces around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Trimmed(pub String);

impl FromRequest for Trimmed {
    fn from_request(data: &Value) -> Self {
        Trimmed(python_str(data).trim().to_string())
    }
}

/// `str(data) if data else None`: text, or none for a value Python read as false.
#[derive(Clone, Debug, PartialEq)]
pub struct TextIfAny(pub Option<String>);

impl FromRequest for TextIfAny {
    fn from_request(data: &Value) -> Self {
        TextIfAny(truthy(data).then(|| python_str(data)))
    }
}

/// `int(data)`: a whole number, or `None` where Python raised.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Int(pub Option<i64>);

impl FromRequest for Int {
    fn from_request(data: &Value) -> Self {
        Int(python_int(data))
    }
}

/// `float(data)`: a number, or `None` where Python raised. A boolean counts (`True` is 1.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Float(pub Option<f64>);

impl FromRequest for Float {
    fn from_request(data: &Value) -> Self {
        Float(python_float(data))
    }
}

/// `float(data)` of a value that is not a boolean, as the recognition thresholds read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure(pub Option<f64>);

impl FromRequest for Measure {
    fn from_request(data: &Value) -> Self {
        Measure((!data.is_boolean()).then(|| python_float(data)).flatten())
    }
}

/// A chat reading region as the UI sends it: an object whose decimals are rounded to four places
/// (`round(value, 4)`), so the slider's jitter does not reach `config.json`. Anything else is kept
/// as it came, for the key's check to refuse.
#[derive(Clone, Debug, PartialEq)]
pub struct Region(pub Value);

impl FromRequest for Region {
    fn from_request(data: &Value) -> Self {
        let round4 = |value: &Value| match value {
            Value::Number(n) if n.is_f64() => {
                n.as_f64().and_then(|f| Number::from_f64(crate::config::round_decimal(f, 4))).map_or_else(|| value.clone(), Value::Number)
            }
            other => other.clone(),
        };
        Region(match data {
            Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), round4(v))).collect::<Map<_, _>>()),
            other => other.clone(),
        })
    }
}

/// The translation weight a request chooses (`setCtranslate2WeightType`): `str(data)`, or an
/// object with `weight_type` and `accept_non_commercial_license` (only `true` accepts).
#[derive(Clone, Debug, PartialEq)]
pub struct WeightChoice {
    pub weight: String,
    pub accepted: bool,
}

impl FromRequest for WeightChoice {
    fn from_request(data: &Value) -> Self {
        match data {
            Value::Object(object) => WeightChoice {
                weight: object.get("weight_type").map_or_else(|| "None".to_string(), python_str),
                accepted: object.get("accept_non_commercial_license") == Some(&json!(true)),
            },
            other => WeightChoice { weight: python_str(other), accepted: false },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_input_reads_a_value_as_its_python_handler_did() {
        assert_eq!(Text::from_request(&json!(null)).0, "None");
        assert_eq!(Text::from_request(&json!(true)).0, "True");
        assert_eq!(Text::from_request(&json!(12)).0, "12");
        assert_eq!(Text::from_request(&json!({"a": 1})).0, r#"{"a":1}"#);
        assert_eq!(Trimmed::from_request(&json!("  sk-key \n")).0, "sk-key");
        // The version an update asks for (`/run/update_software`).
        for none in [json!(null), json!(""), json!(0), json!([]), json!({})] {
            assert_eq!(TextIfAny::from_request(&none).0, None, "{none}");
        }
        assert_eq!(TextIfAny::from_request(&json!("0.5.0")).0.as_deref(), Some("0.5.0"));
        assert_eq!(TextIfAny::from_request(&json!(true)).0.as_deref(), Some("True"));
        assert_eq!(Int::from_request(&json!("1_000")).0, Some(1000));
        assert_eq!(Int::from_request(&json!(2.9)).0, Some(2));
        assert_eq!(Int::from_request(&json!(true)).0, Some(1));
        assert_eq!(Int::from_request(&json!("x")).0, None);
        assert_eq!(Float::from_request(&json!(false)).0, Some(0.0));
        assert_eq!(Float::from_request(&json!(" 0.5 ")).0, Some(0.5));
        assert_eq!(Measure::from_request(&json!(true)).0, None);
        assert_eq!(Measure::from_request(&json!("300")).0, Some(300.0));
        assert_eq!(Region::from_request(&json!({"x": 0.123456789, "y": 1, "w": "a", "h": 0.5})).0, json!({"x": 0.1235, "y": 1, "w": "a", "h": 0.5}));
        assert_eq!(Region::from_request(&json!([1.23456])).0, json!([1.23456]));
        assert_eq!(
            WeightChoice::from_request(&json!({"weight_type": "m2m100_1.2b", "accept_non_commercial_license": true})),
            WeightChoice { weight: "m2m100_1.2b".into(), accepted: true }
        );
        assert_eq!(WeightChoice::from_request(&json!({})), WeightChoice { weight: "None".into(), accepted: false });
        assert_eq!(WeightChoice::from_request(&json!("small")), WeightChoice { weight: "small".into(), accepted: false });
    }
}
