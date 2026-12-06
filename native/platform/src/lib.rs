//! OS integration boundaries for the CPUI ASTAROT desktop application.
//!
//! Each OS-specific capability (system tray, global hotkeys, native dialogs, automatic updates,
//! accessibility preferences, and the window work of a custom title bar) is defined behind a trait so UI code stays testable and
//! platform-agnostic. Phase 1 provides the trait boundaries, safe no-op implementations, and a
//! minimal OS reduced-motion probe.

pub mod accessibility;
pub mod dialog;
pub mod hotkey;
pub mod noop;
pub mod tray;
pub mod updater;
pub mod window_chrome;

use std::sync::Arc;

pub use accessibility::{AccessibilityService, OsAccessibility};
pub use dialog::{DialogKind, DialogService, FileFilter};
pub use hotkey::{HotkeyBinding, HotkeyError, HotkeyId, HotkeyService};
pub use noop::{NoopDialogs, NoopHotkeys, NoopTray, NoopUpdater, StaticAccessibility};
pub use tray::{TrayAction, TrayService, TrayState};
pub use updater::{UpdateChannel, UpdateCheckResult, UpdateService};
pub use window_chrome::{
    ChromeButton, ChromeInput, ChromeMetrics, ChromeWaker, NoopWindowChrome, WindowChrome,
};

/// Aggregated handle to OS platform services injected into the CPUI application layer.
#[derive(Clone)]
pub struct Platform {
    pub tray: Arc<dyn TrayService>,
    pub hotkeys: Arc<dyn HotkeyService>,
    pub dialogs: Arc<dyn DialogService>,
    pub updater: Arc<dyn UpdateService>,
    pub accessibility: Arc<dyn AccessibilityService>,
    /// Window work for a title bar the app draws itself; a no-op until the host sets one.
    pub chrome: Arc<dyn WindowChrome>,
}

impl Platform {
    /// Creates a minimal platform bundle using OS-aware accessibility detection and safe no-op
    /// implementations for tray, hotkeys, dialogs, and updates (Phase 1 foundation).
    pub fn detect(current_version: impl Into<String>) -> Self {
        Self {
            tray: Arc::new(NoopTray::default()),
            hotkeys: Arc::new(NoopHotkeys),
            dialogs: Arc::new(NoopDialogs),
            updater: Arc::new(NoopUpdater::new(current_version)),
            accessibility: Arc::new(OsAccessibility),
            chrome: Arc::new(NoopWindowChrome),
        }
    }

    /// Creates a fully deterministic no-op platform bundle for headless and unit tests.
    pub fn noop(current_version: impl Into<String>, reduced_motion: bool) -> Self {
        Self {
            tray: Arc::new(NoopTray::default()),
            hotkeys: Arc::new(NoopHotkeys),
            dialogs: Arc::new(NoopDialogs),
            updater: Arc::new(NoopUpdater::new(current_version)),
            accessibility: Arc::new(StaticAccessibility::new(reduced_motion)),
            chrome: Arc::new(NoopWindowChrome),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_platform_respects_reduced_motion_and_version() {
        let platform = Platform::noop("0.8.0-cpui", true);
        assert!(platform.accessibility.prefers_reduced_motion());
        assert_eq!(platform.updater.current_version(), "0.8.0-cpui");
        assert!(!platform.tray.is_available());
        assert!(!platform.hotkeys.is_supported());
        assert!(!platform.updater.can_self_update());
    }
}
