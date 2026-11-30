//! Proxy conversation (#980, #1093): the talk AI listens to the people around the user in VRChat
//! and answers them on the user's behalf, through the user's own speech into the virtual
//! microphone, with no approval of each answer. The design and the decisions are in
//! `docs/voice-stack/talk-ai-proxy-conversation-2026-11-30.md` (PR #1560).
//!
//! Everything here is pure: no I/O, no clock and no service. The core feeds it what was heard,
//! when, and what the user did, and carries out what it returns.
//!
//! - [`trust`]: whether something heard may reach the proxy at all: recognition that heard no one
//!   (#1508, #1516) and the proxy's own answers coming back (#1561).
//! - [`machine`]: the session's states and what each thing that happens asks of it (#1562): when
//!   to answer, the user stepping in, mute, the limits and the circuit breaker.
//! - [`address`]: what a turn's words say: the user's name, a backchannel, a goodbye, an attempt to
//!   steer the proxy, a question after personal information.
//! - [`engine`]: [`engine::ProxyEngine`], the boundary to the service that decides each turn.
//! - [`prompt`]: what a text engine is told, in three tiers that never mix, and how its answer is
//!   read.
//! - [`safety`]: the checks on an answer before it is spoken, the notice, the deferral and the
//!   budget.

pub mod address;
pub mod engine;
pub mod machine;
pub mod prompt;
pub mod safety;
pub mod trust;

pub use engine::{Cancel, Cue, EngineError, Line, ProxyDecision, ProxyEngine, Role, Silence, TurnContext};
pub use machine::{Effect, Ending, Entry, Heard, Input, Machine, Outcome, Settings, State, Transcript};
