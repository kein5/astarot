//! The boundary between the UI and the core: the only part of the core that reads the format the
//! Python sidecar spoke (`docs/spec/ipc-protocol.md`).
//!
//! - [`wire`]: one line of JSON per request and per answer, with the request's value in Base64.
//! - `coerce.rs`: how the Python backend read a request's value: `str(data)`, `int(data)`,
//!   `float(data)` and its truth value. Every endpoint that read its value that way still does,
//!   through these, so a value the UI sends gives the same answer as before.
//! - [`input`]: the typed values the endpoints take, decoded from a request's value with those
//!   rules. A handler that takes one of them receives the value as its type
//!   (`Builder::command` in the routes) and never sees the JSON.
//!
//! The rest of the core answers with a [`Reply`]: a status and a JSON result, which the dispatch
//! writes as the answer line.

mod coerce;
pub mod input;
pub mod wire;

pub use coerce::truthy;
pub use wire::{
    Incoming, REQUEST_ID_MAX_LEN, ReplyTo, Request, decode_data, encode_data, parse_line, request_line,
    request_line_with_id, response_line, response_line_for,
};

use serde_json::{Value, json};

/// What a handler answers: a status and a result (`{"status": ..., "result": ...}` in Python).
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub result: Value,
}

impl Reply {
    pub fn ok(result: impl Into<Value>) -> Self {
        Self { status: 200, result: result.into() }
    }

    pub fn status(status: u16, result: impl Into<Value>) -> Self {
        Self { status, result: result.into() }
    }

    /// A 400 answer with the error body.
    pub fn error(error: crate::errors::ErrorReply) -> Self {
        Self { status: 400, result: error.into_body() }
    }

    /// The answer of a voice endpoint that cannot act in the current state: 409 and a code.
    pub fn conflict(code: &str) -> Self {
        Self { status: 409, result: json!({ "error_code": code }) }
    }
}
