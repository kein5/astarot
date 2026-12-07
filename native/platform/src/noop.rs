//! Safe minimal / no-op implementations for Phase 1 foundation and headless tests.

use std::sync::Mutex;

use crate::accessibility::AccessibilityService;
use crate::dialog::{DialogKey, DialogOutcome, DialogRequestError, DialogService, PickRequest};
use crate::hotkey::{HotkeyBinding, HotkeyError, HotkeyId, HotkeyService};
use crate::tray::{TrayService, TrayState};
use crate::updater::{UpdateChannel, UpdateCheckResult, UpdateService};

/// In-memory tray stub recording the last applied state for diagnostics and tests.
#[derive(Debug, Default)]
pub struct NoopTray {
    state: Mutex<(TrayState, String, bool)>,
}

impl NoopTray {
    pub fn snapshot(&self) -> (TrayState, String, bool) {
        self.state.lock().unwrap().clone()
    }
}

impl TrayService for NoopTray {
    fn is_available(&self) -> bool {
        false
    }

    fn set_state(&self, state: TrayState) {
        self.state.lock().unwrap().0 = state;
    }

    fn set_tooltip(&self, tooltip: &str) {
        self.state.lock().unwrap().1 = tooltip.to_string();
    }

    fn set_visible(&self, visible: bool) {
        self.state.lock().unwrap().2 = visible;
    }
}

/// No-op hotkey service returning [`HotkeyError::Unsupported`].
#[derive(Debug, Default)]
pub struct NoopHotkeys;

impl HotkeyService for NoopHotkeys {
    fn is_supported(&self) -> bool {
        false
    }

    fn register(&self, _binding: HotkeyBinding) -> Result<(), HotkeyError> {
        Err(HotkeyError::Unsupported)
    }

    fn unregister(&self, _id: &HotkeyId) -> Result<(), HotkeyError> {
        Err(HotkeyError::Unsupported)
    }

    fn unregister_all(&self) {}
}

/// No-op dialog service: no host shows pickers, so every request is refused at once.
#[derive(Debug, Default)]
pub struct NoopDialogs;

impl DialogService for NoopDialogs {
    fn is_available(&self) -> bool {
        false
    }

    fn request(&self, _key: DialogKey, _request: PickRequest) -> Result<(), DialogRequestError> {
        Err(DialogRequestError::Unavailable)
    }

    fn is_pending(&self, _key: &DialogKey) -> bool {
        false
    }

    fn take_outcome(&self, _key: &DialogKey) -> Option<DialogOutcome> {
        None
    }

    fn next_request(&self, _window: &str) -> Option<(DialogKey, PickRequest)> {
        None
    }

    fn finish(&self, _key: &DialogKey, _outcome: DialogOutcome) {}
}

/// No-op updater reporting updates unavailable until packaging/updater integration lands.
#[derive(Debug, Clone)]
pub struct NoopUpdater {
    version: String,
}

impl NoopUpdater {
    pub fn new(version: impl Into<String>) -> Self {
        Self {
            version: version.into(),
        }
    }
}

impl UpdateService for NoopUpdater {
    fn current_version(&self) -> &str {
        &self.version
    }

    fn can_self_update(&self) -> bool {
        false
    }

    fn check_for_update(&self, _channel: UpdateChannel) -> UpdateCheckResult {
        UpdateCheckResult::Unavailable {
            reason: "updater is not wired in CPUI Phase 1 foundation".to_string(),
        }
    }
}

/// Deterministic accessibility preference for tests.
#[derive(Debug, Clone, Copy)]
pub struct StaticAccessibility {
    reduced_motion: bool,
}

impl StaticAccessibility {
    pub const fn new(reduced_motion: bool) -> Self {
        Self { reduced_motion }
    }
}

impl AccessibilityService for StaticAccessibility {
    fn prefers_reduced_motion(&self) -> bool {
        self.reduced_motion
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_tray_records_state_transitions() {
        let tray = NoopTray::default();
        tray.set_state(TrayState::InUse { active_switches: 2 });
        tray.set_tooltip("ASTAROT (2 on)");
        tray.set_visible(true);
        assert_eq!(
            tray.snapshot(),
            (TrayState::InUse { active_switches: 2 }, "ASTAROT (2 on)".into(), true)
        );
    }

    #[test]
    fn noop_dialogs_refuse_every_request_without_waiting() {
        use crate::dialog::PickKind;
        let dialogs = NoopDialogs;
        let key = DialogKey::new("folder");
        assert!(!dialogs.is_available());
        assert_eq!(
            dialogs.request(key.clone(), PickRequest::new(PickKind::Folder)),
            Err(DialogRequestError::Unavailable)
        );
        assert!(!dialogs.is_pending(&key));
        assert_eq!(dialogs.take_outcome(&key), None);
    }

    #[test]
    fn noop_hotkeys_and_updater_report_unavailable() {
        let hk = NoopHotkeys;
        let res = hk.register(HotkeyBinding {
            id: HotkeyId("mute".into()),
            accelerator: "Ctrl+Shift+M".into(),
        });
        assert_eq!(res, Err(HotkeyError::Unsupported));

        let updater = NoopUpdater::new("0.8.0");
        assert!(matches!(
            updater.check_for_update(UpdateChannel::Stable),
            UpdateCheckResult::Unavailable { .. }
        ));
    }
}
