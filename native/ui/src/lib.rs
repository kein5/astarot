//! CPUI views and UI state for ASTAROT.
//!
//! Calls `astarot-core` directly in-process with typed configuration APIs rather than serializing
//! requests across a WebView IPC boundary.

pub mod bench;
pub mod settings;

pub use settings::{LayoutMetrics, SettingsApp, SettingsSnapshot};
