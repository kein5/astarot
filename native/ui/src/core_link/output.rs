//! Speech playback and output mute. Neither operation changes the input switches.
use astarot_core::dispatch::CoreCommand;
use super::{CoreError, CoreLink, RequestSlot};
use crate::setting_rows::Writes;
use serde_json::Value;

impl CoreLink {
    /// The microphone stop path needs no reply. Call outside the realtime state lock.
    pub(crate) fn stop_speech(&self) {
        self.send_command(CoreCommand::StopVoice);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMute {
    Mute,
    Resume,
}

impl OutputMute {
    fn command(self) -> CoreCommand {
        match self {
            Self::Mute => CoreCommand::MuteVoice,
            Self::Resume => CoreCommand::ResumeVoice,
        }
    }

    pub(crate) fn write(self, link: &CoreLink, writes: &mut Writes, row: &'static str) {
        writes.send_command(link, row, self.command());
    }
}

#[derive(Default)]
pub(crate) struct SpeechStop(RequestSlot);

impl SpeechStop {
    pub fn send(&mut self, link: &CoreLink) {
        self.0.send_command(link, CoreCommand::StopVoice);
    }

    pub fn poll(&mut self, link: &CoreLink) -> Option<Result<SpeechStatus, CoreError>> {
        Some(self.0.poll(link)?.outcome.map(|value| SpeechStatus::from(&value)))
    }
}

#[derive(Default)]
pub(crate) struct MuteRequest(RequestSlot);

impl MuteRequest {
    pub fn send(&mut self, link: &CoreLink, action: OutputMute) {
        self.0.send_command(link, action.command());
    }

    pub fn poll(&mut self, link: &CoreLink) -> Option<Result<VoiceRoute, CoreError>> {
        Some(self.0.poll(link)?.outcome.map(|value| VoiceRoute::from(&value)))
    }
}

pub(crate) struct SpeechStatus {
    pub active: bool,
    pub queued: u64,
    pub unread: Unread,
    /// Why the last message failed. None once a later one was read or the settings changed.
    pub last_error: Option<String>,
}

/// How many messages the core has not read aloud since its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Unread {
    /// Those that waited too long for their turn.
    pub expired: u64,
    /// Those that failed once their turn had come.
    pub failed: u64,
}

impl From<&Value> for SpeechStatus {
    fn from(status: &Value) -> Self {
        let count = |name: &str| status.get(name).and_then(Value::as_u64).unwrap_or(0);
        Self {
            active: status.get("active").and_then(Value::as_bool) == Some(true),
            queued: count("queued"),
            unread: Unread { expired: count("expired"), failed: count("errors") },
            last_error: status.get("last_error").and_then(Value::as_str).map(str::to_owned),
        }
    }
}

pub(crate) struct VoiceRoute {
    pub observation: Option<u128>,
    pub requested_muted: Option<bool>,
    pub phase: Option<RoutePhase>,
    pub managed: bool,
    pub covers_direct: bool,
}

impl From<&Value> for VoiceRoute {
    fn from(route: &Value) -> Self {
        Self {
            observation: route.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse().ok()),
            requested_muted: route.get("requested_muted").and_then(Value::as_bool),
            phase: route.get("phase").and_then(Value::as_str).and_then(RoutePhase::parse),
            managed: route.get("managed").and_then(Value::as_bool) == Some(true),
            covers_direct: route.get("covers_direct").and_then(Value::as_bool) == Some(true),
        }
    }
}

/// The state of the route's mute control, as the core names it (`phase` of
/// `/get/data/voice_route`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutePhase {
    Muted,
    Open,
    Confirming,
    Faulted,
    Unavailable,
    Closed,
}

impl RoutePhase {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "muted" => Self::Muted,
            "open" => Self::Open,
            "confirming" => Self::Confirming,
            "faulted" => Self::Faulted,
            "unavailable" => Self::Unavailable,
            "closed" => Self::Closed,
            _ => return None,
        })
    }
}
