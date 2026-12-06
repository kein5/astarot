//! System tray icon and companion menu boundary.

/// Current tray visual/operational state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayState {
    #[default]
    AllOff,
    InUse {
        active_switches: usize,
    },
    Muted,
}

/// User actions emitted from the system tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    OpenMainWindow,
    OpenSettings,
    StopSpeech,
    ToggleMute,
    Quit,
}

/// What became of a [`TrayAction`] handed to `Platform::tray_action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayOutcome {
    /// The platform carried it out.
    Done,
    /// The application has to: the action is handed back.
    ForApp(TrayAction),
}

/// OS tray icon integration boundary.
pub trait TrayService: Send + Sync {
    fn is_available(&self) -> bool;
    fn set_state(&self, state: TrayState);
    fn set_tooltip(&self, tooltip: &str);
    fn set_visible(&self, visible: bool);
}
