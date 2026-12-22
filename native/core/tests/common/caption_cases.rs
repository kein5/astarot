//! The confirmation contract. The core checks these fields against real
//! notifications and CoreLink consumes the same rows, including both deltas.
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case { Send, Confirm, Quiet, Filter, TranslationFailure, CaptionsOnly, Listening, Unfinished, RouteStopped, PluginApproved, PluginUnapproved }

pub const CASES: &[Case] = &[
    Case::Send, Case::Confirm, Case::Quiet, Case::Filter, Case::TranslationFailure,
    Case::CaptionsOnly, Case::Listening, Case::Unfinished, Case::RouteStopped,
    Case::PluginApproved, Case::PluginUnapproved,
];

pub const FINAL: &str = "こんにちは";
pub const CAPTION: &str = "/run/realtime_caption";

impl Case {
    pub fn previews(self) -> Vec<Value> {
        if self == Self::RouteStopped { return vec![] }
        ["こん", "こん…"].map(|text| self.row("partial", text)).to_vec()
    }

    fn row(self, state: &str, text: &str) -> Value {
        json!({
            "source": if self == Self::Listening { "speaker" } else { "mic" },
            "state": state, "text": text, "generation": 1, "namespace": "test", "item_id": "item_1",
        })
    }

    pub fn finals(self) -> Vec<Value> {
        let reason = match self {
            Self::Unfinished | Self::RouteStopped => return vec![],
            Self::Confirm => Some("held"),
            Self::Quiet => Some("quiet"),
            Self::Filter => Some("filtered"),
            Self::CaptionsOnly => Some("captions_only"),
            _ => None,
        };
        let mut rows = vec![self.row("final", FINAL)];
        if reason.is_none() {
            rows.push(self.row("translated", FINAL));
        }
        let mut outcome = self.row("outcome", "");
        outcome.as_object_mut().unwrap().remove("text");
        outcome["reason"] = if self == Self::PluginUnapproved { json!("vrchat_off") } else { json!(reason) };
        outcome["outcome"] = json!(if reason.is_some() { "not_delivered" } else { "delivered" });
        rows.push(outcome);
        rows
    }
}
