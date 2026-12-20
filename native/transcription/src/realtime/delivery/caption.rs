use super::{FINAL_WINDOW, monotonic_ns};
use crate::realtime::events::Update;
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Clone)]
struct Row {
    streaming: bool,
    source: &'static str,
    namespace: String,
    item_id: String,
    revision: u64,
    connection_revision: u64,
    start_order: u64,
    received: Instant,
}

impl Row {
    fn new(raw: &Update, streaming: bool) -> Self {
        Self {
            streaming, source: raw.source, namespace: raw.namespace.clone(), item_id: raw.item_id.clone(),
            connection_revision: raw.connection_revision, start_order: raw.start_order,
            revision: raw.revision, received: raw.received.unwrap_or_else(Instant::now),
        }
    }

    fn payload(&self, state: &str, text: &str, speakers: &[String]) -> Value {
        json!({
            "source": self.source, "namespace": self.namespace, "item_id": self.item_id,
            "connection_revision": self.connection_revision, "start_order": self.start_order,
            "revision": self.revision, "state": state, "text": text, "translations": [],
            "expires_ns": monotonic_ns(self.received) + FINAL_WINDOW.as_nanos() as u64,
            "speakers": speakers,
        })
    }
}

/// Only the session reader can construct a final. In particular there is no
/// conversion from a display row, or mutable access to the recognizer's update.
#[derive(Clone)]
pub struct FinalTranscript {
    row: Row,
    text: String,
    language: String,
    speakers: Vec<String>,
    levels: Vec<u16>,
    interval: Option<(Instant, Instant)>,
}

impl FinalTranscript {
    pub fn source(&self) -> &'static str { self.row.source }
    pub fn namespace(&self) -> &str { &self.row.namespace }
    pub fn item_id(&self) -> &str { &self.row.item_id }
    pub fn revision(&self) -> u64 { self.row.revision }
    pub fn received(&self) -> Instant { self.row.received }
    pub fn text(&self) -> &str { &self.text }
    pub fn language(&self) -> &str { &self.language }
    pub fn speakers(&self) -> &[String] { &self.speakers }
    pub fn levels(&self) -> &[u16] { &self.levels }
    pub fn interval(&self) -> Option<(Instant, Instant)> { self.interval }
    pub(super) fn payload(&self) -> Value { self.row.payload("final", &self.text, &self.speakers) }
}

pub struct Preview {
    row: Row,
    text: String,
}

pub struct Discard {
    row: Row,
    reason: Reason,
}

enum Reason { Expired, Empty, Incomplete }

/// A display row can never be passed to the final processor.
///
/// ```compile_fail,E0308
/// use astarot_transcription::realtime::delivery::{Current, Display, Output, Process};
/// fn forward(row: Display, process: Process, current: Current, output: Output) {
///     if let Display::Preview(preview) = row {
///         process(&preview, current, output).unwrap();
///     }
/// }
/// ```
pub enum Display {
    Preview(Preview),
    Discard(Discard),
}

impl Display {
    /// Even a successful completion from the second socket can only retire a preview.
    pub(in crate::realtime) fn from_stream(raw: Update) -> Self {
        let row = Row::new(&raw, true);
        if raw.state == "partial" && !raw.is_final && !raw.text.trim().is_empty() {
            Self::Preview(Preview { row, text: raw.text })
        } else {
            Self::Discard(Discard { row, reason: Reason::Incomplete })
        }
    }

    pub fn streaming(&self) -> bool {
        match self {
            Self::Preview(p) => p.row.streaming,
            Self::Discard(d) => d.row.streaming,
        }
    }

    pub fn namespace(&self) -> &str {
        match self {
            Self::Preview(p) => &p.row.namespace,
            Self::Discard(d) => &d.row.namespace,
        }
    }

    pub fn payload(&self) -> Value {
        match self {
            Self::Preview(p) => p.row.payload("partial", &p.text, &[]),
            // All three retire the row without an outcome.
            Self::Discard(d) => match d.reason {
                Reason::Expired | Reason::Empty | Reason::Incomplete => d.row.payload("discarded", "", &[]),
            },
        }
    }
}

pub(super) enum Caption {
    Display(Display),
    Final(FinalTranscript),
}

pub(super) fn classify(raw: Update) -> Caption {
    let row = Row::new(&raw, false);
    let reason = if Instant::now() >= row.received + FINAL_WINDOW {
        Reason::Expired
    } else if raw.state == "final" && raw.is_final {
        if !raw.text.trim().is_empty() {
            return Caption::Final(FinalTranscript {
                row, text: raw.text, language: raw.language, speakers: raw.speakers,
                levels: raw.levels, interval: raw.interval,
            });
        }
        Reason::Empty
    } else if raw.state == "partial" && !raw.is_final {
        return Caption::Display(Display::Preview(Preview { row, text: raw.text }));
    } else {
        Reason::Incomplete
    };
    Caption::Display(Display::Discard(Discard { row, reason }))
}
