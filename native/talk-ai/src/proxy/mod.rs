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

pub mod trust;
