//! Names for the voices that speaker diarization tells apart (#447).
//!
//! The speech server labels the voices of one realtime session "A", "B", ...; a label means
//! nothing outside that session, and the labels start again with the next one. The user may give
//! a label a name for its session: the UI keeps the names for the log and the desktop captions,
//! and the core hands them to the VR large log ([`Core::name_overlay_speakers`]) and keeps them
//! for the WebSocket messages, which carry them only when the user chose so (#1035). The names
//! are not saved, and `process.log` masks them (`speaker_names` in
//! `log::SENSITIVE_ENDPOINT_MARKERS`).

use super::routes::{Builder, OPEN};
use super::{Core, ok};
use crate::errors::UiErrorCode;
use crate::protocol::Reply;
use serde_json::{Map, Value, json};
use std::sync::Mutex;

/// The most voices one request names (the server tells up to eight apart).
const MAX_LABELS: usize = 8;
/// The longest name, in characters.
pub const MAX_NAME: usize = 32;
const MAX_NAMESPACE: usize = 128;
const INVALID: UiErrorCode = UiErrorCode::SpeakerNamesInvalid;
/// The sessions whose names are kept for the WebSocket messages, as many as the VR logs keep.
const MAX_NAMED_SESSIONS: usize = 4;

/// The names the user gave the voices of the latest sessions (#1035): each session's labels with
/// their names, in memory only.
#[derive(Default)]
pub(crate) struct SpeakerNames(Mutex<Vec<(String, Vec<(String, String)>)>>);

impl SpeakerNames {
    /// The whole set of names of a session; it becomes the latest.
    fn keep(&self, namespace: &str, names: &[(String, String)]) {
        let mut kept = self.0.lock().unwrap();
        kept.retain(|(named, _)| named != namespace);
        kept.push((namespace.to_string(), names.to_vec()));
        let excess = kept.len().saturating_sub(MAX_NAMED_SESSIONS);
        kept.drain(..excess);
    }

    /// The names of `labels` in the session `namespace`, for the labels that have one.
    pub(crate) fn of(&self, namespace: &str, labels: &[String]) -> Map<String, Value> {
        let kept = self.0.lock().unwrap();
        let Some((_, names)) = kept.iter().find(|(named, _)| named == namespace) else {
            return Map::new();
        };
        labels
            .iter()
            .filter_map(|label| names.iter().find(|(named, _)| named == label))
            .map(|(label, name)| (label.clone(), json!(name)))
            .collect()
    }
}

/// One to three capital letters, as the speech server labels a voice.
fn is_label(label: &str) -> bool {
    (1..=3).contains(&label.len()) && label.bytes().all(|b| b.is_ascii_uppercase())
}

/// `{"namespace": <session>, "names": {"A": "Mika", "B": ""}}`: the whole set of names of the
/// session. Spaces inside a name are made single and an empty name leaves its label unnamed.
fn request(data: &Value) -> Result<(String, Vec<(String, String)>), UiErrorCode> {
    let object = data.as_object().filter(|o| o.len() == 2).ok_or(INVALID)?;
    let namespace = object
        .get("namespace")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty() && n.len() <= MAX_NAMESPACE && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .ok_or(INVALID)?;
    let names = object.get("names").and_then(Value::as_object).filter(|n| n.len() <= MAX_LABELS).ok_or(INVALID)?;
    let mut result = Vec::new();
    for (label, name) in names {
        let name = name.as_str().ok_or(INVALID)?;
        if !is_label(label) || name.chars().any(char::is_control) {
            return Err(INVALID);
        }
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.chars().count() > MAX_NAME {
            return Err(INVALID);
        }
        if !name.is_empty() {
            result.push((label.clone(), name));
        }
    }
    Ok((namespace.to_string(), result))
}

fn set_names(core: &Core, data: &Value) -> Reply {
    let (namespace, names) = match request(data) {
        Ok(request) => request,
        Err(code) => return Reply::status(400, json!({ "error_code": code.as_str() })),
    };
    let answer: Map<String, Value> = names.iter().map(|(label, name)| (label.clone(), json!(name))).collect();
    core.speaker_names.keep(&namespace, &names);
    core.name_overlay_speakers(&namespace, names);
    ok(json!({ "namespace": namespace, "names": answer }))
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.with("/set/data/speaker_names", OPEN, |core, data| set_names(core, data));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_and_tidied() {
        let (namespace, names) = request(&json!({ "namespace": "0a1b", "names": { "A": "  ミカ   さん ", "B": "" } })).unwrap();
        assert_eq!(namespace, "0a1b");
        assert_eq!(names, vec![("A".to_string(), "ミカ さん".to_string())]);
        for bad in [
            json!(null),
            json!({ "namespace": "0a1b" }),
            json!({ "namespace": "", "names": {} }),
            json!({ "namespace": "a/b", "names": {} }),
            json!({ "namespace": "0a1b", "names": { "a": "x" } }),
            json!({ "namespace": "0a1b", "names": { "ABCD": "x" } }),
            json!({ "namespace": "0a1b", "names": { "A": 1 } }),
            json!({ "namespace": "0a1b", "names": { "A": "a\nb" } }),
            json!({ "namespace": "0a1b", "names": { "A": "x".repeat(33) } }),
            json!({ "namespace": "0a1b", "names": {}, "extra": 1 }),
        ] {
            assert_eq!(request(&bad), Err(INVALID), "{bad}");
        }
        let nine: Map<String, Value> = (0..9).map(|i| (char::from(b'A' + i).to_string(), json!("x"))).collect();
        assert_eq!(request(&json!({ "namespace": "n", "names": nine })), Err(INVALID));
    }

    fn labels(labels: &[&str]) -> Vec<String> {
        labels.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn the_names_of_a_message_s_voices_come_from_its_session() {
        let names = SpeakerNames::default();
        assert!(names.of("s1", &labels(&["A"])).is_empty(), "nothing named yet");
        names.keep("s1", &[("A".into(), "ミカ".into()), ("C".into(), "ソラ".into())]);
        // Only the message's own labels, and only those with a name.
        assert_eq!(Value::Object(names.of("s1", &labels(&["A", "B"]))), json!({ "A": "ミカ" }));
        // Another session's "A" is another voice.
        assert!(names.of("s2", &labels(&["A"])).is_empty());
        // A new set replaces the session's names; an empty one unnames them all.
        names.keep("s1", &[("B".into(), "リン".into())]);
        assert_eq!(Value::Object(names.of("s1", &labels(&["A", "B"]))), json!({ "B": "リン" }));
        names.keep("s1", &[]);
        assert!(names.of("s1", &labels(&["A", "B"])).is_empty());
        // The latest four sessions are kept.
        for session in ["s2", "s3", "s4", "s5"] {
            names.keep(session, &[("A".into(), session.into())]);
        }
        assert!(names.of("s1", &labels(&["B"])).is_empty(), "the oldest session is let go");
        assert_eq!(Value::Object(names.of("s2", &labels(&["A"]))), json!({ "A": "s2" }));
    }
}
