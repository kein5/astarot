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
//! - Both requests go through the system's proxy where one is set (the environment variables,
//!   or else the Windows Internet Settings), as the user's browser does.
//!
//! It finds out, tells, and, when asked, fetches the new version's file and verifies its
//! signature ([`fetch_and_verify`]):
//!
//! - The file comes from the project's own release downloads on GitHub, and from nowhere else.
//! - It is checked against the project's minisign key: the key's ID, the signature over the
//!   file, the signature over the trusted comment, and that the comment names the version that
//!   was announced.
//! - A file whose signature holds is kept in the updater's folder under its own name. Until
//!   then it has another name, and after a stop or a failure nothing of it is left.
//!
//! It runs nothing and replaces nothing: applying a fetched update is a step of its own. The
//! Microsoft Store package is not handled.
//!
//! Nothing here sees the user's text or voice. A failure is told by the step that failed, never
//! by a URL or the server's words.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use astarot_core::controller::updates::{SoftwareUpdates, UpdateOutcome, no_update};
use astarot_ops::downloads::transport::{Cancel, open_public_through_system_proxy_until};
use astarot_platform::{UpdateChannel, UpdateCheckResult, UpdateFetchProgress, UpdateFetchResult, UpdateMode as PlatformUpdateMode, UpdateService};
use minisign_verify::{PublicKey, Signature};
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

    /// The kind as a fixed name, the same names as the Tauri shell's `app_update_info` gives.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::WindowsInstaller => "windows_installer",
            Self::WindowsPortable => "windows_portable",
            Self::AppImage => "appimage",
            Self::AppImageReadOnly => "appimage_read_only",
            Self::LinuxArchive => "linux_archive",
            Self::PackageManager(_) => "package_manager",
            Self::Unsupported => "unsupported",
        }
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

/// What a manifest offers this copy of the app: a version, its file and the file's signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: semver::Version,
    /// Where the file is: checked against the project's own release downloads before it is
    /// fetched ([`is_release_download`]).
    pub url: String,
    /// The file's signature as the manifest carries it: a minisign signature file in base64.
    pub signature: String,
}

/// What a manifest offers for `target`, when it is newer than `current`.
///
/// A manifest that announces the running version or an older one means "up to date": a beta
/// tester on a build newer than the latest stable release is never offered that older release.
pub fn newer_offer(manifest: &[u8], target: &str, current: &semver::Version) -> Result<Option<Offer>, CheckError> {
    let manifest: Value = serde_json::from_slice(manifest).map_err(|_| CheckError::Manifest)?;
    let announced = manifest.get("version").and_then(Value::as_str).ok_or(CheckError::Manifest)?;
    let announced = semver::Version::parse(announced.strip_prefix('v').unwrap_or(announced)).map_err(|_| CheckError::Manifest)?;
    let platform = manifest.get("platforms").and_then(|platforms| platforms.get(target)).ok_or(CheckError::NoPlatform)?;
    // An entry the updater could not use (no file, no signature) is no offer.
    let part = |key: &str| platform.get(key).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned);
    let (Some(url), Some(signature)) = (part("url"), part("signature")) else {
        return Err(CheckError::NoPlatform);
    };
    Ok((announced > *current).then_some(Offer { version: announced, url, signature }))
}

/// The version a manifest announces for `target`, when it is newer than `current`.
pub fn newer_version(manifest: &[u8], target: &str, current: &semver::Version) -> Result<Option<semver::Version>, CheckError> {
    Ok(newer_offer(manifest, target, current)?.map(|offer| offer.version))
}

/// Fetches the bytes of a `latest.json`. The [`Cancel`] it is given ends the connection and its
/// reads from another thread.
pub type FetchManifest = Arc<dyn Fn(&str, &Cancel) -> Result<Vec<u8>, CheckError> + Send + Sync>;

/// Fetches over HTTPS from the fixed hosts, following only redirects to them, through the
/// system's proxy where one is set: a user behind a proxy learns of updates as their browser
/// would. A proxy that cannot be used fails the check; nothing goes around it.
fn fetch_over_https(url: &str, stop: &Cancel) -> Result<Vec<u8>, CheckError> {
    use astarot_ops::downloads::Error;
    let body = open_public_through_system_proxy_until(url, TIMEOUT, &MANIFEST_HOSTS, stop).map_err(|error| match error {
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

// ------------------------------------------------------------------------- fetching an update

/// The key the releases are signed with: the updater's public key of `src-tauri/tauri.conf.json`
/// (`plugins.updater.pubkey`), a minisign public key file in base64. A test keeps the two alike.
pub const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDExNzg4MzZFNUM5RjUxMEIKUldRTFVaOWNib040RVdueGp0Zyt4WWFEYXoyOUoweDBUL1hRY2YyczNVekoxdnBsc3F1d0o2SVUK";
/// The hosts an update's file comes from: GitHub's release download, and the host GitHub serves
/// a release's file from.
pub const DOWNLOAD_HOSTS: [&str; 2] = ["github.com", "release-assets.githubusercontent.com"];
/// Where the project's release files are, up to the version's tag.
const RELEASE_DOWNLOAD: &str = "https://github.com/kein5/astarot/releases/download/v";
/// An installer or an AppImage is a few hundred megabytes. More than this is not one.
pub const LARGEST_UPDATE: u64 = 2 * 1024 * 1024 * 1024;
/// How much is read at a time, and so how often the progress is told and a stop is noticed.
const CHUNK: usize = 64 * 1024;
/// The name a file has while it is fetched: one that is whole never has it.
const PART_SUFFIX: &str = ".part";
/// Held by the fetch that is under way: fetches run one after another.
static FETCHING: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// How often a fetch looks whether it was asked to stop, to tell its connection.
const STOP_LOOK: Duration = Duration::from_millis(50);

/// Why an update was not fetched, as a fixed name for the log and the screen's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// The manifest names a file that is not one of the project's release downloads.
    Rejected,
    /// The file could not be reached, read whole or written.
    Download,
    /// The signature does not hold: another key, a changed file, or another version than the
    /// one announced.
    Signature,
    /// The user stopped it.
    Cancelled,
}

impl FetchError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Rejected | Self::Download => "update_download_failed",
            Self::Signature => "update_signature_invalid",
            Self::Cancelled => "update_cancelled",
        }
    }
}

/// The file name of an offer's release download, when its address is one of the project's for
/// the offered version: `https://github.com/kein5/astarot/releases/download/v<version>/<file>`,
/// with a file name of plain characters. Anything else is no release download.
pub fn release_file_name(offer: &Offer) -> Option<&str> {
    let name = offer.url.strip_prefix(RELEASE_DOWNLOAD)?.strip_prefix(offer.version.to_string().as_str())?.strip_prefix('/')?;
    let plain = !name.is_empty() && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    plain.then_some(name)
}

/// Opens an update's file for reading: its bytes, and the size the server announced. The
/// [`Cancel`] it is given ends the opening and every read of those bytes from another thread.
pub type OpenDownload = Arc<dyn Fn(&str, &Cancel) -> Result<(Box<dyn Read + Send>, Option<u64>), FetchError> + Send + Sync>;

/// Opens over HTTPS from [`DOWNLOAD_HOSTS`], following only redirects among them, through the
/// system's proxy where one is set.
fn open_over_https(url: &str, stop: &Cancel) -> Result<(Box<dyn Read + Send>, Option<u64>), FetchError> {
    use astarot_ops::downloads::Error;
    let body = open_public_through_system_proxy_until(url, TIMEOUT, &DOWNLOAD_HOSTS, stop).map_err(|error| match error {
        Error::Code("download_url_rejected") => FetchError::Rejected,
        _ => FetchError::Download,
    })?;
    let length = body.length();
    Ok((Box::new(body), length))
}

/// The text a base64 value holds, as the manifest and the app's settings carry a key file and a
/// signature file.
fn text_of_base64(value: &str) -> Option<String> {
    use base64::Engine;
    String::from_utf8(base64::engine::general_purpose::STANDARD.decode(value.trim()).ok()?).ok()
}

/// The version a signature was made for: the `version:` field of its trusted comment, which the
/// signature covers (`tauri signer sign --app-version`).
fn signed_version(trusted_comment: &str) -> Option<&str> {
    trusted_comment.split('\t').find_map(|field| field.strip_prefix("version:"))
}

/// Fetches the file of `offer` into `folder` and verifies it against `public_key`, without
/// running it.
///
/// The file is written under a name of its own while it is fetched, and takes its name only once
/// its signature holds for the bytes written and for the offered version. After anything else
/// (a stop, a failure, a signature that does not hold) nothing of it is left. What an earlier
/// fetch left in `folder` is removed first: the folder holds one verified file at most.
pub fn fetch_and_verify(
    offer: &Offer,
    public_key: &str,
    open: &OpenDownload,
    folder: &Path,
    progress: &(dyn Fn(UpdateFetchProgress) + Sync),
    cancel: &AtomicBool,
) -> Result<PathBuf, FetchError> {
    let name = release_file_name(offer).ok_or(FetchError::Rejected)?;
    // Both are read before anything is fetched: a key or a signature that cannot be read
    // would not hold for any file.
    let key = text_of_base64(public_key).and_then(|text| PublicKey::decode(&text).ok()).ok_or(FetchError::Signature)?;
    let signature = text_of_base64(&offer.signature).and_then(|text| Signature::decode(&text).ok()).ok_or(FetchError::Signature)?;

    // One fetch at a time, from clearing the folder to the file taking its name: a second one
    // into the same folder would remove the first one's file and put its own unverified bytes
    // under that name. It waits here, and a stop that came meanwhile is noticed before it reads.
    let _one_at_a_time = FETCHING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    std::fs::create_dir_all(folder).map_err(|_| FetchError::Download)?;
    clear_folder(folder);
    let staged = folder.join(format!("{name}{PART_SUFFIX}"));
    // The stop reaches the connection too: a connection being made and a read that waits end
    // within the transport's own look at it, not at their timeouts.
    let stop = Cancel::new();
    let ended = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !ended.load(Ordering::SeqCst) {
                if cancel.load(Ordering::SeqCst) {
                    stop.cancel();
                    break;
                }
                std::thread::sleep(STOP_LOOK);
            }
        });
        let outcome = fetch_into(offer, name, &key, &signature, open, folder, &staged, progress, cancel, &stop);
        ended.store(true, Ordering::SeqCst);
        outcome
    });
    // What a stop broke off is a stop, whichever step it reached.
    let outcome = match outcome {
        Err(FetchError::Download) if cancel.load(Ordering::SeqCst) => Err(FetchError::Cancelled),
        outcome => outcome,
    };
    if outcome.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    outcome
}

/// The fetch itself: the bytes into `staged`, and `staged` to its name once the signature holds.
#[allow(clippy::too_many_arguments)]
fn fetch_into(
    offer: &Offer,
    name: &str,
    key: &PublicKey,
    signature: &Signature,
    open: &OpenDownload,
    folder: &Path,
    staged: &Path,
    progress: &(dyn Fn(UpdateFetchProgress) + Sync),
    cancel: &AtomicBool,
    stop: &Cancel,
) -> Result<PathBuf, FetchError> {
    {
        let mut verifier = key.verify_stream(signature).map_err(|_| FetchError::Signature)?;
        let (mut body, total) = open(&offer.url, stop)?;
        if total.is_some_and(|total| total > LARGEST_UPDATE) {
            return Err(FetchError::Download);
        }
        let mut file = std::fs::File::create(staged).map_err(|_| FetchError::Download)?;
        let mut chunk = vec![0u8; CHUNK];
        let mut received = 0u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(FetchError::Cancelled);
            }
            let read = body.read(&mut chunk).map_err(|_| FetchError::Download)?;
            if read == 0 {
                break;
            }
            received += read as u64;
            if received > LARGEST_UPDATE {
                return Err(FetchError::Download);
            }
            verifier.update(&chunk[..read]);
            file.write_all(&chunk[..read]).map_err(|_| FetchError::Download)?;
            progress(UpdateFetchProgress { received, total });
        }
        // A body shorter than announced is a broken download, not a file to verify.
        if total.is_some_and(|total| total != received) {
            return Err(FetchError::Download);
        }
        file.sync_all().map_err(|_| FetchError::Download)?;
        drop(file);
        // The signature over the bytes written, and over its trusted comment.
        verifier.finalize().map_err(|_| FetchError::Signature)?;
        // The comment is trusted now: it must name the version that was announced, so that a
        // validly signed file of another version cannot be passed off as this one.
        if signed_version(signature.trusted_comment()) != Some(offer.version.to_string().as_str()) {
            return Err(FetchError::Signature);
        }
        // A stop that came after the last read still leaves nothing.
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        let verified = folder.join(name);
        std::fs::rename(staged, &verified).map_err(|_| FetchError::Download)?;
        Ok(verified)
    }
}

/// Removes the files an earlier fetch left in the folder. Only plain files directly in it:
/// the folder is the updater's own.
fn clear_folder(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The app's update check, for the screen ([`UpdateService`]). It also speaks the core's update
/// boundary ([`SoftwareUpdates`]), so that the same check can answer the core's start-up check
/// once a screen shows that answer; until then the host does not hand it to the core.
pub struct AppUpdater {
    version: String,
    install: InstallKind,
    fetch: FetchManifest,
    /// How an update's file is opened, and the key its signature is checked against.
    open: OpenDownload,
    public_key: String,
    /// Where a fetched update is kept; none where the host named no folder, and then nothing
    /// is fetched.
    folder: Option<PathBuf>,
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

    /// An updater that reads its manifests through `fetch`. It fetches an update's file from
    /// the project's release downloads and checks it against the project's key.
    pub fn new(version: &str, install: InstallKind, fetch: FetchManifest) -> Self {
        Self { version: version.to_owned(), install, fetch, open: Arc::new(open_over_https), public_key: PUBLIC_KEY.to_owned(), folder: None }
    }

    /// Keeps fetched updates in `folder`, which becomes the updater's own: what is in it is
    /// removed before each fetch. Without a folder nothing is fetched.
    pub fn with_folder(mut self, folder: PathBuf) -> Self {
        self.folder = Some(folder);
        self
    }

    /// Opens an update's file through `open` and checks it against `public_key`, for a test
    /// that brings its own file and key.
    pub fn with_download(mut self, open: OpenDownload, public_key: &str) -> Self {
        self.open = open;
        self.public_key = public_key.to_owned();
        self
    }

    pub fn install_kind(&self) -> &InstallKind {
        &self.install
    }

    /// What the channel's manifest offers that is newer than the running version, or the fixed
    /// name of why nothing could be found out. `channel` is "stable" or "beta"; anything else
    /// means the running build's channel.
    fn offer(&self, channel: Option<&str>) -> Result<Option<Offer>, &'static str> {
        find_offer(&self.fetch, &self.install, &self.version, channel, &Cancel::new())
    }

    /// Looks for a version newer than the running one on `channel` ("stable" or "beta"; anything
    /// else means the running build's channel).
    pub fn check(&self, channel: Option<&str>) -> UpdateCheckResult {
        match self.offer(channel) {
            Ok(Some(offer)) => {
                UpdateCheckResult::Available { notes_url: Some(format!("{RELEASE_PAGE}{}", offer.version)), version: offer.version.to_string() }
            }
            Ok(None) => UpdateCheckResult::UpToDate,
            Err(reason) => UpdateCheckResult::Unavailable { reason: reason.to_owned() },
        }
    }

    /// Fetches the update of `channel` and verifies its signature. The file is kept in the
    /// updater's folder; nothing is run or replaced. Only a copy that can replace itself
    /// fetches: for the others the user downloads the new version. With `wanted`, only that
    /// version is fetched: when the channel offers another one now, nothing is fetched and that
    /// one is told.
    pub fn fetch(&self, channel: Option<&str>, wanted: Option<&str>, progress: &(dyn Fn(UpdateFetchProgress) + Sync), cancel: &AtomicBool) -> UpdateFetchResult {
        let failed = |reason: &str| UpdateFetchResult::Failed { reason: reason.to_owned() };
        if self.install.mode() != UpdateMode::Install {
            return failed("update_unsupported");
        }
        let Some(folder) = &self.folder else {
            return failed("update_unsupported");
        };
        // The manifest is read again on a thread of its own, so that a stop is not kept waiting
        // for the network (the stable address too, when the beta one cannot be read). A read that
        // is given up ends at its own timeout, and what it found is dropped.
        let (send, found) = std::sync::mpsc::channel();
        // The stop reaches the manifest's connection too: given up, the read ends at once
        // rather than at its own timeout.
        let stop = Cancel::new();
        let (manifests, install, version, named, reading) = (Arc::clone(&self.fetch), self.install.clone(), self.version.clone(), channel.map(str::to_owned), stop.clone());
        let started = std::thread::Builder::new().name("astarot-update-manifest".to_owned()).spawn(move || {
            let _ = send.send(find_offer(&manifests, &install, &version, named.as_deref(), &reading));
        });
        if started.is_err() {
            return failed("update_check_failed");
        }
        let offer = loop {
            if cancel.load(Ordering::SeqCst) {
                stop.cancel();
                return UpdateFetchResult::Cancelled;
            }
            match found.recv_timeout(STOP_LOOK) {
                Ok(found) => break found,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return failed("update_check_failed"),
            }
        };
        let offer = match offer {
            Ok(Some(offer)) => offer,
            Ok(None) => return UpdateFetchResult::UpToDate,
            Err(reason) => return failed(reason),
        };
        if wanted.is_some_and(|asked| asked != offer.version.to_string()) {
            return UpdateFetchResult::Changed { version: offer.version.to_string() };
        }
        match fetch_and_verify(&offer, &self.public_key, &self.open, folder, progress, cancel) {
            Ok(path) => UpdateFetchResult::Verified { version: offer.version.to_string(), path },
            Err(FetchError::Cancelled) => UpdateFetchResult::Cancelled,
            Err(error) => failed(error.code()),
        }
    }
}

/// What the channel's manifest offers that is newer than `version`, or the fixed name of why
/// nothing could be found out. `channel` is "stable" or "beta"; anything else means the running
/// build's channel.
fn find_offer(fetch: &FetchManifest, install: &InstallKind, version: &str, channel: Option<&str>, stop: &Cancel) -> Result<Option<Offer>, &'static str> {
    if let Some(reason) = install.no_check_reason() {
        return Err(reason);
    }
    let target = install.target().ok_or("unsupported_install")?;
    let current = semver::Version::parse(version).map_err(|_| "unreadable_version")?;
    let channel = update_channel(channel, &current);
    // The beta channel falls back to the stable address when its own cannot be read, as the
    // Tauri shell does: a beta tester still learns of the next stable release.
    let manifest = fetch(manifest_url(channel), stop).or_else(|error| if channel == "beta" { fetch(STABLE_MANIFEST, stop) } else { Err(error) });
    manifest.and_then(|manifest| newer_offer(&manifest, target, &current)).map_err(CheckError::code)
}

fn channel_name(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => "stable",
        UpdateChannel::Beta => "beta",
    }
}

impl UpdateService for AppUpdater {
    fn current_version(&self) -> &str {
        &self.version
    }

    /// Replacing the app with a fetched update is not part of this app yet: it fetches and
    /// verifies, and the step that applies it is its own.
    fn can_self_update(&self) -> bool {
        false
    }

    fn check_for_update(&self, channel: UpdateChannel) -> UpdateCheckResult {
        self.check(Some(channel_name(channel)))
    }

    fn mode(&self) -> PlatformUpdateMode {
        match self.install.mode() {
            UpdateMode::Install => PlatformUpdateMode::Install,
            UpdateMode::Manual => PlatformUpdateMode::Manual,
            UpdateMode::PackageManager => PlatformUpdateMode::PackageManager(match &self.install {
                InstallKind::PackageManager(kind) => kind.clone(),
                _ => "unknown".to_owned(),
            }),
            UpdateMode::Disabled => PlatformUpdateMode::Disabled,
        }
    }

    fn install_kind(&self) -> &str {
        self.install.name()
    }

    fn fetch_update(&self, channel: UpdateChannel, version: &str, progress: &(dyn Fn(UpdateFetchProgress) + Sync), cancel: &AtomicBool) -> UpdateFetchResult {
        self.fetch(Some(channel_name(channel)), Some(version), progress, cancel)
    }
}

impl SoftwareUpdates for AppUpdater {
    fn check(&self, channel: &str) -> Value {
        match AppUpdater::check(self, Some(channel)) {
            // The channel that was asked goes with it: a screen takes an offer only for the
            // channel it shows now.
            UpdateCheckResult::Available { version, .. } => {
                let asked = semver::Version::parse(&self.version).map(|current| update_channel(Some(channel), &current)).unwrap_or("stable");
                json!({ "is_update_available": true, "new_version": version, "channel": asked })
            }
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
        let fetch: FetchManifest = Arc::new(move |url, _| {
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
            json!({ "is_update_available": true, "new_version": "0.9.0", "channel": "stable" })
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
        let fetch: FetchManifest = Arc::new(move |url, _| {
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
            Arc::new(|url, _| if url == BETA_MANIFEST { Err(CheckError::Forwarded) } else { Ok(manifest("0.7.0")) });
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

    // ------------------------------------------------------------------ fetching and verifying

    /// A payload, a key made for these tests and the signatures it gave
    /// (`tests/fixtures/update_signature.json`). The payload is not an installer.
    struct Signed {
        key: String,
        payload: Vec<u8>,
        /// Signatures over the payload that name version 9.9.9, version 9.9.8, and no version.
        for_9_9_9: String,
        for_9_9_8: String,
        without_version: String,
    }

    fn signed() -> Signed {
        use base64::Engine;
        let fixture: Value = serde_json::from_str(include_str!("../tests/fixtures/update_signature.json")).expect("the fixture is JSON");
        let text = |name: &str| fixture[name].as_str().expect("a text of the fixture").to_owned();
        Signed {
            key: text("public_key"),
            payload: base64::engine::general_purpose::STANDARD.decode(text("payload")).expect("base64"),
            for_9_9_9: text("signature_9_9_9"),
            for_9_9_8: text("signature_9_9_8"),
            without_version: text("signature_without_version"),
        }
    }

    fn offer_of(signature: &str) -> Offer {
        Offer {
            version: version("9.9.9"),
            url: "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe".to_owned(),
            signature: signature.to_owned(),
        }
    }

    /// A download that answers with `bytes`, announcing `total`, and the addresses it was asked.
    fn download(bytes: Vec<u8>, total: Option<u64>) -> (OpenDownload, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&asked);
        let open: OpenDownload = Arc::new(move |url, _| {
            record.lock().unwrap().push(url.to_owned());
            let body: Box<dyn Read + Send> = Box::new(std::io::Cursor::new(bytes.clone()));
            Ok((body, total))
        });
        (open, asked)
    }

    fn files_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn quiet(_: UpdateFetchProgress) {}

    #[test]
    fn a_file_whose_signature_holds_is_kept_under_its_name_and_nothing_else_is() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        // What an earlier fetch left is removed: the folder holds one verified file at most.
        std::fs::write(folder.path().join("ASTAROT_setup.exe.part"), b"half").unwrap();
        std::fs::write(folder.path().join("older.exe"), b"older").unwrap();
        let total = signed.payload.len() as u64;
        let (open, asked) = download(signed.payload.clone(), Some(total));
        let told = Mutex::new(Vec::new());
        let progress = |progress: UpdateFetchProgress| told.lock().unwrap().push(progress);

        let path = fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &progress, &AtomicBool::new(false)).expect("verified");

        assert_eq!(path, folder.path().join("ASTAROT_setup.exe"));
        assert_eq!(std::fs::read(&path).unwrap(), signed.payload);
        assert_eq!(files_in(folder.path()), ["ASTAROT_setup.exe"]);
        assert_eq!(*asked.lock().unwrap(), ["https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe"]);
        // The progress ends at the whole file, with the size the server announced.
        assert_eq!(told.lock().unwrap().last(), Some(&UpdateFetchProgress { received: total, total: Some(total) }));
    }

    #[test]
    fn a_file_that_was_changed_or_signed_for_another_version_is_not_kept() {
        let signed = signed();
        let fails = |offer: &Offer, key: &str, bytes: Vec<u8>| {
            let folder = tempfile::tempdir().unwrap();
            let (open, _) = download(bytes, None);
            let outcome = fetch_and_verify(offer, key, &open, folder.path(), &quiet, &AtomicBool::new(false));
            assert!(files_in(folder.path()).is_empty(), "nothing is left: {:?}", files_in(folder.path()));
            outcome
        };
        // One byte of the file changed.
        let mut changed = signed.payload.clone();
        changed[3] ^= 1;
        assert_eq!(fails(&offer_of(&signed.for_9_9_9), &signed.key, changed), Err(FetchError::Signature));
        // A validly signed file of another version, announced as 9.9.9.
        assert_eq!(fails(&offer_of(&signed.for_9_9_8), &signed.key, signed.payload.clone()), Err(FetchError::Signature));
        // A signature that names no version.
        assert_eq!(fails(&offer_of(&signed.without_version), &signed.key, signed.payload.clone()), Err(FetchError::Signature));
        // Signed with a key that is not the one checked against: the project's own key here.
        assert_eq!(fails(&offer_of(&signed.for_9_9_9), PUBLIC_KEY, signed.payload.clone()), Err(FetchError::Signature));
        // A signature or a key that cannot be read.
        assert_eq!(fails(&offer_of("c2lnbmF0dXJl"), &signed.key, signed.payload.clone()), Err(FetchError::Signature));
        assert_eq!(fails(&offer_of(&signed.for_9_9_9), "not a key", signed.payload.clone()), Err(FetchError::Signature));
        assert_eq!(FetchError::Signature.code(), "update_signature_invalid");
    }

    #[test]
    fn only_the_projects_own_release_download_of_the_offered_version_is_fetched() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let (open, asked) = download(signed.payload.clone(), None);
        for url in [
            "https://example.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe",
            "https://github.com/someone/astarot/releases/download/v9.9.9/ASTAROT_setup.exe",
            "https://github.com/kein5/astarot/releases/download/v9.9.8/ASTAROT_setup.exe",
            "https://github.com/kein5/astarot/releases/download/v9.9.9/../../evil.exe",
            "https://github.com/kein5/astarot/releases/download/v9.9.9/",
            "https://github.com/kein5/astarot/releases/download/v9.9.9/.hidden",
            "http://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe",
        ] {
            let offer = Offer { url: url.to_owned(), ..offer_of(&signed.for_9_9_9) };
            assert_eq!(release_file_name(&offer), None, "{url}");
            assert_eq!(fetch_and_verify(&offer, &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Rejected), "{url}");
        }
        assert!(asked.lock().unwrap().is_empty(), "none of them is asked for");
        assert_eq!(release_file_name(&offer_of(&signed.for_9_9_9)), Some("ASTAROT_setup.exe"));
        let appimage = Offer { url: "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT-9.9.9-linux-x64-release.AppImage".to_owned(), ..offer_of("") };
        assert_eq!(release_file_name(&appimage), Some("ASTAROT-9.9.9-linux-x64-release.AppImage"));
    }

    #[test]
    fn a_fetch_that_is_stopped_or_breaks_off_leaves_nothing() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        // Stopped before the first read.
        let (open, _) = download(signed.payload.clone(), None);
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(true)), Err(FetchError::Cancelled));
        assert!(files_in(folder.path()).is_empty());
        // Shorter than the server announced: a broken download, not a file to verify.
        let (open, _) = download(signed.payload.clone(), Some(signed.payload.len() as u64 + 1));
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Download));
        // Announced larger than any update is: not started.
        let (open, _) = download(signed.payload.clone(), Some(LARGEST_UPDATE + 1));
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Download));
        // The address could not be opened.
        let refused: OpenDownload = Arc::new(|_, _| Err(FetchError::Download));
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &refused, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Download));
        assert!(files_in(folder.path()).is_empty());
        assert_eq!(FetchError::Download.code(), "update_download_failed");
        assert_eq!(FetchError::Rejected.code(), "update_download_failed");
    }

    /// Bytes that set `stop` once they have all been read: a stop that comes after the last read.
    struct StopsAtTheEnd {
        bytes: std::io::Cursor<Vec<u8>>,
        stop: Arc<AtomicBool>,
    }

    impl Read for StopsAtTheEnd {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let read = self.bytes.read(buffer)?;
            if read == 0 {
                self.stop.store(true, Ordering::SeqCst);
            }
            Ok(read)
        }
    }

    #[test]
    fn a_stop_after_the_last_read_still_leaves_nothing() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (bytes, at_the_end) = (signed.payload.clone(), Arc::clone(&stop));
        let open: OpenDownload = Arc::new(move |_, _| {
            let body: Box<dyn Read + Send> = Box::new(StopsAtTheEnd { bytes: std::io::Cursor::new(bytes.clone()), stop: Arc::clone(&at_the_end) });
            Ok((body, None))
        });

        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &stop), Err(FetchError::Cancelled));
        assert!(files_in(folder.path()).is_empty(), "nothing is left: {:?}", files_in(folder.path()));
    }

    /// Bytes that never come: each read says that it waits, waits until the connection is told
    /// to stop, and then fails as the transport's reads do. A stop that never reaches it ends
    /// the read after ten seconds and is noted in `gave_up`.
    struct WaitsForTheStop {
        stop: Cancel,
        reading: std::sync::mpsc::Sender<()>,
        gave_up: Arc<AtomicBool>,
    }

    impl Read for WaitsForTheStop {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.reading.send(());
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !self.stop.is_cancelled() {
                if std::time::Instant::now() >= until {
                    self.gave_up.store(true, Ordering::SeqCst);
                    return Err(std::io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(std::io::ErrorKind::ConnectionAborted.into())
        }
    }

    #[test]
    fn a_stop_ends_a_read_that_waits_and_is_told_as_a_stop() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let (reading, is_reading) = std::sync::mpsc::channel();
        let reading = std::sync::Mutex::new(reading);
        let gave_up = Arc::new(AtomicBool::new(false));
        let noted = Arc::clone(&gave_up);
        let open: OpenDownload = Arc::new(move |_, stop| {
            let body: Box<dyn Read + Send> = Box::new(WaitsForTheStop { stop: stop.clone(), reading: reading.lock().unwrap().clone(), gave_up: Arc::clone(&noted) });
            Ok((body, None))
        });
        let offer = offer_of(&signed.for_9_9_9);
        let stop = AtomicBool::new(false);

        let outcome = std::thread::scope(|scope| {
            let fetch = scope.spawn(|| fetch_and_verify(&offer, &signed.key, &open, folder.path(), &quiet, &stop));
            is_reading.recv_timeout(Duration::from_secs(10)).expect("the fetch waits in a read");
            stop.store(true, Ordering::SeqCst);
            fetch.join().unwrap()
        });

        // The read that waited ended through the connection's stop, and it is a stop that is
        // told: not a download that broke, nor the read's own ten seconds.
        assert_eq!(outcome, Err(FetchError::Cancelled));
        assert!(!gave_up.load(Ordering::SeqCst), "the stop reached the read that waited");
        assert!(files_in(folder.path()).is_empty(), "nothing is left: {:?}", files_in(folder.path()));
        // An opening that the stop broke off is a stop too.
        let refused: OpenDownload = Arc::new(|_, _| Err(FetchError::Download));
        assert_eq!(fetch_and_verify(&offer, &signed.key, &refused, folder.path(), &quiet, &AtomicBool::new(true)), Err(FetchError::Cancelled));
    }

    /// Bytes whose first read waits until `go` is sent.
    struct WaitsToStart {
        bytes: std::io::Cursor<Vec<u8>>,
        go: Option<std::sync::mpsc::Receiver<()>>,
    }

    impl Read for WaitsToStart {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if let Some(go) = self.go.take() {
                let _ = go.recv();
            }
            self.bytes.read(buffer)
        }
    }

    #[test]
    fn a_second_fetch_into_the_folder_waits_for_the_first() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let (go, wait) = std::sync::mpsc::channel();
        let (opened, first_opened) = std::sync::mpsc::channel();
        let wait = Arc::new(Mutex::new(Some(wait)));
        let asked = Arc::new(Mutex::new(0));
        let (bytes, count) = (signed.payload.clone(), Arc::clone(&asked));
        // The first download waits to be let go; the ones after it answer at once.
        let open: OpenDownload = Arc::new(move |_, _| {
            *count.lock().unwrap() += 1;
            let _ = opened.send(());
            let body: Box<dyn Read + Send> = Box::new(WaitsToStart { bytes: std::io::Cursor::new(bytes.clone()), go: wait.lock().unwrap().take() });
            Ok((body, None))
        });
        let offer = offer_of(&signed.for_9_9_9);

        std::thread::scope(|scope| {
            let fetch = || fetch_and_verify(&offer, &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false));
            let first = scope.spawn(fetch);
            first_opened.recv_timeout(Duration::from_secs(10)).expect("the first fetch opens its download");
            let second = scope.spawn(fetch);
            // The second has not opened its download while the first reads.
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(*asked.lock().unwrap(), 1);
            go.send(()).unwrap();
            assert_eq!(first.join().unwrap(), Ok(folder.path().join("ASTAROT_setup.exe")));
            assert_eq!(second.join().unwrap(), Ok(folder.path().join("ASTAROT_setup.exe")));
        });
        assert_eq!(*asked.lock().unwrap(), 2);
        assert_eq!(files_in(folder.path()), ["ASTAROT_setup.exe"]);
        assert_eq!(std::fs::read(folder.path().join("ASTAROT_setup.exe")).unwrap(), signed.payload);
    }

    #[test]
    fn a_stop_while_the_manifest_is_read_again_is_told_as_a_stop() {
        let folder = tempfile::tempdir().unwrap();
        let (asked, is_asked) = std::sync::mpsc::channel();
        let asked = Mutex::new(asked);
        let (reached, was_reached) = std::sync::mpsc::channel();
        let reached = Mutex::new(reached);
        // A manifest that does not come: its read waits until its connection is told to stop,
        // as the transport's does, and says whether the stop reached it within ten seconds.
        let fetch: FetchManifest = Arc::new(move |_, stop| {
            let _ = asked.lock().unwrap().send(());
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !stop.is_cancelled() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = reached.lock().unwrap().send(stop.is_cancelled());
            Err(CheckError::Network)
        });
        let installer = if cfg!(windows) { InstallKind::WindowsInstaller } else { InstallKind::AppImage };
        let updater = AppUpdater::new("0.8.0", installer, fetch).with_folder(folder.path().join("updates"));
        let stop = AtomicBool::new(false);

        let outcome = std::thread::scope(|scope| {
            let fetching = scope.spawn(|| updater.fetch(Some("stable"), None, &quiet, &stop));
            is_asked.recv_timeout(Duration::from_secs(10)).expect("the manifest is asked for");
            stop.store(true, Ordering::SeqCst);
            fetching.join().unwrap()
        });

        // Told at once, as a stop: not as a check that failed once the network gave up.
        assert_eq!(outcome, UpdateFetchResult::Cancelled);
        // And the manifest's read was told to stop too: it does not go on behind the stop.
        assert_eq!(was_reached.recv_timeout(Duration::from_secs(15)), Ok(true));
    }

    /// A manifest that offers the fixture's file as version 9.9.9.
    fn signed_manifest(signature: &str) -> Vec<u8> {
        json!({
            "version": "9.9.9",
            "platforms": {
                "windows-x86_64": { "signature": signature, "url": "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe" },
                "linux-x86_64": { "signature": signature, "url": "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe" },
            },
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn the_updater_fetches_what_its_check_offers_and_only_where_it_can_replace_itself() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("updates");
        let installer = if cfg!(windows) { InstallKind::WindowsInstaller } else { InstallKind::AppImage };
        let with = |install: InstallKind, current: &str| {
            let (updater, _) = updater(current, install, Ok(signed_manifest(&signed.for_9_9_9)));
            let (open, asked) = download(signed.payload.clone(), None);
            (updater.with_download(open, &signed.key).with_folder(kept.clone()), asked)
        };

        let (updater, asked) = with(installer.clone(), "0.8.0");
        assert_eq!(updater.mode(), PlatformUpdateMode::Install);
        let fetched = updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false));
        assert_eq!(fetched, UpdateFetchResult::Verified { version: "9.9.9".to_owned(), path: kept.join("ASTAROT_setup.exe") });
        assert_eq!(asked.lock().unwrap().len(), 1);
        // Fetched and verified is all: the app does not say that it can replace itself.
        assert!(!updater.can_self_update());

        // Another version is out than the one offered: nothing is fetched, and it is told.
        let (updater, asked) = with(installer.clone(), "0.8.0");
        assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.8", &quiet, &AtomicBool::new(false)), UpdateFetchResult::Changed { version: "9.9.9".to_owned() });
        assert!(asked.lock().unwrap().is_empty());

        // Nothing newer: nothing is fetched.
        let (updater, asked) = with(installer.clone(), "9.9.9");
        assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false)), UpdateFetchResult::UpToDate);
        assert!(asked.lock().unwrap().is_empty());

        // A stop is told as one, and is no failure.
        let (updater, _) = with(installer.clone(), "0.8.0");
        assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(true)), UpdateFetchResult::Cancelled);

        // A copy the user updates by hand, or a package manager updates, fetches nothing.
        let by_hand = if cfg!(windows) { InstallKind::WindowsPortable } else { InstallKind::LinuxArchive };
        for (install, mode) in [
            (by_hand, PlatformUpdateMode::Manual),
            (InstallKind::PackageManager("deb".to_owned()), PlatformUpdateMode::PackageManager("deb".to_owned())),
            (InstallKind::Development, PlatformUpdateMode::Disabled),
        ] {
            let (updater, asked) = with(install, "0.8.0");
            assert_eq!(updater.mode(), mode);
            assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false)), UpdateFetchResult::Failed { reason: "update_unsupported".to_owned() });
            assert!(asked.lock().unwrap().is_empty());
        }

        // Without a folder of its own the updater fetches nothing either.
        let (bare, _) = self::updater("0.8.0", installer, Ok(signed_manifest(&signed.for_9_9_9)));
        assert_eq!(bare.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false)), UpdateFetchResult::Failed { reason: "update_unsupported".to_owned() });
    }

    #[test]
    fn the_key_is_the_shipping_updaters_and_reads_as_a_minisign_key() {
        let config: Value = serde_json::from_str(include_str!("../../../src-tauri/tauri.conf.json")).expect("tauri.conf.json is JSON");
        assert_eq!(config["plugins"]["updater"]["pubkey"].as_str(), Some(PUBLIC_KEY), "the two apps check updates against the same key");
        let text = text_of_base64(PUBLIC_KEY).expect("base64 of a text");
        assert!(PublicKey::decode(&text).is_ok());
        // The file's hosts are among the ones a check may be forwarded through.
        for host in DOWNLOAD_HOSTS {
            assert!(MANIFEST_HOSTS.contains(&host));
        }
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
            let manifest = fetch_over_https(url, &Cancel::new()).expect("the manifest is fetched");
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
