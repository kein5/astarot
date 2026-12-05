//! Global hotkey registration boundary.

/// Stable identifier for a registered global hotkey.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HotkeyId(pub String);

/// Key chord specification (e.g. `"Ctrl+Shift+M"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub id: HotkeyId,
    pub accelerator: String,
}

/// Errors returned when registering or updating a global hotkey.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    Unsupported,
    InvalidAccelerator(String),
    AlreadyRegistered(String),
    BackendFailure(String),
}

impl std::fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("global hotkeys are not available on this platform"),
            Self::InvalidAccelerator(acc) => write!(f, "invalid hotkey accelerator: {acc}"),
            Self::AlreadyRegistered(acc) => write!(f, "hotkey already registered: {acc}"),
            Self::BackendFailure(msg) => write!(f, "hotkey backend error: {msg}"),
        }
    }
}

impl std::error::Error for HotkeyError {}

/// OS global shortcut registration boundary (Win32 `RegisterHotKey` / XDG GlobalShortcuts portal).
pub trait HotkeyService: Send + Sync {
    fn is_supported(&self) -> bool;
    fn register(&self, binding: HotkeyBinding) -> Result<(), HotkeyError>;
    fn unregister(&self, id: &HotkeyId) -> Result<(), HotkeyError>;
    fn unregister_all(&self);
}
