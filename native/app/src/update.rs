//! Checks whether a newer version of the app is out.
//!
//! The same rules as the Tauri shell's updater (`src-tauri/src/app_update.rs`, issue #330):
//!
//! - Only copies the user installed themselves from the official downloads look for updates:
//!   the Windows installer and ZIP, the Linux AppImage and tar.gz. A deb or rpm install, marked
//!   by the `package-manager` file beside the binary, never checks: its package manager owns the
//!   files. A development build never checks either.
//! - The stable channel reads the `latest.json` of the latest stable release; the beta channel,
//!   which a `-beta` version is on until the user chooses, reads the newest release of either
//!   kind. Both come from the project's update address, which forwards to the release's file on
//!   GitHub. Nothing else is followed: every redirect is checked against a fixed list of hosts.
//!
//! This module only finds out and tells. It downloads no installer and changes nothing on disk:
//! applying an update is a step of its own. The Microsoft Store package is not handled.
//!
//! Nothing here sees the user's text or voice. A failure is told by the step that failed, never
//! by a URL or the server's words.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use astarot_core::controller::updates::{SoftwareUpdates, UpdateOutcome, no_update};
use astarot_ops::downloads::transport::open_public;
use astarot_platform::{UpdateChannel, UpdateCheckResult, UpdateService};
use serde_json::{Value, json};

/// The stable channel's `latest.json`: the project's update address, which forwards to the
/// latest stable release.
pub const STABLE_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/latest.json";
/// The beta channel's `latest.json`: the newest release, beta or stable (#466).
pub const BETA_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/beta/latest.json";
/// The hosts a check may be forwarded through: the update address; GitHub's release download
/// and the host GitHub serves a release's file from (the stable channel); and the host GitHub
/// serves a branch's file from (the beta channel's `latest.json` is on the branch
/// `updater-channels`, #466).
pub const MANIFEST_HOSTS: [&str; 4] = [
    "vrct-vox-updates.kei9d09.workers.dev",
    "github.com",
    "release-assets.githubusercontent.com",
    "raw.githubusercontent.com",
];
/// Where the notes of a version are: its release page.
const RELEASE_PAGE: &str = "https://github.com/kein5/astarot/releases/tag/v";
/// A `latest.json` is a few hundred bytes. More than this is not one.
const LARGEST_MANIFEST: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

/// How this copy of the app was installed, which decides what an update can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// A debug build: never checks.
    Development,
    /// Installed by the Windows installer (`uninstall.exe` beside the binary).
    WindowsInstaller,
    /// Extracted from the Windows ZIP.
    WindowsPortable,
    /// A writable AppImage.
    AppImage,
    /// An AppImage in a place the user cannot write.
    AppImageReadOnly,
    /// Extracted from the tar.gz.
    LinuxArchive,
    /// Installed by a package manager (deb, rpm).
    PackageManager(String),
    Unsupported,
}

/// What an update can do for an [`InstallKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode {
    /// Checks, and the app can replace itself.
    Install,
    /// Checks; the user downloads the new version.
    Manual,
    /// No check: the package manager updates.
    PackageManager,
    /// No check.
    Disabled,
}

impl InstallKind {
    pub fn mode(&self) -> UpdateMode {
        match self {
            Self::WindowsInstaller | Self::AppImage => UpdateMode::Install,
            Self::WindowsPortable | Self::LinuxArchive | Self::AppImageReadOnly => UpdateMode::Manual,
            Self::PackageManager(_) => UpdateMode::PackageManager,
            Self::Development | Self::Unsupported => UpdateMode::Disabled,
        }
    }

    pub fn checks(&self) -> bool {
        matches!(self.mode(), UpdateMode::Install | UpdateMode::Manual)
    }

    /// The `platforms` key of `latest.json` this copy reads, when it checks at all.
    pub fn target(&self) -> Option<&'static str> {
        if !self.checks() {
            return None;
        }
        match self {
            Self::WindowsInstaller | Self::WindowsPortable => Some("windows-x86_64"),
            Self::AppImage | Self::AppImageReadOnly | Self::LinuxArchive => Some("linux-x86_64"),
            _ => None,
        }
    }

    /// Why this copy does not check, as a fixed name. `None` when it checks.
    fn no_check_reason(&self) -> Option<&'static str> {
        match self.mode() {
            UpdateMode::Install | UpdateMode::Manual => None,
            UpdateMode::PackageManager => Some("package_manager"),
            UpdateMode::Disabled if *self == Self::Development => Some("development_build"),
            UpdateMode::Disabled => Some("unsupported_install"),
        }
    }
}

/// Decides the install kind from the running binary and, on Linux, `$APPIMAGE`.
pub fn detect_install(executable: &Path, appimage: Option<&Path>, debug: bool) -> InstallKind {
    if debug {
        return InstallKind::Development;
    }
    let Some(directory) = executable.parent() else {
        return InstallKind::Unsupported;
    };
    if cfg!(windows) {
        if directory.join("uninstall.exe").is_file() {
            return InstallKind::WindowsInstaller;
        }
        return InstallKind::WindowsPortable;
    }
    if cfg!(target_os = "linux") {
        if let Ok(kind) = std::fs::read_to_string(directory.join("package-manager")) {
            let kind = kind.trim();
            let kind = if matches!(kind, "deb" | "rpm") { kind } else { "unknown" };
            return InstallKind::PackageManager(kind.to_owned());
        }
        if let Some(appimage) = appimage.filter(|path| path.is_file()) {
            let writable = appimage.parent().is_some_and(directory_is_writable);
            return if writable { InstallKind::AppImage } else { InstallKind::AppImageReadOnly };
        }
        return InstallKind::LinuxArchive;
    }
    InstallKind::Unsupported
}

fn directory_is_writable(directory: &Path) -> bool {
    let probe = directory.join(format!(".astarot-update-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// The channel of the running build: a `-beta.N` version is on the beta channel. It is also the
/// update channel until the user chooses one (#466).
pub fn channel_of(version: &semver::Version) -> &'static str {
    if version.pre.is_empty() { "stable" } else { "beta" }
}

/// The update channel: the one named (`SELECTED_RELEASE_CHANNEL`), or the build's when none or
/// an unknown one is named.
pub fn update_channel(named: Option<&str>, version: &semver::Version) -> &'static str {
    match named {
        Some("beta") => "beta",
        Some("stable") => "stable",
        _ => channel_of(version),
    }
}

/// The `latest.json` address of a channel.
pub fn manifest_url(channel: &str) -> &'static str {
    if channel == "beta" { BETA_MANIFEST } else { STABLE_MANIFEST }
}

/// Why a check found out nothing, as a fixed name for the log and the screen's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckError {
    /// The address could not be reached or the answer could not be read.
    Network,
    /// The answer was forwarded to a host outside [`MANIFEST_HOSTS`].
    Forwarded,
    /// The answer is not a `latest.json`.
    Manifest,
    /// The manifest has no entry for this platform.
    NoPlatform,
}

impl CheckError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Network => "update_check_network",
            Self::Forwarded => "update_check_forwarded",
            Self::Manifest => "update_check_manifest",
            Self::NoPlatform => "update_check_no_platform",
        }
    }
}

/// The version a manifest announces for `target`, when it is newer than `current`.
///
/// A manifest that announces the running version or an older one means "up to date": a beta
/// tester on a build newer than the latest stable release is never offered that older release.
pub fn newer_version(manifest: &[u8], target: &str, current: &semver::Version) -> Result<Option<semver::Version>, CheckError> {
    let manifest: Value = serde_json::from_slice(manifest).map_err(|_| CheckError::Manifest)?;
    let announced = manifest.get("version").and_then(Value::as_str).ok_or(CheckError::Manifest)?;
    let announced = semver::Version::parse(announced.strip_prefix('v').unwrap_or(announced)).map_err(|_| CheckError::Manifest)?;
    let platform = manifest.get("platforms").and_then(|platforms| platforms.get(target)).ok_or(CheckError::NoPlatform)?;
    // An entry the updater could not use (no file, no signature) is no offer.
    let usable = ["url", "signature"].iter().all(|key| platform.get(key).and_then(Value::as_str).is_some_and(|text| !text.is_empty()));
    if !usable {
        return Err(CheckError::NoPlatform);
    }
    Ok((announced > *current).then_some(announced))
}

/// Fetches the bytes of a `latest.json`.
pub type FetchManifest = Arc<dyn Fn(&str) -> Result<Vec<u8>, CheckError> + Send + Sync>;

/// Fetches over HTTPS from the fixed hosts, following only redirects to them.
fn fetch_over_https(url: &str) -> Result<Vec<u8>, CheckError> {
    use astarot_ops::downloads::Error;
    let body = open_public(url, TIMEOUT, &MANIFEST_HOSTS).map_err(|error| match error {
        Error::Code("download_url_rejected") => CheckError::Forwarded,
        _ => CheckError::Network,
    })?;
    let mut bytes = Vec::new();
    body.take(LARGEST_MANIFEST as u64 + 1).read_to_end(&mut bytes).map_err(|_| CheckError::Network)?;
    if bytes.len() > LARGEST_MANIFEST {
        return Err(CheckError::Manifest);
    }
    Ok(bytes)
}

/// The app's update check, for the screen ([`UpdateService`]). It also speaks the core's update
/// boundary ([`SoftwareUpdates`]), so that the same check can answer the core's start-up check
/// once a screen shows that answer; until then the host does not hand it to the core.
pub struct AppUpdater {
    version: String,
    install: InstallKind,
    fetch: FetchManifest,
}

impl AppUpdater {
    /// The updater of this process: its version, how it was installed, and the network.
    pub fn for_this_process(version: &str) -> Self {
        let install = match std::env::current_exe() {
            Ok(executable) => detect_install(
                &executable,
                std::env::var_os("APPIMAGE").as_deref().map(Path::new),
                cfg!(debug_assertions),
            ),
            Err(_) => InstallKind::Unsupported,
        };
        Self::new(version, install, Arc::new(fetch_over_https))
    }

    pub fn new(version: &str, install: InstallKind, fetch: FetchManifest) -> Self {
        Self { version: version.to_owned(), install, fetch }
    }

    pub fn install_kind(&self) -> &InstallKind {
        &self.install
    }

    /// Looks for a version newer than the running one on `channel` ("stable" or "beta"; anything
    /// else means the running build's channel).
    pub fn check(&self, channel: Option<&str>) -> UpdateCheckResult {
        let unavailable = |reason: &str| UpdateCheckResult::Unavailable { reason: reason.to_owned() };
        if let Some(reason) = self.install.no_check_reason() {
            return unavailable(reason);
        }
        let Some(target) = self.install.target() else {
            return unavailable("unsupported_install");
        };
        let Ok(current) = semver::Version::parse(&self.version) else {
            return unavailable("unreadable_version");
        };
        let channel = update_channel(channel, &current);
        // The beta channel falls back to the stable address when its own cannot be read, as the
        // Tauri shell does: a beta tester still learns of the next stable release.
        let manifest = (self.fetch)(manifest_url(channel)).or_else(|error| {
            if channel == "beta" { (self.fetch)(STABLE_MANIFEST) } else { Err(error) }
        });
        let found = manifest.and_then(|manifest| newer_version(&manifest, target, &current));
        match found {
            Ok(Some(version)) => {
                UpdateCheckResult::Available { notes_url: Some(format!("{RELEASE_PAGE}{version}")), version: version.to_string() }
            }
            Ok(None) => UpdateCheckResult::UpToDate,
            Err(error) => unavailable(error.code()),
        }
    }
}

impl UpdateService for AppUpdater {
    fn current_version(&self) -> &str {
        &self.version
    }

    /// Applying an update is not part of this app yet: it tells, and the user downloads.
    fn can_self_update(&self) -> bool {
        false
    }

    fn check_for_update(&self, channel: UpdateChannel) -> UpdateCheckResult {
        self.check(Some(match channel {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Beta => "beta",
        }))
    }
}

impl SoftwareUpdates for AppUpdater {
    fn check(&self, channel: &str) -> Value {
        match AppUpdater::check(self, Some(channel)) {
            UpdateCheckResult::Available { version, .. } => json!({ "is_update_available": true, "new_version": version }),
            UpdateCheckResult::UpToDate | UpdateCheckResult::Unavailable { .. } => no_update(),
        }
    }

    /// The list of releases to move to belongs to applying an update: none is offered yet.
    fn releases(&self, _channel: &str) -> Vec<Value> {
        Vec::new()
    }

    /// Nothing is downloaded or started: the answer is the one for an installer that could not
    /// be fetched, and the app stays as it is.
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> UpdateOutcome {
        UpdateOutcome::DownloadFailed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn version(text: &str) -> semver::Version {
        semver::Version::parse(text).unwrap()
    }

    fn manifest(announced: &str) -> Vec<u8> {
        json!({
            "version": announced,
            "pub_date": "2026-12-01T00:00:00Z",
            "platforms": {
                "windows-x86_64": { "signature": "c2lnbmF0dXJl", "url": "https://github.com/kein5/astarot/releases/download/v9/ASTAROT-setup.exe" },
                "linux-x86_64": { "signature": "c2lnbmF0dXJl", "url": "https://github.com/kein5/astarot/releases/download/v9/ASTAROT.AppImage" },
            },
        })
        .to_string()
        .into_bytes()
    }

    /// An updater whose network is `answer`, and the addresses it asked.
    fn updater(current: &str, install: InstallKind, answer: Result<Vec<u8>, CheckError>) -> (AppUpdater, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&asked);
        let fetch: FetchManifest = Arc::new(move |url| {
            record.lock().unwrap().push(url.to_owned());
            answer.clone()
        });
        (AppUpdater::new(current, install, fetch), asked)
    }

    #[test]
    fn a_newer_version_is_offered_with_its_release_page() {
        let (updater, asked) = updater("0.8.0", InstallKind::WindowsInstaller, Ok(manifest("0.9.0")));
        assert_eq!(
            updater.check(Some("stable")),
            UpdateCheckResult::Available {
                version: "0.9.0".into(),
                notes_url: Some("https://github.com/kein5/astarot/releases/tag/v0.9.0".into()),
            }
        );
        assert_eq!(*asked.lock().unwrap(), [STABLE_MANIFEST]);
        assert_eq!(
            SoftwareUpdates::check(&updater, "stable"),
            json!({ "is_update_available": true, "new_version": "0.9.0" })
        );
    }

    #[test]
    fn the_same_or_an_older_version_means_up_to_date() {
        for announced in ["0.8.0", "0.7.9", "v0.8.0"] {
            let (updater, _) = updater("0.8.0", InstallKind::LinuxArchive, Ok(manifest(announced)));
            assert_eq!(updater.check(Some("stable")), UpdateCheckResult::UpToDate, "{announced}");
        }
        // A beta newer than the latest stable release is not offered that release.
        let (updater, _) = updater("0.9.0-beta.2", InstallKind::AppImage, Ok(manifest("0.8.0")));
        assert_eq!(updater.check(Some("stable")), UpdateCheckResult::UpToDate);
        assert_eq!(SoftwareUpdates::check(&updater, "stable"), no_update());
    }

    #[test]
    fn the_channel_named_is_asked_and_otherwise_the_builds_own() {
        assert_eq!(channel_of(&version("0.8.0")), "stable");
        assert_eq!(channel_of(&version("0.9.0-beta.1")), "beta");
        assert_eq!(update_channel(Some("beta"), &version("0.8.0")), "beta");
        assert_eq!(update_channel(Some("stable"), &version("0.9.0-beta.1")), "stable");
        assert_eq!(update_channel(Some("nightly"), &version("0.9.0-beta.1")), "beta");
        assert_eq!(update_channel(None, &version("0.8.0")), "stable");

        let (on_beta, asked) = updater("0.9.0-beta.1", InstallKind::WindowsPortable, Ok(manifest("0.9.0-beta.2")));
        assert!(matches!(on_beta.check(None), UpdateCheckResult::Available { .. }));
        assert!(matches!(on_beta.check_for_update(UpdateChannel::Stable), UpdateCheckResult::Available { .. }));
        assert_eq!(*asked.lock().unwrap(), [BETA_MANIFEST, STABLE_MANIFEST]);
    }

    #[test]
    fn the_beta_channel_reads_the_stable_address_when_its_own_cannot_be_read() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&asked);
        let fetch: FetchManifest = Arc::new(move |url| {
            record.lock().unwrap().push(url.to_owned());
            if url == BETA_MANIFEST { Err(CheckError::Network) } else { Ok(manifest("0.8.0")) }
        });
        let updater = AppUpdater::new("0.8.0-beta.1", InstallKind::WindowsInstaller, fetch);
        assert_eq!(
            updater.check(None),
            UpdateCheckResult::Available {
                version: "0.8.0".into(),
                notes_url: Some("https://github.com/kein5/astarot/releases/tag/v0.8.0".into()),
            }
        );
        assert_eq!(*asked.lock().unwrap(), [BETA_MANIFEST, STABLE_MANIFEST]);

        // The stable release it falls back to is still never an older one.
        let fetch: FetchManifest =
            Arc::new(|url| if url == BETA_MANIFEST { Err(CheckError::Forwarded) } else { Ok(manifest("0.7.0")) });
        let updater = AppUpdater::new("0.8.0-beta.1", InstallKind::WindowsInstaller, fetch);
        assert_eq!(updater.check(None), UpdateCheckResult::UpToDate);

        // The stable channel has nothing to fall back to, and both failing is told as the last.
        let (stable, asked) = updater_asked("0.8.0", Err(CheckError::Network));
        assert_eq!(stable.check(Some("stable")), UpdateCheckResult::Unavailable { reason: "update_check_network".into() });
        assert_eq!(*asked.lock().unwrap(), [STABLE_MANIFEST]);
        let (beta, asked) = updater_asked("0.8.0-beta.1", Err(CheckError::Network));
        assert_eq!(beta.check(None), UpdateCheckResult::Unavailable { reason: "update_check_network".into() });
        assert_eq!(*asked.lock().unwrap(), [BETA_MANIFEST, STABLE_MANIFEST]);
    }

    fn updater_asked(current: &str, answer: Result<Vec<u8>, CheckError>) -> (AppUpdater, Arc<Mutex<Vec<String>>>) {
        updater(current, InstallKind::WindowsInstaller, answer)
    }

    #[test]
    fn copies_that_do_not_update_themselves_never_reach_the_network() {
        for (install, reason) in [
            (InstallKind::Development, "development_build"),
            (InstallKind::PackageManager("deb".into()), "package_manager"),
            (InstallKind::Unsupported, "unsupported_install"),
        ] {
            let (updater, asked) = updater("0.8.0", install, Ok(manifest("9.9.9")));
            assert_eq!(updater.check(Some("stable")), UpdateCheckResult::Unavailable { reason: reason.into() });
            assert!(asked.lock().unwrap().is_empty(), "{reason}: nothing was asked");
            assert_eq!(SoftwareUpdates::check(&updater, "stable"), no_update());
        }
    }

    #[test]
    fn a_failed_check_is_told_by_its_step_and_offers_nothing() {
        for (answer, code) in [
            (Err(CheckError::Network), "update_check_network"),
            (Err(CheckError::Forwarded), "update_check_forwarded"),
            (Ok(b"<html>not json</html>".to_vec()), "update_check_manifest"),
            (Ok(json!({ "version": "one", "platforms": {} }).to_string().into_bytes()), "update_check_manifest"),
            (Ok(json!({ "version": "9.0.0", "platforms": {} }).to_string().into_bytes()), "update_check_no_platform"),
            (
                Ok(json!({ "version": "9.0.0", "platforms": { "windows-x86_64": { "url": "https://github.com/x", "signature": "" } } })
                    .to_string()
                    .into_bytes()),
                "update_check_no_platform",
            ),
        ] {
            let (updater, _) = updater("0.8.0", InstallKind::WindowsInstaller, answer);
            assert_eq!(updater.check(Some("stable")), UpdateCheckResult::Unavailable { reason: code.into() });
        }
    }

    #[test]
    fn nothing_is_installed_and_no_release_is_listed_yet() {
        let (updater, asked) = updater("0.8.0", InstallKind::WindowsInstaller, Ok(manifest("0.9.0")));
        assert!(!updater.can_self_update());
        assert_eq!(updater.current_version(), "0.8.0");
        assert!(updater.releases("stable").is_empty());
        assert_eq!(updater.install(None, "stable"), UpdateOutcome::DownloadFailed);
        assert!(asked.lock().unwrap().is_empty(), "neither reaches the network");
    }

    #[test]
    fn the_install_kind_follows_what_is_beside_the_binary() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("astarot-app");
        assert_eq!(detect_install(&exe, None, true), InstallKind::Development);
        assert_eq!(detect_install(Path::new(""), None, false), InstallKind::Unsupported);

        if cfg!(windows) {
            assert_eq!(detect_install(&exe, None, false), InstallKind::WindowsPortable);
            std::fs::write(dir.path().join("uninstall.exe"), b"").unwrap();
            assert_eq!(detect_install(&exe, None, false), InstallKind::WindowsInstaller);
        } else if cfg!(target_os = "linux") {
            assert_eq!(detect_install(&exe, None, false), InstallKind::LinuxArchive);
            let appimage = dir.path().join("ASTAROT.AppImage");
            std::fs::write(&appimage, b"").unwrap();
            assert_eq!(detect_install(&exe, Some(&appimage), false), InstallKind::AppImage);
            // An AppImage named by the variable that is not there is not one.
            assert_eq!(detect_install(&exe, Some(&dir.path().join("gone.AppImage")), false), InstallKind::LinuxArchive);
            std::fs::write(dir.path().join("package-manager"), b"deb\n").unwrap();
            assert_eq!(detect_install(&exe, Some(&appimage), false), InstallKind::PackageManager("deb".into()));
            std::fs::write(dir.path().join("package-manager"), b"something").unwrap();
            assert_eq!(detect_install(&exe, None, false), InstallKind::PackageManager("unknown".into()));
        }
    }

    #[test]
    fn each_install_kind_reads_its_platform_or_none() {
        assert_eq!(InstallKind::WindowsInstaller.target(), Some("windows-x86_64"));
        assert_eq!(InstallKind::WindowsPortable.target(), Some("windows-x86_64"));
        assert_eq!(InstallKind::AppImageReadOnly.target(), Some("linux-x86_64"));
        assert_eq!(InstallKind::LinuxArchive.mode(), UpdateMode::Manual);
        assert_eq!(InstallKind::AppImage.mode(), UpdateMode::Install);
        assert_eq!(InstallKind::PackageManager("rpm".into()).target(), None);
        assert_eq!(InstallKind::Development.target(), None);
    }

    /// Reaches the project's update address: run by hand (`cargo test -- --ignored`).
    #[test]
    #[ignore = "reaches the network"]
    fn the_published_manifests_are_read_through_their_redirects() {
        for url in [STABLE_MANIFEST, BETA_MANIFEST] {
            let manifest = fetch_over_https(url).expect("the manifest is fetched");
            for target in ["windows-x86_64", "linux-x86_64"] {
                let newer = newer_version(&manifest, target, &version("0.0.1")).expect("a manifest with this platform");
                assert!(newer.is_some(), "{url} {target}: some release is newer than 0.0.1");
            }
        }
    }

    #[test]
    fn the_addresses_stay_on_the_hosts_a_check_may_be_forwarded_through() {
        for url in [STABLE_MANIFEST, BETA_MANIFEST] {
            assert!(astarot_ops::downloads::transport::validate_url(url, &MANIFEST_HOSTS).is_ok(), "{url}");
        }
        assert!(astarot_ops::downloads::transport::validate_url("https://example.com/latest.json", &MANIFEST_HOSTS).is_err());
    }
}
