//! The talk AI's connection to a realtime conversation service (#388, ADR-018): the user's voice
//! and pictures go to the service, and its spoken answers come back, over the OpenAI Realtime
//! events on a WebSocket. OpenAI speaks them, and so does vLLM-Omni's `/v1/realtime` on the
//! user's own machine. The app runs no conversation model.
//!
//! - [`conversation`]: what the conversation is doing and what each thing that happens asks of
//!   it, whichever service it is with and without I/O: whose turn it is, where an answer the user
//!   cut into is cut, and that nothing goes before the settings were taken or after the stop. It
//!   hears the service as [`ProviderEvent`]s and asks of it [`ProviderCommand`]s.
//! - [`protocol`]: OpenAI Realtime's events, as plain values, and [`protocol::OpenAi`], which reads
//!   and writes them as the conversation's.
//! - [`connection`]: opening the WebSocket under the network policy, through the system proxy.
//! - [`talk`]: one conversation on a thread of its own, and the right to stop it.
//!
//! Gemini Live uses its own protocol. The crate is independent of the application core.
//! Diagnostics contain fixed codes and no credentials or conversation data.

pub mod connection;
pub mod gemini;
pub mod conversation;
pub mod protocol;
pub mod talk;

pub use connection::{Key, Network, OpenError, Service};
pub use conversation::{Event, ProviderCommand, ProviderEvent, Status, TurnTaking};
pub use protocol::{SessionSettings, Turns};
pub use talk::{Closed, Failure, Options, Talk, Update};
