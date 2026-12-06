//! Stand-ins that the tests of more than one crate share. A crate tests its own code with the same
//! stand-ins the core's tests drive it with, rather than with copies of its own (the plan to raise
//! the Rust coverage, decision 2).
//!
//! - [`output`]: an output that records what it is given, and a device that breaks.
//! - [`capture`]: a microphone that gives a quiet tone at the pace of a device.
//! - [`transport`]: downloads served from memory.
//! - [`archive`]: zip archives of stored files, as the runtime setups unpack them.
//! - [`asr`] (`transcription` feature): recognition APIs and a speech.cpp Realtime server on 127.0.0.1.
//! - [`transcription_capture`] (`transcription` feature): microphones and speakers in memory for
//!   `astarot-transcription`.
//!
//! The stand-in workers are programs, not part of this library: `tests/fixture/` holds their
//! sources. A crate whose tests start one names the file as a `[[bin]]` of its own, because its
//! tests find only its own binaries (`CARGO_BIN_EXE_<name>`), and a `[[bin]]` builds against its
//! own package's dependencies (the voice-conversion crate's pipe contract, for one). Under
//! `tests/`, the programs stay out of the coverage of the crates that build them, as their own
//! test code does.

pub mod archive;
#[cfg(feature = "transcription")]
pub mod asr;
pub mod capture;
pub mod output;
#[cfg(feature = "transcription")]
pub mod transcription_capture;
pub mod transport;
