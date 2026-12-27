//! Audio device enumeration, identity, default following and voice routing.
//!
//! The Rust replacement for `src-python/models/audio_routing/`,
//! [`src-python/device_manager.py`], [`src-python/active_endpoint_tracker.py`] and
//! [`src-python/audio_device_identity.py`] (issue #280). Windows uses WASAPI and Linux
//! uses PipeWire, both through their native APIs. The crate never logs audio samples,
//! text or device payloads.
//!
//! [`src-python/device_manager.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/device_manager.py
//! [`src-python/active_endpoint_tracker.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/active_endpoint_tracker.py
//! [`src-python/audio_device_identity.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/audio_device_identity.py

// Callbacks and factories are spelled out where they are used.
#![allow(clippy::type_complexity)]
// Two rows of the code table with the same wire string make an arm of `Code::from_wire` unreachable.
#![deny(unreachable_patterns)]

pub mod app_capture;
pub mod code;
pub mod error;
pub mod graph;
pub mod graph_source;
pub mod identity;
pub mod managed_vc;
pub mod manager;
pub mod monitor;
pub mod mute_state;
pub mod naming;
pub mod platform;
#[cfg(all(target_os = "linux", feature = "pipewire"))]
pub mod pipewire;
pub mod process;
pub mod report;
pub mod router;
pub mod selection;
pub mod snapshot;
pub mod sync;
pub mod tracker;
pub mod virtual_mic;
pub mod voice_route;
pub mod volume;
#[cfg(windows)]
pub mod wasapi;
pub mod windows_route;

pub use code::{Code, Group};
pub use error::{Error, Kind, Result};
