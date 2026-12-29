//! Partial updates of voice settings. Only the route controls may change routing.
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::VoiceSettingsChange;
use serde_json::{Value, json};

use super::CoreLink;
use crate::setting_rows::Writes;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routing {
    External,
    Managed,
}

impl Routing {
    pub fn parse(choice: &str) -> Option<Self> {
        match choice {
            "external" => Some(Self::External),
            "managed" => Some(Self::Managed),
            _ => None,
        }
    }

    fn patch(self) -> VoiceSettingsChange {
        let routing = match self {
            Self::External => "external",
            Self::Managed => "managed",
        };
        VoiceSettingsChange::from_value(&json!({ "routing": routing }))
            .expect("routing patch is valid")
    }

    /// Keep the row's pending state and the core's refusal together.
    pub fn write(self, link: &CoreLink, writes: &mut Writes, row: &'static str) -> bool {
        writes.send_command(link, row, CoreCommand::SetVoiceSettings(Some(self.patch())))
    }
}

pub(crate) struct TtsPatch(VoiceSettingsChange);

impl TtsPatch {
    pub fn new(fields: Value) -> Option<Self> {
        if fields.get("routing").is_some() {
            return None;
        }
        // Check field names and types without filling in defaults for omitted fields.
        VoiceSettingsChange::from_value(&fields).map(Self)
    }

    pub fn write(self, link: &CoreLink, writes: &mut Writes) -> bool {
        writes.send_command(link, "tts.voice", CoreCommand::SetVoiceSettings(Some(self.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_choices_and_tts_edits_cannot_overwrite_each_other() {
        for (choice, route) in [("managed", Routing::Managed), ("external", Routing::External)] {
            assert_eq!(Routing::parse(choice), Some(route));
            assert_eq!(route.patch().to_value(), json!({ "routing": choice }));
            assert!(TtsPatch::new(route.patch().to_value()).is_none());
        }
        assert_eq!(Routing::parse("device"), None);
        let edit = json!({ "mode": "translated", "output_device": "" });
        assert_eq!(TtsPatch::new(edit.clone()).unwrap().0.to_value(), edit);
        assert!(TtsPatch::new(json!({ "mode": true })).is_none());
        assert!(TtsPatch::new(json!({ "unknown": "" })).is_none());
    }
}
