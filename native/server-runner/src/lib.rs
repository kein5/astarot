//! What the server processes the app owns share (#1478): the speech.cpp servers of
//! `astarot-speech-server` and llama.cpp's server of a translation LLM in `astarot-llama-server`.
//!
//! - [`http`]: the bounded client for the numeric loopback address that the servers are asked with.
//! - [`command`] and [`Environment`]: how a server, or one of its listings, is started.
//! - [`State`]: the states a server goes through.
//! - [`devices`]: the device names a setting may give, the devices that cannot compute, and the
//!   GPU "auto" and "gpu" mean, so that every server takes the same GPU.
//!
//! Nothing in this crate logs or returns what a server prints or a body it answers with.

pub mod devices;
pub mod http;
mod start;
mod state;

pub use start::{command, Environment};
pub use state::State;
