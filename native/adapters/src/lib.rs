//! The external adapters of ASTAROT, in Rust: OSC and OSCQuery towards VRChat, the
//! OBS browser source page, the local WebSocket server (with TLS beyond this PC) and
//! the clipboard with automatic paste.
//!
//! The behaviour was ported from the Python backend's `src-python/models/osc/`, `obs/`,
//! `websocket/` and `clipboard/` (issue #283) with the same wire formats, ports, token
//! checks, limits and certificate rules, so that VRChat, OBS and other WebSocket clients
//! needed no new settings.
//!
//! Nothing in this crate logs text, translations, tokens, paths or file contents.
//! Log lines are fixed strings sent to the sink set with [`log::set_sink`].

pub mod anki;
pub mod clipboard;
pub mod log;
pub mod obs;
pub mod osc;
pub mod tls;
pub mod websocket;
