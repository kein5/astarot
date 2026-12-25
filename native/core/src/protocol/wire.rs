//! The line format between the UI and the core (`docs/spec/ipc-protocol.md`).
//!
//! A request is one line of JSON: `{"endpoint": "/set/data/osc_port", "data": "<base64>"}`, where
//! `data` is the value as `JSON.stringify` wrote it, in Base64. An answer or a notification is one
//! line too: `{"status": 200, "endpoint": "/set/data/osc_port", "result": 9001}`. The format is the
//! one the Python sidecar spoke over stdin and stdout; the UI keeps using it. A request may also
//! carry `origin` and `request_id`, which its answer line repeats (`ReplyTo`).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use super::coerce::truthy;
use serde_json::{Map, Value, json};

/// The longest `request_id` a request may carry. A longer one is not repeated in the answer.
pub const REQUEST_ID_MAX_LEN: usize = 128;

/// One request read from the UI.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The endpoint as sent. A request without a string endpoint is answered with 404.
    pub endpoint: Option<String>,
    /// The decoded value, or `Value::Null` when the request carried none.
    pub data: Value,
    /// What the answer repeats of the request.
    pub reply_to: ReplyTo,
}

/// What a request said about itself that its answer line repeats, so that the window that asked,
/// and the request in it, can tell this answer from the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplyTo {
    /// `Some("settings")` for the settings window's (#1236).
    pub origin: Option<Value>,
    /// The UI's name for this one request, repeated unchanged (#1327): a string of at most
    /// `REQUEST_ID_MAX_LEN` bytes. Anything else is left out of the answer.
    pub request_id: Option<String>,
}

/// What one line from the UI held.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// A blank line, or a JSON value Python reads as false (`{}`, `[]`, `0`, `""`, `null`).
    Nothing,
    Request(Request),
    /// Not JSON, or JSON that is not an object. Logged and skipped.
    Malformed,
}

/// Reads one line the way `Main.receiver` did.
pub fn parse_line(line: &str) -> Incoming {
    let text = line.trim();
    if text.is_empty() {
        return Incoming::Nothing;
    }
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => return Incoming::Malformed,
    };
    if !truthy(&value) {
        return Incoming::Nothing;
    }
    let Value::Object(object) = value else {
        // `received_data.get` raises on a list or a number; the receiver logged it and went on.
        return Incoming::Malformed;
    };
    let endpoint = object.get("endpoint").and_then(Value::as_str).map(str::to_string);
    let data = match object.get("data") {
        None | Some(Value::Null) => Value::Null,
        Some(encoded) => decode_data(encoded),
    };
    let origin = object.get("origin").filter(|origin| !origin.is_null()).cloned();
    let request_id = object
        .get("request_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= REQUEST_ID_MAX_LEN)
        .map(str::to_string);
    Incoming::Request(Request { endpoint, data, reply_to: ReplyTo { origin, request_id } })
}

/// `encodeBase64`: Base64, then UTF-8, then JSON. Anything that fails gives an empty object.
pub fn decode_data(encoded: &Value) -> Value {
    let Some(text) = encoded.as_str() else {
        return Value::Object(Map::new());
    };
    let Ok(bytes) = STANDARD.decode(text.trim_end_matches(['\n', '\r'])) else {
        return Value::Object(Map::new());
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Value::Object(Map::new());
    };
    serde_json::from_str(&text).unwrap_or_else(|_| Value::Object(Map::new()))
}

/// Encodes a value the way the UI does (`encode(JSON.stringify(value))`), for tests and tools.
pub fn encode_data(value: &Value) -> String {
    STANDARD.encode(serde_json::to_string(value).expect("a JSON value serializes"))
}

fn build_request_line(endpoint: &str, data: Option<&Value>, request_id: Option<&str>) -> String {
    let mut object = Map::new();
    object.insert("endpoint".into(), Value::String(endpoint.to_string()));
    if let Some(data) = data {
        object.insert("data".into(), Value::String(encode_data(data)));
    }
    if let Some(request_id) = request_id {
        object.insert("request_id".into(), Value::String(request_id.to_string()));
    }
    Value::Object(object).to_string()
}

/// One request line, as the UI writes it.
pub fn request_line(endpoint: &str, data: Option<&Value>) -> String {
    build_request_line(endpoint, data, None)
}

/// One request line carrying a `request_id`, as the UI writes it (#1327).
pub fn request_line_with_id(endpoint: &str, data: Option<&Value>, request_id: &str) -> String {
    build_request_line(endpoint, data, Some(request_id))
}

/// One answer or notification line.
pub fn response_line(status: u16, endpoint: Option<&str>, result: &Value) -> String {
    json!({ "status": status, "endpoint": endpoint, "result": result }).to_string()
}

/// The answer to a request: the line repeats the request's origin (the settings window, the VR
/// panel, #1236) and its `request_id` (#1327), when it had them.
pub fn response_line_for(status: u16, endpoint: Option<&str>, result: &Value, to: &ReplyTo) -> String {
    let mut line = json!({ "status": status, "endpoint": endpoint, "result": result });
    if let Value::Object(object) = &mut line {
        if let Some(origin) = &to.origin {
            object.insert("origin".into(), origin.clone());
        }
        if let Some(request_id) = &to.request_id {
            object.insert("request_id".into(), Value::String(request_id.clone()));
        }
    }
    line.to_string()
}
