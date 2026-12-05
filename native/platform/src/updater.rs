//! Application auto-update boundary.

/// Release channel selected by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

/// Outcome of an update check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate,
    Available { version: String, notes_url: Option<String> },
    Unavailable { reason: String },
}

/// OS/package auto-update boundary.
pub trait UpdateService: Send + Sync {
    fn current_version(&self) -> &str;
    fn can_self_update(&self) -> bool;
    fn check_for_update(&self, channel: UpdateChannel) -> UpdateCheckResult;
}
