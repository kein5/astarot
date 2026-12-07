//! CPUI views and UI state for ASTAROT.
//!
//! Calls `astarot-core` directly in-process with typed configuration APIs rather than serializing
//! requests across a WebView IPC boundary.

pub mod bench;
pub mod dialogs;
pub mod hotkey_state;
pub mod realtime;
pub mod settings;

pub use dialogs::DialogPump;
pub use realtime::{MicDeviceOption, RealtimeController, RealtimePhase, RealtimeSnapshot};
pub use settings::{LayoutMetrics, SettingsApp, SettingsSnapshot};
