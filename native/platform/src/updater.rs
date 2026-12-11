//! Application auto-update boundary.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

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
    /// `version` is out. `installable` is whether this copy can fetch and install it itself:
    /// when it cannot, the user gets it from its release notes' page.
    Available { version: String, notes_url: Option<String>, installable: bool },
    Unavailable { reason: String },
}

/// What an update can do for this copy of the app, by how it was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateMode {
    /// It looks for updates and can fetch one.
    Install,
    /// It looks for updates; the user downloads the new version.
    Manual,
    /// A package manager installed it and updates it (`deb`, `rpm` or `unknown`).
    PackageManager(String),
    /// It does not look for updates: a development build, or an install this app does not know.
    Disabled,
}

/// How far the fetch of an update has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateFetchProgress {
    /// The bytes received so far.
    pub received: u64,
    /// The size the server announced, when it announced one.
    pub total: Option<u64>,
}

/// Outcome of fetching an update and verifying its signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateFetchResult {
    /// The file of `version` was fetched and its signature holds. It is kept at `path`; nothing
    /// was run or replaced.
    Verified { version: String, path: PathBuf },
    /// There is nothing newer to fetch.
    UpToDate,
    /// What is out now is `version`, not the version that was asked for. Nothing was fetched:
    /// the user is offered `version` and chooses again. `installable` as in
    /// [`UpdateCheckResult::Available`].
    Changed { version: String, installable: bool },
    /// The fetch was stopped before it ended. Nothing is kept.
    Cancelled,
    /// It could not be fetched, or its signature does not hold. Nothing is kept. `reason` is a
    /// fixed name: never a URL or what a server said.
    Failed { reason: String },
}

/// Outcome of installing an update that a fetch verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateInstallResult {
    /// The new version is in place, or ready to take the app's place once the app has ended.
    /// The app restarts now: the restart finishes the install and starts the new version.
    Ready { version: String },
    /// It was not installed, and the running version stays as it is. `reason` is a fixed name.
    Failed { reason: String },
}

/// OS/package auto-update boundary.
pub trait UpdateService: Send + Sync {
    fn current_version(&self) -> &str;
    fn can_self_update(&self) -> bool;
    fn check_for_update(&self, channel: UpdateChannel) -> UpdateCheckResult;

    /// What an update can do for this copy of the app.
    fn mode(&self) -> UpdateMode {
        UpdateMode::Disabled
    }

    /// How this copy of the app was installed, as a fixed name: `windows_installer`,
    /// `windows_portable`, `appimage`, `appimage_read_only`, `linux_archive`, `package_manager`,
    /// `development` or `unsupported`. A screen says by it what the user does to update.
    fn install_kind(&self) -> &str {
        "unsupported"
    }

    /// Fetches the update of `channel` and verifies its signature, without running or replacing
    /// anything. Only `version`, the one the user was offered, is fetched: when the channel
    /// offers another one now, nothing is fetched and that one is told. `progress` is told as
    /// the bytes arrive, on the calling thread; `cancel`, set from another thread, stops the
    /// fetch. It blocks until it has ended: call it off the thread that draws.
    fn fetch_update(&self, _channel: UpdateChannel, _version: &str, _progress: &(dyn Fn(UpdateFetchProgress) + Sync), _cancel: &AtomicBool) -> UpdateFetchResult {
        UpdateFetchResult::Failed { reason: "update_unsupported".to_owned() }
    }

    /// Installs `version`, the update the last fetch verified, after checking its signature
    /// again. When it answers [`UpdateInstallResult::Ready`], the app restarts at once. It blocks
    /// until it has ended: call it off the thread that draws.
    fn install_update(&self, _version: &str) -> UpdateInstallResult {
        UpdateInstallResult::Failed { reason: "update_unsupported".to_owned() }
    }
}
