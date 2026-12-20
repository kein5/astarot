//! The single microphone line follows the most recently started visible utterance.
//! Delivery and the multi-row log still receive every final.
use serde_json::Value;

#[derive(Default)]
pub(super) struct Order {
    connection: Option<(u64, u64)>,
    namespace: Option<String>,
    closed: bool,
    row: Option<Row>,
}

struct Row {
    item: String,
    start: u64,
    revision: u64,
    state: State,
}

#[derive(PartialEq)]
enum State {
    Preview,
    Final,
    Translated,
    Discarded,
}

impl Order {
    pub(super) fn preview(&self) -> bool {
        self.row.as_ref().is_some_and(|r| r.state == State::Preview)
    }

    pub(super) fn retire(&mut self) {
        if let Some(row) = &mut self.row {
            row.state = State::Discarded;
        }
    }

    fn connect(&mut self, generation: u64, value: &Value) -> bool {
        let connection = (
            generation,
            value["connection_revision"].as_u64().unwrap_or(0),
        );
        if self.connection > Some(connection) {
            return false;
        }
        if self.connection != Some(connection) {
            *self = Self {
                connection: Some(connection),
                ..Self::default()
            };
        }
        if let Some(namespace) = value["namespace"].as_str() {
            if self.namespace.as_deref().is_some_and(|n| n != namespace) {
                return false;
            }
            self.namespace.get_or_insert_with(|| namespace.to_owned());
        }
        true
    }

    pub(super) fn observe(&mut self, generation: u64, mic: &Value) {
        if self.connect(generation, mic) {
            self.closed |= mic["captions_active"] == false
                || matches!(
                    mic["state"].as_str(),
                    Some("failed" | "closed" | "stopping")
                );
            if self.closed {
                self.retire();
            }
        }
    }

    pub(super) fn accept(&mut self, value: &Value, kind: &str) -> bool {
        let state = match kind {
            "partial" => State::Preview,
            "final" => State::Final,
            "translated" => State::Translated,
            "discarded" => State::Discarded,
            _ => return false,
        };
        let (Some(generation), Some(item), Some(start), Some(revision)) = (
            value["generation"].as_u64(),
            value["item_id"].as_str(),
            value["start_order"].as_u64(),
            value["revision"].as_u64(),
        ) else {
            // Legacy notifications do not carry ordering metadata.
            return self.row.is_none() && !self.closed && self.namespace.is_none();
        };
        if !self.connect(generation, value) || self.closed {
            return false;
        }
        if let Some(row) = &self.row {
            if start < row.start {
                return false;
            }
            if start == row.start
                && (row.item != item
                    || revision <= row.revision
                    || !matches!(
                        (&row.state, &state),
                        (State::Preview, _) | (State::Final, State::Translated)
                    ))
            {
                return false;
            }
        }
        if state == State::Discarded && self.row.as_ref().is_none_or(|r| r.start != start) {
            return false;
        }
        self.row = Some(Row {
            item: item.to_owned(),
            start,
            revision,
            state,
        });
        true
    }
}
