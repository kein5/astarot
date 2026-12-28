//! The talk AI's connection to a realtime conversation service (#388, ADR-018): the user's voice
//! and pictures go to the service, and its spoken answers come back, over a WebSocket. The app
//! runs no conversation model.
//!
//! - [`conversation`]: what the conversation is doing and what each thing that happens asks of
//!   it, whichever service it is with and without I/O: whose turn it is, where an answer the user
//!   cut into is cut, and that nothing goes before the settings were taken or after the stop. It
//!   hears the service as [`ProviderEvent`]s and asks of it [`ProviderCommand`]s.
//! - [`session`]: one conversation on a thread of its own, the right to stop it, and the loop
//!   every service shares: reading, sending and flushing the WebSocket, and stopping.
//! - [`openai`]: OpenAI Realtime's events, which OpenAI speaks and so does vLLM-Omni's
//!   `/v1/realtime` on the user's own machine, and their adapter.
//! - [`gemini`]: Gemini Live's messages and their adapter.
//! - [`connection`]: opening the WebSocket under the network policy, through the system proxy.
//! - [`proxy`]: proxy conversation (#980): the talk AI answering the people around the user on the
//!   user's behalf. Pure: what may be heard, and what the proxy does.
//!
//! The crate is independent of the application core. Diagnostics contain fixed codes and no
//! credentials or conversation data.

pub mod codex;
pub mod connection;
pub mod conversation;
pub mod gemini;
pub mod openai;
pub mod proxy;
pub mod session;

pub use connection::{Key, Network, OpenError, Service};
pub use conversation::{BYTES_PER_MS, Event, ProviderCommand, ProviderEvent, RATE, Status, TurnTaking};
pub use openai::{ImageDetail, Options, SessionSettings, Turns};
pub use session::{Closed, Failure, Talk, Update};
