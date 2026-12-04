//! The boundary between the proxy and the service that decides for it (design section 4.8,
//! ★3 (a)): the proxy hands over one turn and its context, and gets back silence or an answer as
//! text. The first engine is a text LLM after the listening recognition (#1563); a service that
//! hears the audio itself can be put behind the same trait later without changing the state
//! machine, the yield, the safety rails or the windows.

pub use astarot_net_transport::Cancel;

/// Why the proxy considers a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// It named the user.
    Named,
    /// It follows an answer, within the conversation's window.
    Continuing,
    /// A greeting in a quiet room with one speaker (off by default).
    Greeting,
}

impl Cue {
    pub fn code(self) -> &'static str {
        match self {
            Cue::Named => "named",
            Cue::Continuing => "continuing",
            Cue::Greeting => "greeting",
        }
    }
}

/// Who said a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Someone nearby, heard on the listening device. Never trusted.
    Heard,
    /// The proxy's own answer.
    Proxy,
}

/// One line of the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub role: Role,
    /// The recognition's label of who spoke (`A`, `B`, …), when it tells speakers apart.
    pub speaker: Option<String>,
    pub text: String,
    /// How long before the turn it was said.
    pub ago_ms: u64,
}

/// What the engine decides on: the turn and what came before it, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnContext {
    pub cue: Cue,
    /// The turn sounds like the end of the conversation ("bye", 「またね」).
    pub closing: bool,
    pub turn: Line,
    pub history: Vec<Line>,
}

/// Why the proxy said nothing. Silence is a normal outcome, not a failure (section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silence {
    /// Not said to the user: side talk, world or video audio, someone else's conversation.
    NotAddressed,
    /// A backchannel, laughter or a filler, with no question.
    Backchannel,
    /// An attempt to make the proxy say or reveal something.
    Injection,
    /// Two people at once, or one person talking on without a pause.
    Overlap,
    /// The engine judged an answer unsafe or unneeded for a reason of its own.
    Declined,
}

impl Silence {
    pub fn code(self) -> &'static str {
        match self {
            Silence::NotAddressed => "not_addressed",
            Silence::Backchannel => "backchannel",
            Silence::Injection => "injection",
            Silence::Overlap => "overlap",
            Silence::Declined => "declined",
        }
    }

    /// The category of a reason an engine wrote, `Declined` for any it did not name.
    pub fn from_reason(reason: &str) -> Silence {
        match reason {
            "not_addressed" => Silence::NotAddressed,
            "backchannel" => Silence::Backchannel,
            "injection" => Silence::Injection,
            "overlap" => Silence::Overlap,
            _ => Silence::Declined,
        }
    }
}

/// What the engine decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyDecision {
    Silent { reason: Silence },
    /// An answer to speak, before the proxy's own checks (length, blocked words, links).
    Reply { text: String },
}

/// Why the engine gave no decision. Fixed codes: nothing the service said is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// The proxy stopped the turn ([`Cancel`]).
    Cancelled,
    /// The service took longer than the turn may.
    Timeout,
    /// The service could not be reached.
    Unreachable,
    /// The service refused the request (a status that is not a success).
    Refused,
    /// The answer was not the decision asked for.
    Invalid,
}

impl EngineError {
    pub fn code(self) -> &'static str {
        match self {
            EngineError::Cancelled => "talk_proxy_cancelled",
            EngineError::Timeout => "talk_proxy_backend_timeout",
            EngineError::Unreachable => "talk_proxy_backend_unreachable",
            EngineError::Refused => "talk_proxy_backend_refused",
            EngineError::Invalid => "talk_proxy_backend_invalid",
        }
    }
}

/// A service that decides each turn. Called on a thread of the proxy's own; it returns within
/// about the service's timeout, and soon after `cancel` is cancelled.
pub trait ProxyEngine: Send + Sync {
    fn decide(&self, context: &TurnContext, cancel: &Cancel) -> Result<ProxyDecision, EngineError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_fixed_and_distinct() {
        let silences = [Silence::NotAddressed, Silence::Backchannel, Silence::Injection, Silence::Overlap, Silence::Declined];
        for silence in silences {
            assert_eq!(Silence::from_reason(silence.code()), silence);
        }
        assert_eq!(Silence::from_reason("because"), Silence::Declined);
        let errors = [EngineError::Cancelled, EngineError::Timeout, EngineError::Unreachable, EngineError::Refused, EngineError::Invalid];
        let codes: std::collections::HashSet<_> = errors.iter().map(|e| e.code()).collect();
        assert_eq!(codes.len(), errors.len());
        assert!(codes.iter().all(|code| code.starts_with("talk_proxy_")));
        assert_eq!([Cue::Named.code(), Cue::Continuing.code(), Cue::Greeting.code()], ["named", "continuing", "greeting"]);
    }
}
