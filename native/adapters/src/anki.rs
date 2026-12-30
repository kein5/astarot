//! Direct additions through AnkiConnect API v1. Run these blocking calls on a worker.
//! A review owns the exact note checked by Anki. Only consuming it can write a note.
//! See <https://github.com/FooSoft/anki-connect/blob/ae5579e797fcce724afc1b72f6460e591f1f6c1b/API_V1.md>.

use astarot_net_transport::{http, Cancel, Socket};
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REPLY: usize = 256 * 1024;

/// No server messages, credentials or note contents reach diagnostics.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidInput,
    Authentication,
    NotSent,
    Unavailable,
    InvalidReply,
    CollectionChanged,
    Duplicate,
    Rejected,
}

/// Borrow the key only for the operation. The host owns credential storage.
pub struct Client<'a> {
    key: Option<&'a str>,
    cancel: &'a Cancel,
    port: u16,
}

/// Names come from the chosen Anki collection. All field values are plain text.
pub struct Sentence<'a> {
    pub deck: &'a str,
    pub note_type: &'a str,
    pub sentence_field: &'a str,
    pub meaning_field: &'a str,
    pub sentence: &'a str,
    pub meaning: &'a str,
}

/// The profile and session returned by Anki before the user selects a destination.
pub struct Collection {
    pub profile: String,
    session: String,
}

/// A single use confirmation. Discard on edit, cancellation or destination change.
pub struct Review {
    params: Value,
    receipt: Receipt,
}

/// A random tag lets the host reconcile a lost response without replaying a write.
pub struct Receipt {
    session: String,
    tag: String,
}

#[must_use]
pub enum Outcome {
    Added(i64),
    Rejected(Error),
    Unknown(Receipt),
}

impl<'a> Client<'a> {
    pub fn new(key: Option<&'a str>, cancel: &'a Cancel) -> Result<Self, Error> {
        if let Some(key) = key
            && (key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err(Error::Authentication);
        }
        Ok(Self { key, cancel, port: 8765 })
    }

    pub fn collection(&self) -> Result<Collection, Error> {
        let result = self.call("collection.get", json!({}))?;
        let required = |name: &str| {
            result[name].as_str().filter(|s| !s.trim().is_empty()).map(str::to_owned).ok_or(Error::InvalidReply)
        };
        Ok(Collection { profile: required("profile")?, session: required("session")? })
    }

    /// Send only after the host has shown the selected text and destination to the user.
    pub fn validate(&self, collection: &Collection, input: Sentence<'_>) -> Result<Review, Error> {
        let Sentence { deck, note_type, sentence_field, meaning_field, sentence, meaning } = input;
        if sentence_field == meaning_field
            || [deck, note_type, sentence_field, meaning_field, sentence, meaning]
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 16_384 || s.contains('\0'))
        {
            return Err(Error::InvalidInput);
        }
        let mut bytes = [0; 16];
        astarot_net_transport::client_config()
            .crypto_provider()
            .secure_random
            .fill(&mut bytes)
            .map_err(|_| Error::Unavailable)?;
        let tag = format!("astarot_{:032x}", u128::from_be_bytes(bytes));
        let mut note = json!({
            "deck": {"name": deck},
            "noteType": {"name": note_type},
            "fields": {(sentence_field): html(sentence), (meaning_field): html(meaning)},
            "tags": [tag],
            "duplicates": {"allow": false, "scope": "collection"},
            "rejectEmptyQuestions": true
        });
        let result = self.call("notes.validate", json!({"session": collection.session, "note": note}))?;
        let duplicates = result["duplicateNoteIds"].as_array().ok_or(Error::InvalidReply)?;
        if !duplicates.is_empty() {
            return Err(Error::Duplicate);
        }
        match result["valid"].as_bool() {
            Some(false) => return Err(Error::Rejected),
            Some(true) if result["issues"].as_array().is_some_and(Vec::is_empty) => {}
            _ => return Err(Error::InvalidReply),
        }
        note["session"] = json!(collection.session);
        Ok(Review { params: note, receipt: Receipt { session: collection.session.clone(), tag } })
    }

    /// Never retry the write. A broken connection can mean the note is already in Anki.
    pub fn add(&self, review: Review) -> Outcome {
        match self.call("notes.create", review.params) {
            Ok(result) => match entity_id(&result["noteId"]) {
                Some(id)
                    if result["cardIds"].as_array().is_some_and(|ids| ids.iter().all(|id| entity_id(id).is_some())) =>
                {
                    Outcome::Added(id)
                }
                _ => Outcome::Unknown(review.receipt),
            },
            Err(e @ (Error::NotSent | Error::Rejected | Error::Authentication | Error::CollectionChanged)) => {
                Outcome::Rejected(e)
            }
            Err(_) => Outcome::Unknown(review.receipt),
        }
    }

    /// Only a unique match resolves a receipt. An empty search can race a pending write.
    pub fn reconcile(&self, receipt: &Receipt) -> Result<Option<i64>, Error> {
        let page = self.call(
            "notes.search",
            json!({
                "session": receipt.session, "query": format!("tag:{}", receipt.tag), "limit": 2
            }),
        )?;
        let ids = page["ids"].as_array().ok_or(Error::InvalidReply)?;
        let [id] = ids.as_slice() else { return Ok(None) };
        if page.get("nextCursor") != Some(&Value::Null) {
            return Ok(None);
        }
        let number = entity_id(id).ok_or(Error::InvalidReply)?;
        // Anki tag searches can also find child tags. Require the exact receipt.
        let note = self.call("notes.get", json!({"session": receipt.session, "id": id}))?;
        let tags = note["tags"].as_array().ok_or(Error::InvalidReply)?;
        Ok((&note["id"] == id && tags.iter().any(|t| t == &receipt.tag)).then_some(number))
    }

    fn connect(&self) -> Result<Socket, Error> {
        let address = (Ipv4Addr::LOCALHOST, self.port);
        let deadline = Instant::now() + TIMEOUT;
        let tcp = self.cancel.connect(address.into(), TIMEOUT).map_err(|_| Error::NotSent)?;
        // A blocking write cannot observe the shared deadline or cancellation while the peer stalls.
        tcp.set_nonblocking(true).map_err(|_| Error::NotSent)?;
        let mut socket = Socket::new(tcp, self.cancel.clone());
        socket.set_deadline(Some(deadline));
        Ok(socket)
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, Error> {
        if self.cancel.is_cancelled() {
            return Err(Error::NotSent);
        }
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        let mut socket = self.connect()?;
        let host = format!("127.0.0.1:{}", self.port);
        let length = body.len().to_string();
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Connection", "close"),
            ("Content-Type", "application/json"),
            ("Content-Length", length.as_str()),
        ];
        let auth = self.key.map(|key| format!("Bearer {key}"));
        if let Some(auth) = auth.as_deref() {
            headers.push(("Authorization", auth));
        }
        http::send_request(&mut socket, "POST", "/api/v1", &headers, body.as_bytes())
            .map_err(|_| Error::Unavailable)?;
        let mut reply = http::read_response(socket, "POST").map_err(|_| Error::Unavailable)?;
        match reply.status {
            200 => {}
            401 | 403 => return Err(Error::Authentication),
            _ => return Err(Error::Unavailable),
        }
        let data = reply.body.read_up_to(MAX_REPLY + 1).map_err(|_| Error::Unavailable)?;
        if data.len() > MAX_REPLY || reply.body.ended_early() {
            return Err(Error::InvalidReply);
        }
        let mut rpc: Value = serde_json::from_slice(&data).map_err(|_| Error::InvalidReply)?;
        if rpc["jsonrpc"] != "2.0" || rpc["id"] != 1 {
            return Err(Error::InvalidReply);
        }
        match (rpc.get("result"), rpc.get("error")) {
            (Some(_), None) => Ok(rpc["result"].take()),
            (None, Some(error)) => Err(match error["code"].as_i64() {
                Some(1005) => Error::CollectionChanged,
                Some(1001..=1004 | -32602) => Error::Rejected,
                _ => Error::InvalidReply,
            }),
            _ => Err(Error::InvalidReply),
        }
    }
}

fn entity_id(value: &Value) -> Option<i64> {
    let raw = value.as_str()?;
    let id = raw.parse::<i64>().ok()?;
    (id > 0 && id.to_string() == raw).then_some(id)
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('[', "&#91;")
        .replace(']', "&#93;")
        .replace("\r\n", "\n")
        .replace(['\r', '\n'], "<br>")
}
