//! How the settings are kept in `config.json` ([`src-python/config.py`]), and the API keys in
//! the key store ([`secrets`]). This module is the only one that reads or writes the file or the
//! key store for the settings: the rest of the core sees the values in memory ([`Config`]),
//! whatever the file held.
//!
//! The file and its rules stay what the Python backend used, so a user's settings carry over:
//!
//! - The same keys, defaults and checks ([`schema`](super::schema)). A saved value that fails its
//!   check is dropped and the default kept; fixed values and runtime state are ignored.
//! - A key this version does not know is not used, but it is written back as the file had it, so
//!   the setting of a newer version is still there when that version runs again (#560). Keys an
//!   earlier version saved and this one retired ([`RETIRED_KEYS`]) are dropped.
//! - The file names the newest version that saved it ([`NEWEST_SAVING_VERSION`]). A value a
//!   newer version saved that fails this version's check (a choice it added, say) is not used
//!   either, but it is written back as it was until it is changed here, for the same reason
//!   (#560). A value this or an older version saved that fails its check is dropped (CT-04).
//! - The same migrations when the file is read: a removed UI language falls back to English,
//!   saved API URLs that are no longer allowed are emptied and reported, the release channel
//!   follows the running version, and the installer's language marker is applied once. A saved
//!   choice of a removed recognition engine (the local Whisper of 0.2 and earlier, Google) loads
//!   as none, so the user chooses again. Up to 0.5 the Whisper choice moved to speech.cpp with a
//!   one-time notice (`LOCAL_ASR_MIGRATION`, with a copy `config.json.before-migration-<step>`);
//!   that migration and its notice went in 0.6.0 (#288). A file saved before the usage presets
//!   (#554) shows every feature; one saved with the first presets maps each to purposes that show
//!   at least as much (#1569).
//! - A file that is not JSON (or not an object, or not UTF-8) is moved aside as
//!   `config.json.unreadable-<time>-<random>` and the app starts with defaults. Any other read
//!   failure keeps the file untouched and blocks saving for the run.
//! - Saving writes a temporary file next to `config.json`, flushes it and renames it over the
//!   old one, under the byte lock of `config.json.lock` that the Python backend also took. Most
//!   changes are saved 2 s after the last one; a few at once. A failed save is reported once,
//!   tried again every 30 s while the values stay in memory, and its recovery is reported too.
//!   A save that only found another writer at work is made again after 1 s, and is reported when
//!   that has gone on for 10 s. On Windows a save waits a moment for another program that has the
//!   file open.
//!   At start the file is written only when that changes what it holds (or, on Unix, when others
//!   may read it): the Python backend wrote it on every start (#560).
//! - API keys are not written to `config.json` but to a store of their own ([`secrets`]: the OS
//!   credential store). Keys found in the file (written by an older version), and keys the
//!   store finds only in `secrets.json` (written by 0.5), are moved there when the settings are
//!   read: each is written and read back first, and only then removed from where it was. A key
//!   the store does not take stays where it was, stays usable, and is reported and tried again.
//!
//! [`src-python/config.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/config.py

use super::{Config, State, secrets};
use serde_json::{Map, Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

const RETIRED_UI_LANGUAGES: [&str; 3] = ["ko", "zh-Hant", "zh-Hans"];
/// The key of `config.json` naming the newest version that saved it. Each save writes the
/// newer of the file's and this version's, so a file a newer version saved stays marked as such
/// while an older one runs (#560). Not a setting: it is not in [`schema`](super::schema).
pub const NEWEST_SAVING_VERSION: &str = "NEWEST_SAVING_VERSION";

fn valid_semver_identifiers(text: &str) -> bool {
    !text.is_empty()
        && text
            .split('.')
            .all(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

fn parse_version(version: &str) -> Option<([u64; 3], Option<Vec<&str>>)> {
    // Strip optional SemVer 2.0.0 build metadata (`+<build>`), which does not affect precedence
    // but is valid in Cargo versions (`0.8.0+build.1`).
    let without_build = match version.split_once('+') {
        Some((head, build)) if valid_semver_identifiers(build) => head,
        Some(_) => return None,
        None => version,
    };
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if valid_semver_identifiers(p) => (c, Some(p)),
        Some(_) => return None,
        None => (without_build, None),
    };
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    (parts.next().is_none()).then_some((numbers, pre.map(|p| p.split('.').collect())))
}

/// Whether `version` is a real non-zero semver suitable for [`NEWEST_SAVING_VERSION`].
/// Unset, unparseable, or placeholder versions such as `"0.0.0"` (including `"0.0.0-..."`) return
/// `false` so local/dev builds never stamp `"0.0.0"` into a shared `config.json`.
fn is_recordable_version(version: &str) -> bool {
    parse_version(version).is_some_and(|(core, _)| core != [0, 0, 0])
}

/// Whether version `a` is newer than `b` (`0.6.0` > `0.6.0-beta.2` > `0.6.0-beta.1` > `0.5.2`).
/// A version that is not `major.minor.patch[-pre]` is newer than nothing.
pub fn version_newer(a: &str, b: &str) -> bool {
    let (Some((a_core, a_pre)), Some((b_core, b_pre))) = (parse_version(a), parse_version(b)) else { return false };
    if a_core != b_core {
        return a_core > b_core;
    }
    match (a_pre, b_pre) {
        (None, Some(_)) => true,
        (Some(a_pre), Some(b_pre)) => {
            for (x, y) in a_pre.iter().zip(&b_pre) {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != std::cmp::Ordering::Equal {
                    return order.is_gt();
                }
            }
            a_pre.len() > b_pre.len()
        }
        _ => false,
    }
}

/// Settings an earlier version saved that this one retired. They are dropped, where any other
/// unknown key is kept (#560). The first are the keys of the local Whisper engine and its options,
/// removed with it (#288; `docs/spec/data-and-persistence.md`): every tagged version's settings
/// (the Python [`config.py`], `ManagedProperty` and `ValidatedProperty`, and this schema) were
/// compared with this schema, and they were the only ones it no longer had. The notice of that
/// removal went in 0.6.0 (`LOCAL_ASR_NOTICE_PENDING`, #288). The `TRAY_COMPANION_*` keys are the
/// hexagram's overlay at the screen edge, which no version since 0.9.0 draws. The `OVERLAY_VR_*`
/// keys are the VR UI's (its launcher, its panel and its tooltips), removed to be designed again. A
/// key retired from now on goes in this list too, or the file keeps it for ever.
///
/// [`config.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/config.py
pub const RETIRED_KEYS: [&str; 34] = [
    "PATH_LOCAL",
    "GITHUB_URL",
    "GITHUB_RELEASES_LIST_URL",
    "MIN_SUPPORTED_VERSION",
    "SELECTABLE_TAB_NO_LIST",
    "SELECTED_TAB_TARGET_LANGUAGES_NO_LIST",
    "SEND_MESSAGE_BUTTON_TYPE_LIST",
    "COMPUTE_MODE",
    "MAIN_WINDOW_SIDEBAR_COMPACT_MODE",
    "TRANSPARENCY",
    "TEXTBOX_UI_SCALING",
    "MESSAGE_BOX_RATIO",
    "AUTO_DOWNLOAD_MODELS",
    "LEGACY_MODEL_DOWNLOAD_CONSENTS",
    "LOCAL_ASR_MIGRATION",
    "WHISPER_WEIGHT_TYPE",
    "SELECTED_TRANSCRIPTION_COMPUTE_DEVICE",
    "SELECTED_TRANSCRIPTION_COMPUTE_TYPE",
    "MIC_NO_REPEAT_NGRAM_SIZE",
    "SPEAKER_NO_REPEAT_NGRAM_SIZE",
    "LOCAL_ASR_NOTICE_PENDING",
    "TRAY_COMPANION_HEXAGRAM",
    "TRAY_COMPANION_EDGE",
    "TRAY_COMPANION_MONITOR",
    "TRAY_COMPANION_WHEEL_HINT_SHOWN",
    "TRAY_COMPANION_POSITION",
    "TRAY_COMPANION_ROTATION",
    "OVERLAY_VR_PANEL",
    "OVERLAY_VR_PANEL_SETTINGS",
    "OVERLAY_VR_PANEL_LOCKED",
    "OVERLAY_VR_PANEL_FONT_SIZE",
    "OVERLAY_VR_LAUNCHER_SETTINGS",
    "OVERLAY_VR_LAUNCHER_AUTO_HIDE",
    "OVERLAY_VR_TOOLTIP",
];
/// The usage presets of #554 and the purposes each became in #1569 (the design
/// `docs/design/information-architecture/usage-presets-review-2026-11-30.md`, 4.1): each shows at
/// least the switches and pages the preset showed. `nonverbal` and `voice_changer` kept their ids
/// but show less alone, so the old ones bring translation with them.
const FIRST_USAGE_PRESETS: [(&str, &[&str]); 5] = [
    ("basic", &["translation"]),
    ("nonverbal", &["nonverbal", "translation"]),
    ("multilingual", &["translation", "nonverbal"]),
    ("voice_changer", &["voice_changer", "translation"]),
    ("all", &["all"]),
];

/// The preset ids of #554 that no purpose took over (#1569). A file that names one was saved by
/// the presets of #554, even when it has an environment.
const RETIRED_USAGE_PRESETS: [&str; 2] = ["basic", "multilingual"];
const DEBOUNCE: Duration = Duration::from_secs(2);
const SAVE_RETRY: Duration = Duration::from_secs(30);
/// When a save that found another writer at work is made again.
const BUSY_RETRY: Duration = Duration::from_secs(1);
/// For how long other writers may keep the settings from being saved before that is told.
const BUSY_UNTOLD: Duration = Duration::from_secs(10);
/// How many times a save is made again while another program has its file open, and how long it
/// waits before each ([`retry_held_open`]). Chromium's `ImportantFileWriter` does the same.
#[cfg(not(test))]
const HELD_OPEN_RETRIES: u32 = 5;
/// Enough that a stall of the test machine does not decide a test.
#[cfg(test)]
const HELD_OPEN_RETRIES: u32 = 300;
const HELD_OPEN_WAIT: Duration = Duration::from_millis(100);
/// The files whose save was refused and is made again, for the tests that hold one open.
#[cfg(all(test, windows))]
pub(crate) static REFUSED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Where a failed or recovered save is reported.
pub type SaveFailed = Arc<dyn Fn(&str, &Path) + Send + Sync>;
pub type SaveRecovered = Arc<dyn Fn() + Send + Sync>;
/// Where an unreadable `config.json` backup path is reported once a malformed file is moved aside.
pub type UnreadableBackupNotice = Arc<dyn Fn(&Path) + Send + Sync>;
/// Where a failure of the key store is reported: what failed (`"read"`, `"write"`, `"delete"`,
/// `"migrate"`), the entries (names such as `AUTH_KEYS/DeepL_API`, never values) and the reason.
pub type SecretFailed = Arc<dyn Fn(&str, &[String], &str) + Send + Sync>;
/// Called once the store holds a key given to [`Config::keep_secret`].
pub type SecretStored = Box<dyn FnOnce() + Send>;

/// Result of an explicit persistence attempt ([`Config::try_save_now`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// `config.json` was written (or left untouched when already identical on start-up).
    Saved,
    /// Saving is blocked because the initial `config.json` could not be loaded (`load_failed`).
    LoadBlocked,
    /// Writing `config.json` failed with the reported reason; automatic retry is scheduled.
    Failed { reason: String },
}

/// Authoritative snapshot of `config.json` persistence health ([`Config::persistence_status`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistenceStatus {
    /// Whether the initial `config.json` loaded successfully (`false` blocks saving).
    pub loaded: bool,
    /// Active persistence failure reason (`"load_failed"` or a write error), `None` when healthy.
    pub failure_reason: Option<String>,
    /// Whether the background saver has an automatic retry scheduled.
    pub retry_scheduled: bool,
    /// Backup path created when a malformed `config.json` was moved aside at start-up.
    pub unreadable_backup: Option<PathBuf>,
}

impl PersistenceStatus {
    /// Returns `true` when persistence is currently in a failed state.
    pub fn is_failed(&self) -> bool {
        self.failure_reason.is_some()
    }
}

/// Where a key given to [`Config::keep_secret`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The store holds it.
    Stored,
    /// The store did not take it: it is in memory for this run, and tried again.
    InMemory,
}

/// Who hands the keys that wait to the store.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// A request, or a save a caller asks for. It also runs once the settings are closed.
    Caller,
    /// The saver, which starts no exchange with the store once the settings are closed.
    Saver,
}

/// What a save makes of another writer at work on the settings folder: a save of a workflow, say,
/// which takes the same lock and can take longer than a save waits for it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    /// The place the settings are kept in is fine, so the saver makes the save again in
    /// [`BUSY_RETRY`], and nothing is told unless that goes on for [`BUSY_UNTOLD`].
    Waits,
    /// It is a failed save.
    Fails,
}

/// The keys on their way to or from the store.
#[derive(Default)]
pub(super) struct Secrets {
    /// Changes not yet in the store: `Some` to write, `None` to delete.
    pending: std::collections::BTreeMap<String, Option<String>>,
    /// What to do once the store holds a key of [`Config::keep_secret`].
    on_stored: std::collections::BTreeMap<String, SecretStored>,
    /// Keys read from `config.json` that the store has not taken yet: they stay in the file.
    in_file: std::collections::BTreeSet<String>,
    /// Keys the store read from an older place of its own (`secrets.json`) that have not moved
    /// to the OS store yet: they stay there, and writing them again moves them.
    unmoved: std::collections::BTreeSet<String>,
    /// Failures found before anyone listens: (operation, entry, reason).
    unreported: Vec<(&'static str, String, &'static str)>,
    /// Entries whose failure was reported and has not recovered (reported once).
    reported: std::collections::BTreeSet<String>,
    on_failed: Option<SecretFailed>,
    /// The keys were read at start-up: changes from now on go to the store.
    ready: bool,
}

impl Secrets {
    /// Something waits for the store: a change, or a key still to move.
    fn left(&self) -> bool {
        !self.pending.is_empty() || !self.in_file.is_empty() || !self.unmoved.is_empty()
    }
}

fn report_secret_failures(callback: &SecretFailed, failures: Vec<(&'static str, String, &'static str)>) {
    // One report per operation and reason, naming its entries.
    let mut grouped: Vec<(&'static str, &'static str, Vec<String>)> = Vec::new();
    for (operation, entry, reason) in failures {
        match grouped.iter_mut().find(|(o, r, _)| *o == operation && *r == reason) {
            Some((_, _, entries)) => entries.push(entry),
            None => grouped.push((operation, reason, vec![entry])),
        }
    }
    for (operation, reason, entries) in grouped {
        callback(operation, &entries, reason);
    }
}

impl Secrets {
    /// A setting changed: a changed key goes to the store (see `flush_secrets`), and the file no
    /// longer holds it. Before the keys are read at start-up, nothing changes here.
    pub(super) fn note_change(&mut self, name: &str, old: &Value, new: &Value) {
        if !self.ready || !secrets::SECRET_SETTINGS.contains(&name) {
            return;
        }
        let old: std::collections::BTreeMap<String, Option<String>> = secrets::entries(name, old).into_iter().collect();
        for (entry, value) in secrets::entries(name, new) {
            if old.get(&entry) != Some(&value) {
                self.in_file.remove(&entry);
                self.unmoved.remove(&entry);
                self.pending.insert(entry, value);
            }
        }
    }
}

/// What the file and the key store hold of the settings, and the saves.
pub(super) struct FileState {
    loaded: bool,
    pub(super) loading: bool,
    pub(super) saved: Map<String, Value>,
    /// The keys of the file this version does not know, in the file's order: written back as
    /// they were (#560).
    unknown: Map<String, Value>,
    /// Values a newer version saved that fail this version's check: written back as they were
    /// until the setting is changed here (#560).
    pub(super) newer: Map<String, Value>,
    /// CPUI deferred migration for an unreadable table, but can record an explicit shortcut edit.
    pub(super) quick_chat_migration_deferred: bool,
    /// What the next save writes as [`NEWEST_SAVING_VERSION`].
    newest_saving_version: String,
    save_due: Option<Instant>,
    retry_due: Option<Instant>,
    /// Since when every save has found another writer at work.
    busy_since: Option<Instant>,
    save_failed: bool,
    failure_reason: Option<String>,
    on_failed: Option<SaveFailed>,
    on_recovered: Option<SaveRecovered>,
    on_unreadable_backup: Option<UnreadableBackupNotice>,
    unreadable_backup: Option<PathBuf>,
    invalid_saved_api_urls: Vec<String>,
    closed: bool,
    /// How many changes asked for a save since the file was read.
    changes: u64,
    /// How many of them the last save that reached the file held.
    changes_saved: u64,
    pub(super) secrets: Secrets,
}

impl FileState {
    /// Nothing read yet; the next save marks the file with `version` ([`NEWEST_SAVING_VERSION`])
    /// when `version` is a recordable non-zero semver.
    pub(super) fn new(version: String) -> Self {
        let newest_saving_version = if is_recordable_version(&version) { version } else { String::new() };
        Self {
            loaded: false,
            loading: false,
            saved: Map::new(),
            unknown: Map::new(),
            newer: Map::new(),
            quick_chat_migration_deferred: false,
            newest_saving_version,
            save_due: None,
            retry_due: None,
            busy_since: None,
            save_failed: false,
            failure_reason: None,
            on_failed: None,
            on_recovered: None,
            on_unreadable_backup: None,
            unreadable_backup: None,
            invalid_saved_api_urls: Vec::new(),
            closed: false,
            changes: 0,
            changes_saved: 0,
            secrets: Secrets::default(),
        }
    }
}

pub(crate) fn random_suffix() -> String {
    let mut bytes = [0u8; 6];
    let _ = getrandom::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Removes what a write of `path` that stopped part way left beside it: the regular files named
/// `<file name>.<`[`random_suffix`]`>.tmp`. Called with `path`'s lock held, so no write of it is
/// in progress and every such file is a leftover. A link or a folder by that name is left alone.
pub(crate) fn remove_leftover_temporaries(path: &Path) {
    let (Some(directory), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return };
    let Ok(entries) = fs::read_dir(directory) else { return };
    for entry in entries.flatten() {
        let entry_name = entry.file_name();
        let leftover = entry_name
            .to_str()
            .and_then(|n| n.strip_prefix(name))
            .and_then(|rest| rest.strip_prefix('.'))
            .and_then(|rest| rest.strip_suffix(".tmp"))
            .is_some_and(|suffix| suffix.len() == 12 && suffix.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        // `DirEntry::file_type` does not follow a link.
        if leftover && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The reason a save failed, as the UI names it.
fn failure_reason(error: &io::Error) -> &'static str {
    #[cfg(windows)]
    const DISK_FULL: [i32; 2] = [112, 39];
    #[cfg(not(windows))]
    const DISK_FULL: [i32; 1] = [28];
    #[cfg(windows)]
    const READ_ONLY: [i32; 1] = [19];
    #[cfg(not(windows))]
    const READ_ONLY: [i32; 1] = [30];
    match error.raw_os_error() {
        Some(code) if DISK_FULL.contains(&code) => "disk_full",
        Some(code) if READ_ONLY.contains(&code) => "read_only",
        _ if error.kind() == io::ErrorKind::PermissionDenied => "permission_denied",
        _ => "write_failed",
    }
}

impl Config {
    pub fn unreadable_backup(&self) -> Option<PathBuf> {
        self.state.lock().unwrap().file.unreadable_backup.clone()
    }

    /// Returns the authoritative persistence status of `config.json`.
    ///
    /// UI code can query this after any callback wake-up so out-of-order background notifications
    /// cannot overwrite a recovered state with an older failure.
    pub fn persistence_status(&self) -> PersistenceStatus {
        let state = self.state.lock().unwrap();
        PersistenceStatus {
            loaded: state.file.loaded,
            failure_reason: state.file.save_failed.then(|| state.file.failure_reason.clone()).flatten(),
            retry_scheduled: state.file.retry_due.is_some(),
            unreadable_backup: state.file.unreadable_backup.clone(),
        }
    }

    /// Registers a listener for the backup path created when a malformed `config.json` is moved
    /// aside. If a backup was already created during start-up, `on_backup` is called immediately.
    pub fn set_unreadable_backup_callback(&self, on_backup: UnreadableBackupNotice) {
        let existing = {
            let mut state = self.state.lock().unwrap();
            state.file.on_unreadable_backup = Some(on_backup.clone());
            state.file.unreadable_backup.clone()
        };
        if let Some(backup) = existing {
            on_backup(&backup);
        }
    }

    pub fn invalid_saved_api_urls(&self) -> Vec<String> {
        self.state.lock().unwrap().file.invalid_saved_api_urls.clone()
    }

    /// A value as `config.json` held it when the app started, before any check or move;
    /// `null` when the file did not have it.
    pub fn saved_at_start<T>(&self, setting: super::Setting<T>) -> Value {
        self.state.lock().unwrap().file.saved.get(setting.name()).cloned().unwrap_or(Value::Null)
    }

    /// The store this run keeps the keys in.
    pub fn secret_store(&self) -> &Arc<dyn secrets::SecretStore> {
        &self.store
    }

    /// Hands the changed keys to the store, and the keys `config.json` still holds. A failure
    /// keeps the key in memory (usable), is reported once per entry, and is tried again with the
    /// next save and every 30 s. Returns whether a key left the file (the file needs writing).
    fn flush_secrets(&self, by: By) -> bool {
        let (left_file, stored) = self.flush_secrets_locked(by);
        // Told after the exchange with the store, so that they may use the settings again.
        for hook in stored {
            hook();
        }
        left_file
    }

    fn flush_secrets_locked(&self, by: By) -> (bool, Vec<SecretStored>) {
        let _io = self.store_lock.lock().unwrap();
        let (pending, in_file, unmoved) = {
            let state = self.state.lock().unwrap();
            // Looked at under the store's mutex: a saver that waited for it behind the close's own
            // exchange finds the settings closed.
            if !state.file.secrets.ready || (by == By::Saver && state.file.closed) {
                return (false, Vec::new());
            }
            let with_values = |entries: &std::collections::BTreeSet<String>| -> Vec<(String, Option<String>)> {
                entries.iter().map(|entry| (entry.clone(), self.secret_value(&state, entry))).collect()
            };
            (state.file.secrets.pending.clone(), with_values(&state.file.secrets.in_file), with_values(&state.file.secrets.unmoved))
        };
        let mut failures = Vec::new();
        let mut recovered = Vec::new();
        let mut stored = Vec::new();
        for (entry, value) in pending {
            let (operation, result) = match &value {
                Some(key) => ("write", secrets::write_verified(self.store.as_ref(), &entry, key)),
                None => ("delete", self.store.delete(&entry)),
            };
            let mut state = self.state.lock().unwrap();
            match result {
                Ok(()) => {
                    if state.file.secrets.pending.get(&entry) == Some(&value) {
                        state.file.secrets.pending.remove(&entry);
                        if value.is_some() {
                            stored.extend(state.file.secrets.on_stored.remove(&entry));
                        }
                    }
                    recovered.push(entry);
                }
                Err(error) => failures.push((operation, entry, error.as_str())),
            }
        }
        let mut left_file = false;
        for (entry, value) in in_file {
            let result = match &value {
                Some(key) => secrets::write_verified(self.store.as_ref(), &entry, key),
                None => Ok(()),
            };
            let mut state = self.state.lock().unwrap();
            match result {
                Ok(()) => {
                    left_file |= state.file.secrets.in_file.remove(&entry);
                    recovered.push(entry);
                }
                Err(error) => failures.push(("migrate", entry, error.as_str())),
            }
        }
        for (entry, value) in unmoved {
            let result = match &value {
                Some(key) => secrets::write_verified(self.store.as_ref(), &entry, key),
                // Gone from memory without a change (cannot happen): nothing to move.
                None => Ok(()),
            };
            let mut state = self.state.lock().unwrap();
            match result {
                Ok(()) => {
                    state.file.secrets.unmoved.remove(&entry);
                    recovered.push(entry);
                }
                Err(error) => failures.push(("migrate", entry, error.as_str())),
            }
        }
        self.secret_results(failures, recovered);
        (left_file, stored)
    }

    /// Keeps a key that is not a setting (the key of a translation catalog entry, #413) as a
    /// changed setting's key is kept (ADR-013): written to the store and read back now. When the
    /// store does not take it, the key stays in memory for this run ([`Config::secret`] gives
    /// it), the failure is reported once through the secret callback, and the write is tried
    /// again with every save, every 30 s and at close. The key is never written to a file.
    /// `on_stored` runs once the store holds it, now or with a later try.
    pub fn keep_secret(&self, entry: &str, value: &str, on_stored: SecretStored) -> Kept {
        {
            let mut state = self.state.lock().unwrap();
            state.file.secrets.pending.insert(entry.to_string(), Some(value.to_string()));
            state.file.secrets.on_stored.insert(entry.to_string(), on_stored);
        }
        self.flush_secrets(By::Caller);
        if self.secret_in_memory(entry) { Kept::InMemory } else { Kept::Stored }
    }

    /// Forgets a key given to [`Config::keep_secret`]: from memory now, and from the store now
    /// or, when the store does not answer, with the same tries as a deleted setting's key.
    pub fn forget_secret(&self, entry: &str) {
        {
            let mut state = self.state.lock().unwrap();
            state.file.secrets.pending.insert(entry.to_string(), None);
            state.file.secrets.on_stored.remove(entry);
        }
        self.flush_secrets(By::Caller);
    }

    /// Whether a key given to [`Config::keep_secret`] waits in memory for the store.
    pub fn secret_in_memory(&self, entry: &str) -> bool {
        matches!(self.state.lock().unwrap().file.secrets.pending.get(entry), Some(Some(_)))
    }

    /// The key of an entry that is not a setting: the one waiting in memory for the store, else
    /// the store's.
    pub fn secret(&self, entry: &str) -> Result<Option<String>, secrets::StoreError> {
        if let Some(waiting) = self.state.lock().unwrap().file.secrets.pending.get(entry) {
            return Ok(waiting.clone());
        }
        self.store.read(entry)
    }

    /// One catalog view probes only durable keys and stops after the first store failure.
    pub(crate) fn catalog_key_probe(&self) -> impl FnMut(&str) -> bool + '_ {
        let mut available = true;
        move |entry| {
            if !available {
                return false;
            }
            match self.store.read(entry) {
                Ok(key) => key.is_some(),
                Err(_) => {
                    available = false;
                    false
                }
            }
        }
    }

    /// The value of one entry in memory.
    fn secret_value(&self, state: &State, entry: &str) -> Option<String> {
        let name = secrets::SECRET_SETTINGS.iter().find(|name| entry == **name || entry.starts_with(&format!("{name}/")))?;
        secrets::entries(name, state.values.get(*name).unwrap_or(&Value::Null))
            .into_iter()
            .find(|(e, _)| e == entry)
            .and_then(|(_, value)| value)
    }

    /// Records what the store did: new failures are reported (or kept until someone listens),
    /// and a retry is due while anything is left.
    fn secret_results(&self, failures: Vec<(&'static str, String, &'static str)>, recovered: Vec<String>) {
        let mut state = self.state.lock().unwrap();
        for entry in &recovered {
            state.file.secrets.reported.remove(entry);
        }
        let mut fresh: Vec<(&'static str, String, &'static str)> = Vec::new();
        for (operation, entry, reason) in failures {
            if state.file.secrets.reported.insert(entry.clone()) {
                fresh.push((operation, entry, reason));
            }
        }
        if state.file.secrets.left() && state.file.retry_due.is_none() {
            state.file.retry_due = Some(Instant::now() + SAVE_RETRY);
        }
        let callback = state.file.secrets.on_failed.clone();
        if callback.is_none() {
            state.file.secrets.unreported.extend(fresh);
            return;
        }
        drop(state);
        self.wake.notify_all();
        if let Some(callback) = callback {
            report_secret_failures(&callback, fresh);
        }
    }

    /// Where failures of the key store are reported; failures found before (while reading the
    /// settings) are reported now.
    pub fn set_secret_callback(&self, on_failed: SecretFailed) {
        let pending = {
            let mut state = self.state.lock().unwrap();
            state.file.secrets.on_failed = Some(on_failed.clone());
            std::mem::take(&mut state.file.secrets.unreported)
        };
        report_secret_failures(&on_failed, pending);
    }

    /// Reads the keys at start-up: keys in `config.json` move to the store (written and read
    /// back), and the store fills in the keys the file does not have.
    fn load_secrets(&self) {
        let _io = self.store_lock.lock().unwrap();
        let mut failures = Vec::new();
        let mut in_file = Vec::new();
        for name in secrets::SECRET_SETTINGS {
            let current = self.get(name);
            for (entry, value) in secrets::entries(name, &current) {
                match value {
                    Some(key) => {
                        if let Err(error) = secrets::write_verified(self.store.as_ref(), &entry, &key) {
                            failures.push(("migrate", entry.clone(), error.as_str()));
                            in_file.push(entry);
                        }
                    }
                    None => match self.store.read(&entry) {
                        Ok(Some(key)) => {
                            let mut state = self.state.lock().unwrap();
                            let value = secrets::with_entry(name, state.values.get(name).unwrap_or(&Value::Null), &entry, Some(&key));
                            Self::store(&mut state, name, value);
                        }
                        Ok(None) => {}
                        Err(error) => failures.push(("read", entry, error.as_str())),
                    },
                }
            }
        }
        // Keys the store found only in its older place (`secrets.json`) move now, one at a time:
        // written, read back, and only then removed from there. One that does not move stays
        // where it is, works for the run, and is tried again with every save.
        let mut unmoved = Vec::new();
        for entry in self.store.take_unmoved() {
            let value = {
                let state = self.state.lock().unwrap();
                self.secret_value(&state, &entry)
            };
            let Some(key) = value else { continue };
            if let Err(error) = secrets::write_verified(self.store.as_ref(), &entry, &key) {
                failures.push(("migrate", entry.clone(), error.as_str()));
                unmoved.push(entry);
            }
        }
        let mut state = self.state.lock().unwrap();
        state.file.secrets.in_file.extend(in_file);
        state.file.secrets.unmoved.extend(unmoved);
        for (operation, entry, _) in &failures {
            if *operation == "migrate" {
                // Tried again with every save: reported once until it succeeds.
                state.file.secrets.reported.insert(entry.clone());
            }
        }
        state.file.secrets.unreported.extend(failures);
        state.file.secrets.ready = true;
        // Tried again even when `config.json` cannot be saved this run.
        if state.file.secrets.left() && state.file.retry_due.is_none() {
            state.file.retry_due = Some(Instant::now() + SAVE_RETRY);
        }
    }

    /// Hands changed keys to the store now, so that a key is kept before the request answers.
    pub(super) fn flush_changed_secrets(&self) {
        if !self.state.lock().unwrap().file.secrets.pending.is_empty() {
            self.flush_secrets(By::Caller);
        }
    }

    pub(super) fn schedule_save(&self, immediate: bool) {
        {
            let mut state = self.state.lock().unwrap();
            if !state.file.loaded {
                return;
            }
            // Counted also once the settings are closed: no save of it is to come then, and
            // `Config::holds_unsaved_change` tells whoever ends the run.
            state.file.changes += 1;
            if state.file.closed {
                return;
            }
            state.file.save_due = if immediate { None } else { Some(Instant::now() + DEBOUNCE) };
        }
        if immediate {
            self.save_now();
        } else {
            self.wake.notify_all();
        }
    }

    pub(super) fn saver(config: std::sync::Weak<Config>) {
        loop {
            let Some(this) = config.upgrade() else { return };
            let mut state = this.state.lock().unwrap();
            if state.file.closed {
                return;
            }
            let due = [state.file.save_due, state.file.retry_due].into_iter().flatten().min();
            let now = Instant::now();
            match due {
                Some(due) if due <= now => {
                    if state.file.save_due.is_some_and(|d| d <= now) {
                        state.file.save_due = None;
                    }
                    if state.file.retry_due.is_some_and(|d| d <= now) {
                        state.file.retry_due = None;
                    }
                    drop(state);
                    this.save_due();
                }
                Some(due) => {
                    let wait = (due - now).min(Duration::from_millis(500));
                    let _ = this.wake.wait_timeout(state, wait).unwrap();
                }
                None => {
                    let _ = this.wake.wait_timeout(state, Duration::from_millis(500)).unwrap();
                }
            }
        }
    }

    // Keep sampling overrides found in imported files on disk only. They have
    // never been ASTAROT controls, and PDD rejects even explicit defaults.
    fn sampling_override(key: &str) -> bool {
        let name = key.strip_prefix("japanese_").or_else(|| key.strip_prefix("multilingual_")).unwrap_or(key);
        matches!(name, "steps" | "guidance" | "guidance_scale" | "cfg_scale" | "cfg_scale_text" | "cfg_scale_speaker"
            | "cfg_scale_instructions" | "cfg_scale_voice_caption" | "cfg_scale_tag" | "cfg_guidance_mode"
            | "cfg_min_t" | "cfg_max_t" | "cfg_min_t_voice_caption" | "cfg_min_t_instructions" | "cfg_min_t_tag")
    }

    /// The saved values, in the file's order, then the keys this version does not know.
    fn snapshot(&self, state: &State) -> Map<String, Value> {
        let mut snapshot: Map<String, Value> = self
            .keys
            .iter()
            .filter(|k| k.serialize && !k.readonly)
            .filter_map(|k| {
                let value = state.values.get(k.name).cloned().unwrap_or(Value::Null);
                if secrets::SECRET_SETTINGS.contains(&k.name) {
                    // Only keys the store has not taken yet; none at all once it has them.
                    return secrets::file_value(k.name, &value, &state.file.secrets.in_file).map(|v| (k.name.to_string(), v));
                }
                // A newer version's value this one cannot use goes back as it was.
                if let Some(kept) = state.file.newer.get(k.name) {
                    return Some((k.name.to_string(), kept.clone()));
                }
                if k.name == "DIRECT_VOICE_SETTINGS" {
                    // Readable by 0.4 while the new choices are unchanged.
                    return Some((k.name.to_string(), super::voice_settings::file_direct(&value)));
                }
                if k.name == "VOICE_SETTINGS" {
                    // Readable by 0.5 while the new engine readings are unchanged.
                    let mut voice = super::voice_settings::file_voice(&value);
                    if let (Some(fields), Some(saved)) = (voice.as_object_mut(), state.file.saved.get(k.name).and_then(Value::as_object)) {
                        fields.extend(saved.iter().filter(|(k, _)| Self::sampling_override(k)).map(|(k, v)| (k.clone(), v.clone())));
                    }
                    return Some((k.name.to_string(), voice));
                }
                Some((k.name.to_string(), value))
            })
            .collect();
        // The mark goes after this version's keys, the keys it does not know after it.
        if !state.file.newest_saving_version.is_empty() {
            snapshot.insert(NEWEST_SAVING_VERSION.into(), Value::String(state.file.newest_saving_version.clone()));
        }
        snapshot.extend(state.file.unknown.iter().map(|(key, value)| (key.clone(), value.clone())));
        snapshot
    }

    /// Writes `config.json` now (`saveConfigToFile`), after handing changed keys to the store.
    pub fn save_now(&self) {
        self.save(false);
    }

    /// Writes `config.json` now and returns the synchronous persistence outcome without changing
    /// [`Config::save_now`]'s existing signature. The caller hears of any failure, so another
    /// writer at work counts as one at once.
    pub fn try_save_now(&self) -> SaveOutcome {
        self.flush_secrets_left(By::Caller);
        let _file = self.file_lock.lock().unwrap();
        self.save_locked(false, Busy::Fails)
    }

    /// The start-up save: as [`Config::save_now`], but the file is left alone when it already
    /// holds what would be written (#560). Starting a version then does not rewrite the file of
    /// another one, and does not touch it at all when nothing changed. On Unix a file others may
    /// read is written anyway, so that it becomes the owner's only.
    fn save_if_changed(&self) {
        self.save(true);
    }

    fn save(&self, only_if_changed: bool) {
        self.flush_secrets_left(By::Caller);
        let _file = self.file_lock.lock().unwrap();
        let _ = self.save_locked(only_if_changed, Busy::Waits);
    }

    /// The saver's save of what is due, unless the settings are closed. [`Config::close`] closes
    /// them under the file's mutex: a save that finds them open is over before the close returns,
    /// and one that finds them closed writes nothing. Nor does it start an exchange with the
    /// store once they are closed ([`By::Saver`]).
    fn save_due(&self) {
        self.flush_secrets_left(By::Saver);
        let _file = self.file_lock.lock().unwrap();
        if !self.state.lock().unwrap().file.closed {
            let _ = self.save_locked(false, Busy::Waits);
        }
    }

    fn flush_secrets_left(&self, by: By) {
        let has_secrets = self.state.lock().unwrap().file.secrets.left();
        if has_secrets {
            self.flush_secrets(by);
        }
    }

    /// Writes the file; the caller holds the file's mutex.
    fn save_locked(&self, only_if_changed: bool, busy: Busy) -> SaveOutcome {
        let (snapshot, changes) = {
            let state = self.state.lock().unwrap();
            if !state.file.loaded {
                return SaveOutcome::LoadBlocked;
            }
            let snapshot = self.snapshot(&state);
            // The comparison is by keys and values; the order of the keys does not matter.
            if only_if_changed && snapshot == state.file.saved && owner_only(&self.path()) {
                return SaveOutcome::Saved;
            }
            // The changes this snapshot holds: one made while the file is written is not among them.
            (snapshot, state.file.changes)
        };
        let result = write_config(&self.path(), &Value::Object(snapshot));
        let mut state = self.state.lock().unwrap();
        let found_busy = matches!(&result, Err(error) if error.kind() == io::ErrorKind::WouldBlock);
        if !found_busy && state.file.busy_since.take().is_some() {
            // That wait was for the other writer. A failure has a longer one of its own.
            state.file.retry_due = None;
        }
        match result {
            Ok(()) => {
                let recovered = state.file.save_failed;
                state.file.save_failed = false;
                state.file.failure_reason = None;
                state.file.changes_saved = state.file.changes_saved.max(changes);
                // Keys the store has not taken are tried again.
                state.file.retry_due = state.file.secrets.left().then(|| Instant::now() + SAVE_RETRY);
                let callback = state.file.on_recovered.clone();
                drop(state);
                if recovered {
                    if let Some(callback) = callback {
                        callback();
                    }
                }
                SaveOutcome::Saved
            }
            Err(error) => {
                let reason = failure_reason(&error);
                let now = Instant::now();
                // Closed settings have no saver left to make the save again.
                if found_busy && busy == Busy::Waits && !state.file.closed && now.duration_since(*state.file.busy_since.get_or_insert(now)) < BUSY_UNTOLD {
                    state.file.retry_due = Some(now + BUSY_RETRY);
                    drop(state);
                    self.wake.notify_all();
                } else {
                    self.failed(state, reason, true);
                }
                SaveOutcome::Failed { reason: reason.to_string() }
            }
        }
    }

    fn failed(&self, mut state: MutexGuard<'_, State>, reason: &str, retry: bool) {
        let first = !state.file.save_failed;
        state.file.save_failed = true;
        state.file.failure_reason = Some(reason.to_string());
        if retry && state.file.retry_due.is_none() {
            state.file.retry_due = Some(Instant::now() + SAVE_RETRY);
        }
        let callback = state.file.on_failed.clone();
        drop(state);
        self.wake.notify_all();
        if first {
            if let Some(callback) = callback {
                let path = self.path();
                let reason = reason.to_string();
                std::thread::spawn(move || callback(&reason, &path));
            }
        }
    }

    /// Where failed and recovered saves are reported; a failure before this call is reported now.
    /// Only the core calls this: a second call takes the place of the first.
    pub(crate) fn set_save_callbacks(&self, on_failed: SaveFailed, on_recovered: SaveRecovered) {
        let pending = {
            let mut state = self.state.lock().unwrap();
            state.file.on_failed = Some(on_failed.clone());
            state.file.on_recovered = Some(on_recovered);
            state.file.save_failed.then(|| state.file.failure_reason.clone()).flatten()
        };
        if let Some(reason) = pending {
            on_failed(&reason, &self.path());
        }
    }

    /// Whether a change is not where it is kept yet:
    ///
    /// - a setting not in the file: its save is still to come, failed, or will not come because
    ///   the settings were closed before the change ([`Config::close`]). The last save having
    ///   failed or found another writer at work counts by itself, whatever it was to write. Not
    ///   counted while the file could not be read, as nothing is saved then.
    /// - a key not in the store: one the store did not take or did not delete, or one still to
    ///   move there. The store is tried again with every save, also while the file cannot be
    ///   saved, and no longer by itself once the settings are closed.
    ///
    /// For whoever ends the run: [`Config::try_save_now`] writes what is left. A change stored
    /// while a save was writing may count as unsaved though that save held it; saving once more
    /// is harmless.
    pub fn holds_unsaved_change(&self) -> bool {
        let state = self.state.lock().unwrap();
        let file = &state.file;
        // A save that failed, or that another writer holds up, leaves the file behind also when no
        // setting changed: a key the store took since is still in it.
        file.secrets.left() || (file.loaded && (file.save_failed || file.busy_since.is_some() || file.changes != file.changes_saved))
    }

    /// Stops the saver and saves what is pending. The settings are closed first, under the file's
    /// mutex: a save the saver was writing is over then, and from then on the saver starts no
    /// write of the file and no exchange with the store ([`Config::save_due`]). The close itself
    /// then saves what is left and tries the store with the keys that wait. A key the saver was
    /// handing over at that moment waits until the store has answered, so the close's own try
    /// comes after it, and the saver writes or deletes nothing in the store once the close has
    /// returned. What the saver does with the store's answer (the `on_stored` hooks, the report
    /// of a failure) may still run after that. A save a caller asks for still writes, and still
    /// hands keys over.
    pub fn close(&self) {
        {
            let _file = self.file_lock.lock().unwrap();
            self.state.lock().unwrap().file.closed = true;
        }
        self.wake.notify_all();
        let pending = {
            let state = self.state.lock().unwrap();
            state.file.save_due.is_some() || state.file.retry_due.is_some()
        };
        if pending || self.holds_unsaved_change() {
            self.save_now();
        }
    }

    pub(super) fn load(
        &self,
        quick_chat_default: Option<fn(&Value) -> Option<Value>>,
        linux_locale_language: Option<&'static str>,
    ) {
        {
            let mut state = self.state.lock().unwrap();
            state.file.loaded = false;
            state.file.loading = true;
        }
        let result = self.read_file();
        match result {
            Ok(data) => {
                self.apply_saved(data, linux_locale_language);
                if let Some(default) = quick_chat_default {
                    self.migrate_quick_chat_hotkey(default);
                }
                // The store takes the file's keys before the file is written without them.
                self.load_secrets();
                let mut state = self.state.lock().unwrap();
                state.file.loading = false;
                state.file.loaded = true;
                drop(state);
                self.save_if_changed();
            }
            Err(_) => {
                // The file stays as it is; the keys in the store are still used.
                self.load_secrets();
                let mut state = self.state.lock().unwrap();
                state.file.loading = false;
                // A read or preservation failure is not repaired by writing again.
                self.failed(state, "load_failed", false);
            }
        }
    }

    /// The saved object, `{}` for a missing file, or the error that blocks saving.
    fn read_file(&self) -> io::Result<Map<String, Value>> {
        let path = self.path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // A dangling link is not "no file": leave it alone and do not write.
                if fs::symlink_metadata(&path).is_ok() {
                    return Err(error);
                }
                return Ok(Map::new());
            }
            Err(error) => return Err(error),
        };
        // As Python's json.load: a byte order mark makes the file unreadable too.
        let parsed = std::str::from_utf8(&bytes).ok().and_then(|text| serde_json::from_str::<Value>(text).ok());
        match parsed {
            Some(Value::Object(object)) => Ok(object),
            _ => {
                let backup = self.move_aside(&path)?;
                let callback = {
                    let mut state = self.state.lock().unwrap();
                    state.file.unreadable_backup = Some(backup.clone());
                    state.file.on_unreadable_backup.clone()
                };
                if let Some(callback) = callback {
                    callback(&backup);
                }
                Ok(Map::new())
            }
        }
    }

    fn move_aside(&self, path: &Path) -> io::Result<PathBuf> {
        let stamp = local_stamp();
        let directory = path.parent().unwrap_or(Path::new("."));
        for _ in 0..16 {
            let backup = directory.join(format!("config.json.unreadable-{stamp}-{}", random_suffix()));
            if OpenOptions::new().write(true).create_new(true).open(&backup).is_ok() {
                return match fs::rename(path, &backup) {
                    Ok(()) => Ok(backup),
                    Err(error) => {
                        let _ = fs::remove_file(&backup);
                        Err(error)
                    }
                };
            }
        }
        Err(io::Error::other("no free backup name"))
    }

    /// `_loadConfig` after the file was read.
    fn apply_saved(&self, mut data: Map<String, Value>, linux_locale_language: Option<&'static str>) {
        let saved = data.clone();
        self.state.lock().unwrap().file.saved = data.clone();
        // Normalize the old display name before the lowercase preset ID check.
        if let Some(id) = data.get_mut("THEME").and_then(|theme| theme.get_mut("preset"))
            && matches!(id.as_str(), Some("Paper" | "Diurnal"))
        {
            *id = json!("paper");
        }
        if let Some(voice) = data.get_mut("VOICE_SETTINGS").and_then(Value::as_object_mut) {
            voice.retain(|key, _| !Self::sampling_override(key));
        }
        if !data.contains_key("OCR_VR_CAPTURE_REGION") {
            data.insert("OCR_VR_CAPTURE_REGION".into(), json!({ "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 }));
        }
        let mut invalid_urls = Vec::new();
        let mut unknown = Map::new();
        let mut newer = Map::new();
        // A file a newer version saved keeps that version's values this one cannot use (#560).
        let marked = data.get(NEWEST_SAVING_VERSION).and_then(Value::as_str).map(str::to_string);
        let from_newer = marked.as_deref().is_some_and(|v| version_newer(v, &self.env.version));
        for (key, value) in &data {
            if key == NEWEST_SAVING_VERSION {
                continue;
            }
            if crate::net_policy::CUSTOM_URL_KEYS.contains(&key.as_str()) && !crate::net_policy::valid_saved_api_url(value) {
                // Empty turns the lookup off; a saved key never moves to another host.
                self.put_loading(key, json!(""));
                invalid_urls.push(key.clone());
                continue;
            }
            if key == "UI_LANGUAGE" && value.as_str().is_some_and(|v| RETIRED_UI_LANGUAGES.contains(&v)) {
                continue;
            }
            // The retired engines and empty/whitespace values load as none: the user chooses
            // again, as on a first start. Up to 0.5 a saved Whisper moved to speech.cpp instead
            // (#288); on Linux, `migrate_linux_transcription_engine` restores `"SpeechCpp"` only
            // when working local realtime ASR settings are already configured.
            if key == "SELECTED_TRANSCRIPTION_ENGINE"
                && (value.as_str().is_some_and(|v| v.trim().is_empty())
                    || [crate::languages::RETIRED_WHISPER_ENGINE, crate::languages::RETIRED_GOOGLE_ENGINE]
                        .iter()
                        .any(|retired| value.as_str() == Some(retired)))
            {
                continue;
            }
            let Some(definition) = self.key(key) else {
                // Not used, but kept for the version that wrote it (#560).
                if !RETIRED_KEYS.contains(&key.as_str()) {
                    unknown.insert(key.clone(), value.clone());
                }
                continue;
            };
            if definition.readonly || !definition.serialize {
                continue;
            }
            let mut state = self.state.lock().unwrap();
            match self.check(&state, key, value) {
                Ok(stored) => Self::store(&mut state, key, stored),
                Err(_) if from_newer => {
                    newer.insert(key.clone(), saved[key].clone());
                }
                Err(_) => {}
            }
        }
        {
            let mut state = self.state.lock().unwrap();
            state.file.invalid_saved_api_urls = invalid_urls;
            state.file.unknown = unknown;
            state.file.newer = newer;
            state.file.newest_saving_version = if is_recordable_version(&self.env.version) {
                if from_newer {
                    marked.unwrap_or_default()
                } else {
                    self.env.version.clone()
                }
            } else {
                // Placeholder/dev version (e.g. "0.0.0"): preserve an existing valid mark
                // untouched, and never stamp "0.0.0" into a file without one.
                marked.filter(|v| is_recordable_version(v)).unwrap_or_default()
            };
        }
        self.migrate_usage_presets(&saved);
        self.migrate_first_run_setup_auto_open(&saved);
        self.migrate_speech_servers(&saved);
        self.migrate_realtime_server(&saved);
        self.migrate_linux_transcription_engine(&saved);
        // The update channel the user chose stays (#466); until a choice it follows the running
        // version, as it always did: a beta build is on the beta channel.
        if !self.read(super::keys::RELEASE_CHANNEL_CHOSEN) {
            let channel = if ["-beta", "-rc"].iter().any(|m| self.env.version.contains(m)) { "beta" } else { "stable" };
            self.put_loading("SELECTED_RELEASE_CHANNEL", json!(channel));
        }
        self.apply_linux_locale_language(&saved, linux_locale_language);
        self.apply_installer_language();
    }

    /// Save the decision and the binding together, before the first UI snapshot. Clearing a
    /// shortcut or freeing a conflicting key later must never cause another assignment.
    fn migrate_quick_chat_hotkey(&self, default: fn(&Value) -> Option<Value>) {
        if self.read(super::keys::QUICK_CHAT_HOTKEY_MIGRATED) {
            return;
        }
        // Preserved values take precedence on save. Never assign a shortcut if we cannot
        // save both the table and the marker. Only a readable marker can record an edit.
        {
            let mut state = self.state.lock().unwrap();
            if state.file.newer.contains_key("QUICK_CHAT_HOTKEY_MIGRATED") {
                return;
            }
            if state.file.newer.contains_key("HOTKEYS") {
                state.file.quick_chat_migration_deferred = true;
                return;
            }
        }
        let keys = self.hotkey_bindings();
        if keys["open_quick_chat"].is_null() && let Some(chord) = default(&keys) {
            self.set_loading("HOTKEYS", json!({ "open_quick_chat": chord }));
        }
        self.put_loading("QUICK_CHAT_HOTKEY_MIGRATED", json!(true));
    }

    fn put_loading(&self, name: &str, value: Value) {
        Self::store(&mut self.state.lock().unwrap(), name, value);
    }

    fn set_loading(&self, name: &str, value: Value) {
        let mut state = self.state.lock().unwrap();
        if let Ok(stored) = self.check(&state, name, &value) {
            Self::store(&mut state, name, stored);
        }
    }

    /// The usage presets came in a later version (#554). Someone who updates keeps seeing every
    /// feature, as before; a new install (nothing saved) keeps the default, translation in both
    /// environments. A file that could not be read loads as nothing saved, so it counts as a new
    /// install.
    ///
    /// The presets got two axes in #1569 (where the app is used, `USAGE_ENVIRONMENT`, and what for,
    /// `USAGE_PRESETS`) and new purposes. A file saved before has presets but no environment, or
    /// names a retired preset (an older version that opened a newer file keeps its environment):
    /// each preset it names maps to purposes that show every switch and page the preset showed
    /// ([`FIRST_USAGE_PRESETS`], decision ★5 (a) of the design), and the environment stays at the
    /// default, both. Nothing that was shown goes away.
    fn migrate_usage_presets(&self, saved: &Map<String, Value>) {
        if saved.is_empty() {
            return;
        }
        let Some(presets) = saved.get("USAGE_PRESETS") else {
            self.set_loading("USAGE_PRESETS", json!(["all"]));
            return;
        };
        let names: Vec<&str> = presets.as_array().map(|ids| ids.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let retired = names.iter().any(|name| RETIRED_USAGE_PRESETS.contains(name));
        if saved.contains_key("USAGE_ENVIRONMENT") && !retired {
            return;
        }
        let mapped: Vec<&str> = names
            .iter()
            .filter_map(|name| FIRST_USAGE_PRESETS.iter().find(|(first, _)| first == name))
            .flat_map(|(_, purposes)| purposes.iter().copied())
            .collect();
        // The check keeps each purpose once, in its order, and "all" alone. A list that named no
        // preset this version knew keeps the default.
        if !mapped.is_empty() {
            self.set_loading("USAGE_PRESETS", json!(mapped));
        }
    }

    /// The first-run setup opens by itself once on a new install (#1572). Someone who updates has
    /// used the app already: a saved file without the key keeps it off, as it was (#935). A file
    /// that could not be read loads as nothing saved, so it counts as a new install.
    fn migrate_first_run_setup_auto_open(&self, saved: &Map<String, Value>) {
        if !saved.is_empty() && !saved.get("WORKFLOW_CARD_DISMISSED").is_some_and(Value::is_boolean) {
            self.set_loading("WORKFLOW_CARD_DISMISSED", json!(true));
        }
        if !saved.is_empty() && !saved.contains_key("FIRST_RUN_SETUP_AUTO_OPEN") {
            self.set_loading("FIRST_RUN_SETUP_AUTO_OPEN", json!(false));
        }
    }

    /// `_migrateSpeechServers`: new settings speak through the bundled server (#566). Before that a
    /// missing choice meant the external server (Japanese at `http://127.0.0.1:8080`), so a saved
    /// file whose speech settings do not name a server for a role keeps the external server for it:
    /// an update does not move anyone off a server they run. Nothing saved, or a file that could not
    /// be read, is a new install and stays on the bundled server.
    fn migrate_speech_servers(&self, saved: &Map<String, Value>) {
        if saved.is_empty() {
            return;
        }
        let named = |field: &str| saved.get("VOICE_SETTINGS").and_then(Value::as_object).is_some_and(|voice| voice.contains_key(field));
        let mut voice = self.get("VOICE_SETTINGS");
        let mut changed = false;
        for field in ["japanese_server", "multilingual_server"] {
            if !named(field) {
                voice[field] = json!("external");
                changed = true;
            }
        }
        if changed {
            self.set_loading("VOICE_SETTINGS", voice);
        }
    }

    /// New settings recognize through the bundled server (#1266), as they speak through it
    /// (#566). Before that the default was the external server, and a saved realtime choice
    /// without a server read as external: a saved file keeps the external server unless it chose
    /// the bundled one itself, so an update does not move anyone off a server they run. Nothing
    /// saved, or a file that could not be read, is a new install and stays on the bundled server.
    fn migrate_realtime_server(&self, saved: &Map<String, Value>) {
        if saved.is_empty() {
            return;
        }
        let chose_bundled = saved.get("REALTIME_ASR_SETTINGS").and_then(|realtime| realtime.get("server")).and_then(Value::as_str) == Some("bundled");
        let mut realtime = self.get("REALTIME_ASR_SETTINGS");
        if !chose_bundled && realtime["server"] == "bundled" {
            realtime["server"] = json!("external");
            self.set_loading("REALTIME_ASR_SETTINGS", realtime);
        }
    }

    /// On Linux, backfill `SELECTED_TRANSCRIPTION_ENGINE` to `"SpeechCpp"` when an existing
    /// saved profile has no engine selected (null, empty, whitespace, or retired `Google`/`Whisper`)
    /// yet already carries working realtime ASR settings (decision 421-1, Option A).
    ///
    /// Previously, Linux realtime toggles ignored `SELECTED_TRANSCRIPTION_ENGINE`, so working
    /// profiles could stay unset after `/run/apply_user_model`, manual server/model setup, a
    /// failed engine selection on catalog apply, or retired `Google`/`Whisper` upgrades. Narrowing
    /// the backfill to active bundled `asr.{model, vad_model}` or active external local URL +
    /// model keeps those profiles working while leaving empty/incomplete profiles unselected
    /// (`asr_engine`). Windows profiles are never backfilled here.
    fn migrate_linux_transcription_engine(&self, saved: &Map<String, Value>) {
        if self.env.platform != super::Platform::Linux || saved.is_empty() {
            return;
        }
        if self.state.lock().unwrap().file.newer.contains_key("SELECTED_TRANSCRIPTION_ENGINE") {
            return;
        }
        // Only backfill when the raw saved value itself was absent, null, empty/whitespace, or a
        // retired engine (`Google` / `Whisper`). Unknown engine names (e.g. from an unmarked
        // future version or typo) rejected by validation must stay unselected rather than being
        // overwritten with `SpeechCpp`.
        let eligible_raw = match saved.get("SELECTED_TRANSCRIPTION_ENGINE") {
            None | Some(Value::Null) => true,
            Some(Value::String(value)) => {
                value.trim().is_empty()
                    || value == crate::languages::RETIRED_WHISPER_ENGINE
                    || value == crate::languages::RETIRED_GOOGLE_ENGINE
            }
            Some(_) => false,
        };
        if !eligible_raw {
            return;
        }
        let current = self.get("SELECTED_TRANSCRIPTION_ENGINE");
        if current.as_str().is_some_and(|value| !value.trim().is_empty()) {
            return;
        }
        let realtime = self.read(super::keys::REALTIME_ASR_SETTINGS);
        let has_working_asr = if realtime.bundled() {
            let servers = self.read(super::keys::SPEECH_SERVER_SETTINGS);
            let asr = servers.profile(astarot_speech_server::settings::Profile::Asr);
            !asr.model.trim().is_empty() && !asr.vad_model.trim().is_empty()
        } else {
            astarot_transcription::speechcpp::local_url(&realtime.base_url).is_some()
                && !realtime.model.trim().is_empty()
        };
        if has_working_asr {
            self.set_loading("SELECTED_TRANSCRIPTION_ENGINE", json!(crate::languages::LOCAL_SPEECH_ENGINE));
        }
    }

    /// On a fresh Linux profile (no saved `config.json`), infer the initial `UI_LANGUAGE` from
    /// `LC_MESSAGES` then `LANG`, falling back to `"en"` when unrecognized. Existing profiles
    /// keep their saved language untouched.
    fn apply_linux_locale_language(&self, saved: &Map<String, Value>, override_language: Option<&'static str>) {
        if self.env.platform != super::Platform::Linux || !saved.is_empty() {
            return;
        }
        let language = override_language.unwrap_or_else(linux_ui_language_from_env);
        if language != "en" {
            self.set_loading("UI_LANGUAGE", json!(language));
        }
    }

    /// The UI language the installer chose, written as a plain marker next to the app; used once.
    fn apply_installer_language(&self) {
        let marker = self.env.app_dir.join("installer_language.txt");
        if !marker.is_file() {
            return;
        }
        if let Ok(text) = fs::read_to_string(&marker) {
            let language = text.trim();
            if ["en", "ja"].contains(&language) {
                self.set_loading("UI_LANGUAGE", json!(language));
            }
        }
        let _ = fs::remove_file(&marker);
    }
}

impl Drop for Config {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.file.closed = true;
        }
        self.wake.notify_all();
    }
}

/// Infers a supported UI language tag (`"ja"` or `"en"`) from POSIX locale environment values.
///
/// Precedence:
/// 1. `LC_MESSAGES` when present and non-empty (after trimming whitespace).
/// 2. `LANG` when present and non-empty (after trimming whitespace).
/// 3. `"en"` otherwise.
///
/// A locale string such as `ja_JP.UTF-8@euro` or `ja-JP` is stripped at `@`, then `.`, then split
/// at `_` or `-` to obtain the lowercase primary language subtag. `"ja"` maps to `"ja"`; `"en"`,
/// `"c"`, `"posix"`, and any unsupported or malformed value fall back to `"en"`.
pub fn infer_linux_ui_language(lc_messages: Option<&str>, lang: Option<&str>) -> &'static str {
    let raw = [lc_messages, lang]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty());
    let Some(raw) = raw else {
        return "en";
    };
    let without_modifier = raw.split('@').next().unwrap_or(raw);
    let without_codeset = without_modifier.split('.').next().unwrap_or(without_modifier);
    let primary = without_codeset
        .split(['_', '-'])
        .next()
        .unwrap_or(without_codeset)
        .trim();
    if primary.eq_ignore_ascii_case("ja") {
        "ja"
    } else {
        "en"
    }
}

/// Reads `LC_MESSAGES` and `LANG` from the process environment and maps them with
/// [`infer_linux_ui_language`].
pub fn linux_ui_language_from_env() -> &'static str {
    let lc_messages = std::env::var("LC_MESSAGES").ok();
    let lang = std::env::var("LANG").ok();
    infer_linux_ui_language(lc_messages.as_deref(), lang.as_deref())
}

pub(super) fn local_stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// `json.dump(value, indent=4, ensure_ascii=False)`.
pub fn to_python_json(value: &Value) -> String {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    serde::Serialize::serialize(value, &mut serializer).expect("writing to memory does not fail");
    String::from_utf8(out).expect("serde_json writes UTF-8")
}

/// Whether only the owner may read the file, as [`write_config`] leaves it. Only Unix is checked:
/// elsewhere the file keeps the folder's permissions however it is written.
fn owner_only(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o077 == 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

/// Writes the file under the shared lock, through a fresh temporary file and a rename.
///
/// A save that another program may refuse only for a moment is made again: nothing does that for
/// the save at exit, and the last changes would be lost.
pub(crate) fn write_config(path: &Path, value: &Value) -> io::Result<()> {
    retry_held_open(path, || {
        let _lock = lock::FileLock::for_save(&path.with_file_name("config.json.lock"))?;
        replace_locked(path, value)
    })
}

/// Makes `save` again while another program may have `path` open ([`may_be_held_open`]). `save`
/// takes the lock of the settings folder for itself, so that the lock is free between the tries:
/// the microphone caption permission is withdrawn under it.
pub(crate) fn retry_held_open(path: &Path, mut save: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut retries = HELD_OPEN_RETRIES;
    loop {
        match save() {
            Err(error) if retries > 0 && may_be_held_open(&error, path) => {
                retries -= 1;
                #[cfg(all(test, windows))]
                REFUSED.lock().unwrap().push(path.into());
                std::thread::sleep(HELD_OPEN_WAIT);
            }
            result => return result,
        }
    }
}

/// Whether `path` could not be replaced because, as far as the error tells, a program has it open,
/// as virus scanners and backups do for a moment. Only Windows refuses that
/// (`ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`). It says the first of a missing permission
/// too, which cannot be told apart, and of a folder and a read-only file, which can.
fn may_be_held_open(error: &io::Error, path: &Path) -> bool {
    cfg!(windows)
        && matches!(error.raw_os_error(), Some(5 | 32))
        && !fs::metadata(path).is_ok_and(|kept| kept.is_dir() || kept.permissions().readonly())
}

/// Delete only the original document under the same lock as a save.
pub(crate) fn delete_project(path: &Path, expected: &Value) -> io::Result<()> {
    let _lock = lock::FileLock::for_save(&path.with_file_name("config.json.lock"))?;
    if super::project_file::read(path)? != *expected {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::remove_file(path)
}

/// Compare and replace under the same cross-process lock as the temporary file.
pub(crate) fn write_project(path: &Path, expected: Option<&Value>, value: &Value) -> io::Result<()> {
    write_project_checked(path, expected, value, || Ok(()))
}

pub(crate) fn write_project_checked<E: From<io::Error>>(
    path: &Path,
    expected: Option<&Value>,
    value: &Value,
    check: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    let _lock = lock::FileLock::for_save(&path.with_file_name("config.json.lock"))?;
    let actual = match super::project_file::read(path) {
        Ok(data) => Some(data),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    if actual.as_ref() != expected {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
    }
    check()?;
    Ok(replace_locked(path, value)?)
}

/// Repair only the malformed bytes seen by the permission screen. Keep the original
/// in place until atomic replacement, since a missing decision allows direct recognition.
pub(crate) fn repair_caption_permission(path: &Path, expected: &[u8], value: &Value) -> io::Result<()> {
    let _lock = lock::FileLock::for_save(&path.with_file_name("config.json.lock"))?;
    let bytes = super::project_file::read_bytes(path)?;
    if bytes != expected || super::project_file::parse_json(&bytes).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let backup = path.with_extension(format!("json.unreadable-{}-{}", local_stamp(), random_suffix()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(backup)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    replace_locked(path, value)
}

fn replace_locked(path: &Path, value: &Value) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    remove_leftover_temporaries(path);
    let text = to_python_json(value);
    let (temporary, mut file) = loop {
        let candidate = directory.join(format!("config.json.{}.tmp", random_suffix()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // Owner only, as Python wrote it (`docs/spec/cross-cutting.md`).
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let written = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    } else {
        sync_directory(directory);
    }
    written
}

#[cfg(test)]
mod leftover_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_save_removes_the_temporary_files_a_stopped_save_left_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let left = dir.path().join("config.json.0123456789ab.tmp");
        fs::write(&left, "{\"ENABLE_TRANSLATION\": tr").unwrap();
        // Not a save's own name: another length or file, or (where names keep their case; on
        // Windows it would be the leftover itself) another case.
        let mut kept = vec!["config.json.0123.tmp", "config.json.0123456789ab.tmp.bak", "other.json.0123456789ab.tmp", "config.json.before-migration-3"];
        if !cfg!(windows) {
            kept.push("config.json.0123456789AB.tmp");
        }
        for name in kept.iter().copied() {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        // A folder, or a link, by a save's name is not a leftover of one.
        fs::create_dir(dir.path().join("config.json.aaaaaaaaaaaa.tmp")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), dir.path().join("config.json.bbbbbbbbbbbb.tmp")).unwrap();

        write_config(&path, &json!({ "ENABLE_TRANSLATION": true })).unwrap();
        assert!(!left.exists(), "the leftover was kept");
        for name in kept {
            assert!(dir.path().join(name).exists(), "{name} was removed");
        }
        assert!(dir.path().join("config.json.aaaaaaaaaaaa.tmp").is_dir());
        #[cfg(unix)]
        assert!(dir.path().join("config.json.bbbbbbbbbbbb.tmp").symlink_metadata().is_ok());
        let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved, json!({ "ENABLE_TRANSLATION": true }));
    }
}

#[cfg(test)]
mod version_tests {
    use super::version_newer;

    #[test]
    fn versions_compare_as_releases_do() {
        let ordered = ["0.5.2", "0.6.0-beta.1", "0.6.0-beta.2", "0.6.0-beta.10", "0.6.0-rc.1", "0.6.0", "0.6.1", "0.10.0", "1.0.0"];
        for (i, older) in ordered.iter().enumerate() {
            for newer in &ordered[i + 1..] {
                assert!(version_newer(newer, older), "{newer} > {older}");
                assert!(!version_newer(older, newer), "{older} < {newer}");
            }
            assert!(!version_newer(older, older), "{older} = {older}");
        }
        // Not a version: never newer, and never older than one.
        for odd in ["", "<version>", "0.6", "0.6.0.1", "v0.6.0", "0.6.x"] {
            assert!(!version_newer(odd, "0.5.0") && !version_newer("0.5.0", odd), "{odd:?}");
        }
    }
}

/// Linux: flushes the folder's entry after a rename, so a power cut does not bring the old file
/// back. Best effort: the rename has already succeeded, and Windows has no such step.
fn sync_directory(directory: &Path) {
    #[cfg(unix)]
    if let Ok(folder) = File::open(directory) {
        let _ = folder.sync_all();
    }
    #[cfg(not(unix))]
    let _ = directory;
}

pub(super) mod lock {
    //! The byte lock on `config.json.lock` (`_configFileLock`): `flock` on Linux, a lock on the
    //! first byte on Windows, so the Rust and the Python backends exclude each other.
    use super::*;

    pub struct FileLock {
        file: File,
    }

    impl FileLock {
        pub fn acquire(path: &Path) -> io::Result<Self> {
            Self::open(path, false)
        }

        // The saver holds the in-process mutex while waiting here. Bound every config
        // write so close and a final retry cannot wait forever behind that saver.
        pub fn for_save(path: &Path) -> io::Result<Self> {
            Self::open(path, true)
        }

        fn open(path: &Path, bounded: bool) -> io::Result<Self> {
            let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("the settings lock is not a regular file"));
            }
            let deadline = Instant::now() + Duration::from_millis(500);
            loop {
                match imp::lock(&file, bounded) {
                    Ok(()) => break,
                    Err(error) if bounded && error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(Self { file })
        }
    }

    impl Drop for FileLock {
        fn drop(&mut self) {
            imp::unlock(&self.file);
        }
    }

    #[cfg(unix)]
    mod imp {
        use std::fs::File;
        use std::io;
        use std::os::fd::AsRawFd;

        pub fn lock(file: &File, bounded: bool) -> io::Result<()> {
            loop {
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | if bounded { libc::LOCK_NB } else { 0 }) } == 0 {
                    return Ok(());
                }
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }

        pub fn unlock(file: &File) {
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        }
    }

    #[cfg(windows)]
    mod imp {
        use std::fs::File;
        use std::io;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LockFileEx, UnlockFileEx};
        use windows_sys::Win32::System::IO::OVERLAPPED;

        pub fn lock(file: &File, bounded: bool) -> io::Result<()> {
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            let flags = LOCKFILE_EXCLUSIVE_LOCK | if bounded { windows_sys::Win32::Storage::FileSystem::LOCKFILE_FAIL_IMMEDIATELY } else { 0 };
            let ok = unsafe { LockFileEx(file.as_raw_handle() as _, flags, 0, 1, 0, &mut overlapped) };
            if ok != 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_LOCK_VIOLATION as i32) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            Err(error)
        }

        pub fn unlock(file: &File) {
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            unsafe { UnlockFileEx(file.as_raw_handle() as _, 0, 1, 0, &mut overlapped) };
        }
    }
}

#[cfg(test)]
mod persistence_api_tests {
    use super::*;
    use crate::config::{Environment, Platform, secrets::MemoryStore};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn locked_project_comparison_rejects_duplicate_keys_and_oversized_equivalents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.astarot-graph.json");
        let expected = json!({"revision":1,"route":{"on":true}});
        let next = json!({"revision":2});
        let mut oversized = expected.to_string().into_bytes();
        oversized.resize(65537, b' ');
        for changed in [
            br#"{"revision":1,"revision":1,"route":{"on":true}}"#.to_vec(),
            br#"{"revision":1,"route":{"on":true,"on":true}}"#.to_vec(),
            oversized,
        ] {
            fs::write(&path, &changed).unwrap();
            let error = write_project(&path, Some(&expected), &next).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(fs::read(&path).unwrap(), changed);
        }
        fs::write(&path, expected.to_string()).unwrap();
        write_project(&path, Some(&expected), &next).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap(), next);
    }

    fn test_env(dir: &Path) -> Environment {
        Environment {
            version: "0.8.0-test".to_string(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("token".to_string()),
        }
    }

    #[test]
    fn try_save_now_and_persistence_status_report_healthy_and_load_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        let status = config.persistence_status();
        assert!(status.loaded);
        assert!(!status.is_failed());
        assert_eq!(status.failure_reason, None);
        assert_eq!(status.unreadable_backup, None);
        config.close();

        // Directory at config.json blocks startup load (load_failed, no automatic retry).
        let blocked_dir = tempfile::tempdir().unwrap();
        fs::create_dir(blocked_dir.path().join("config.json")).unwrap();
        let blocked = Config::open_with(test_env(blocked_dir.path()), MemoryStore::new());
        assert_eq!(blocked.try_save_now(), SaveOutcome::LoadBlocked);
        let blocked_status = blocked.persistence_status();
        assert!(!blocked_status.loaded);
        assert!(blocked_status.is_failed());
        assert_eq!(blocked_status.failure_reason.as_deref(), Some("load_failed"));
        assert!(!blocked_status.retry_scheduled);
        blocked.close();
    }

    #[test]
    fn unreadable_backup_callback_and_status_report_backup_path() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.json"), "{ malformed json").unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());

        let status = config.persistence_status();
        assert!(status.loaded);
        assert!(!status.is_failed());
        let backup = status.unreadable_backup.expect("malformed config.json must be backed up");
        assert!(backup.is_file());
        assert!(backup.file_name().unwrap().to_string_lossy().starts_with("config.json.unreadable-"));

        let notified = Arc::new(Mutex::new(None::<PathBuf>));
        let sink = Arc::clone(&notified);
        config.set_unreadable_backup_callback(Arc::new(move |path| {
            *sink.lock().unwrap() = Some(path.to_path_buf());
        }));
        assert_eq!(*notified.lock().unwrap(), Some(backup));
        config.close();
    }

    #[test]
    fn try_save_now_returns_failed_then_recovers_and_clears_status() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);

        // Replace config.json with a directory so writing fails on both Windows and Linux.
        let cfg_path = dir.path().join("config.json");
        fs::remove_file(&cfg_path).unwrap();
        fs::create_dir(&cfg_path).unwrap();

        let outcome = config.try_save_now();
        assert!(matches!(outcome, SaveOutcome::Failed { .. }), "expected Failed, got {outcome:?}");
        let failed = config.persistence_status();
        assert!(failed.loaded);
        assert!(failed.is_failed());
        assert!(failed.retry_scheduled);

        // Restore writable path -> next save succeeds and clears failure status.
        fs::remove_dir(&cfg_path).unwrap();
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        let recovered = config.persistence_status();
        assert!(recovered.loaded);
        assert!(!recovered.is_failed());
        assert_eq!(recovered.failure_reason, None);
        config.close();
    }

    #[test]
    fn a_change_is_unsaved_until_a_save_holds_it_also_after_the_close() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        let on_disk = || -> Value { serde_json::from_slice(&fs::read(dir.path().join("config.json")).unwrap()).unwrap() };
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        assert!(!config.holds_unsaved_change());

        config.set("UI_SCALING", serde_json::json!(140)).unwrap();
        assert!(config.holds_unsaved_change(), "its save is still to come");
        config.close();
        assert!(!config.holds_unsaved_change(), "the close saved what was pending");
        assert_eq!(on_disk()["UI_SCALING"], serde_json::json!(140));

        // Closed settings take a change and schedule no save of it.
        config.set("UI_SCALING", serde_json::json!(170)).unwrap();
        assert!(config.holds_unsaved_change());
        assert_eq!(on_disk()["UI_SCALING"], serde_json::json!(140));

        // A save that fails leaves it unsaved; the one that reaches the file does not.
        let cfg_path = dir.path().join("config.json");
        fs::remove_file(&cfg_path).unwrap();
        fs::create_dir(&cfg_path).unwrap();
        assert!(matches!(config.try_save_now(), SaveOutcome::Failed { .. }));
        assert!(config.holds_unsaved_change());
        fs::remove_dir(&cfg_path).unwrap();
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        assert!(!config.holds_unsaved_change());
        assert_eq!(on_disk()["UI_SCALING"], serde_json::json!(170));

        // A failed save with no setting changed leaves the file behind all the same: it may
        // still hold a key the store has taken since.
        fs::remove_file(&cfg_path).unwrap();
        fs::create_dir(&cfg_path).unwrap();
        assert!(matches!(config.try_save_now(), SaveOutcome::Failed { .. }));
        assert!(config.holds_unsaved_change());
        fs::remove_dir(&cfg_path).unwrap();
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        assert!(!config.holds_unsaved_change());

        // Settings whose file could not be read save nothing, so nothing of theirs is unsaved.
        let blocked_dir = tempfile::tempdir().unwrap();
        fs::create_dir(blocked_dir.path().join("config.json")).unwrap();
        let blocked = Config::open_with(test_env(blocked_dir.path()), MemoryStore::new());
        blocked.set("UI_SCALING", serde_json::json!(140)).unwrap();
        assert!(!blocked.holds_unsaved_change());
        blocked.close();
    }

    #[cfg(windows)]
    #[test]
    fn the_close_saves_a_change_while_another_program_has_the_file_open() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        let file = dir.path().join("config.json");
        let held = hold_open(&file);

        config.set("UI_SCALING", serde_json::json!(140)).unwrap();
        std::thread::scope(|scope| {
            let closing = scope.spawn(|| config.close());
            // Each try writes a temporary file of its own name, so the fourth name follows three
            // refusals.
            let mut tries = std::collections::HashSet::new();
            while tries.len() < 4 && !closing.is_finished() {
                tries.extend(temporaries(dir.path()));
                std::thread::yield_now();
            }
            drop(held);
        });
        let kept: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(kept["UI_SCALING"], serde_json::json!(140));
        assert!(!config.holds_unsaved_change() && !config.persistence_status().is_failed());
    }

    /// Another program opens the file without `FILE_SHARE_DELETE`: Windows then lets nothing take
    /// its place.
    #[cfg(windows)]
    fn hold_open(file: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(file).unwrap()
    }

    #[cfg(windows)]
    fn temporaries(folder: &Path) -> Vec<std::ffi::OsString> {
        fs::read_dir(folder).unwrap().flatten().map(|entry| entry.file_name()).filter(|name| name.to_string_lossy().ends_with(".tmp")).collect()
    }

    /// The caption permission is a file of its own under the same lock ([`write_project`]).
    #[cfg(windows)]
    #[test]
    fn a_permission_is_withdrawn_while_a_save_waits_for_another_program() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        let permission = dir.path().join("permission.json");
        let granted = serde_json::json!({ "granted": true });
        write_project(&permission, None, &granted).unwrap();
        let held = hold_open(&dir.path().join("config.json"));
        std::thread::scope(|scope| {
            let saving = scope.spawn(|| config.try_save_now());
            while temporaries(dir.path()).is_empty() && !saving.is_finished() {
                std::thread::yield_now();
            }
            // A slow flush of the save can take the lock's whole wait once, so more than one try.
            let mut withdrawn = write_project(&permission, Some(&granted), &Value::Null);
            while withdrawn.is_err() && !saving.is_finished() {
                withdrawn = write_project(&permission, Some(&granted), &Value::Null);
            }
            let still_saving = !saving.is_finished();
            drop(held);
            assert!(withdrawn.is_ok() && still_saving, "{withdrawn:?}");
            assert_eq!(saving.join().unwrap(), SaveOutcome::Saved);
        });
        config.close();
    }

    #[cfg(windows)]
    #[test]
    fn a_save_does_not_wait_for_a_read_only_file() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        let file = dir.path().join("config.json");
        let read_only = |on: bool| {
            let mut permissions = fs::metadata(&file).unwrap().permissions();
            permissions.set_readonly(on);
            fs::set_permissions(&file, permissions).unwrap();
        };
        read_only(true);
        let began = Instant::now();
        assert_eq!(config.try_save_now(), SaveOutcome::Failed { reason: "permission_denied".into() });
        assert!(began.elapsed() < HELD_OPEN_WAIT * HELD_OPEN_RETRIES);
        read_only(false);
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        config.close();
    }

    #[test]
    fn close_leaves_a_change_unsaved_when_another_writer_keeps_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        let held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        config.set("UI_SCALING", serde_json::json!(140)).unwrap();
        config.state.lock().unwrap().file.save_due = None;
        let (done, wait) = std::sync::mpsc::channel();
        let closing = config.clone();
        let worker = std::thread::spawn(move || {
            closing.close();
            let _ = done.send(());
        });
        let result = wait.recv_timeout(Duration::from_secs(3));
        drop(held);
        worker.join().unwrap();
        result.unwrap();
        assert!(config.holds_unsaved_change());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
    }

    #[test]
    fn a_save_another_writer_keeps_waiting_for_long_is_told_as_failed() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        let held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        config.set("UI_SCALING", serde_json::json!(140)).unwrap();
        config.save_now();
        assert!(!config.persistence_status().is_failed());
        assert!(config.holds_unsaved_change());

        config.state.lock().unwrap().file.busy_since = Instant::now().checked_sub(BUSY_UNTOLD);
        config.save_now();
        assert_eq!(config.persistence_status().failure_reason.as_deref(), Some("write_failed"));

        // Told, it stays so until a save reaches the file, and the next wait starts anew.
        drop(held);
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        assert!(!config.persistence_status().is_failed());
        let held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        config.save_now();
        assert!(!config.persistence_status().is_failed());
        drop(held);
    }

    /// When the saver makes the save again. It takes the time away just before it does.
    fn next_try(config: &Config) -> Instant {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(due) = config.state.lock().unwrap().file.retry_due {
                return due;
            }
            assert!(Instant::now() < deadline, "no save is to be made again");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_save_is_made_again_in_1_s_behind_another_writer_and_in_30_s_after_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        let held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        config.set("UI_SCALING", serde_json::json!(140)).unwrap();
        config.save_now();
        assert!(next_try(&config) <= Instant::now() + Duration::from_secs(1));

        // The other writer is done, and the save now fails by itself before that second is over.
        let path = dir.path().join("config.json");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        drop(held);
        config.save_now();
        assert!(config.persistence_status().is_failed());
        assert!(next_try(&config) > Instant::now() + Duration::from_secs(20));
    }

    // The saver takes the time of a save away before it starts on the save. Settings closed
    // between the two have no save left to come, so the close has to know that one is missing.
    #[test]
    fn close_makes_the_start_up_save_that_another_writer_held_up() {
        let dir = tempfile::tempdir().unwrap();
        let held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        assert!(!dir.path().join("config.json").exists());
        assert!(!config.persistence_status().is_failed());
        config.state.lock().unwrap().file.retry_due = None;
        drop(held);
        config.close();
        assert!(dir.path().join("config.json").exists());
        assert!(!config.holds_unsaved_change());
    }

    #[test]
    fn a_save_a_caller_asks_the_outcome_of_fails_at_once_behind_another_writer() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        let _held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        assert!(matches!(config.try_save_now(), SaveOutcome::Failed { .. }));
        assert!(config.persistence_status().is_failed());
    }

    // A change saved at once leaves its delayed save due, and the saver may be writing that save
    // when the settings close. The close returned without waiting for it, so the old run's
    // settings could land on the file the next run on the folder had written.
    #[test]
    fn a_save_the_saver_is_writing_ends_before_the_close_returns() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        let path = dir.path().join("config.json");
        let on_disk = || -> Value { serde_json::from_slice(&fs::read(&path).unwrap()).unwrap() };
        config.set("UI_SCALING", serde_json::json!(140)).unwrap();
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        // Another writer keeps the lock, which holds the saver's save where it writes for the
        // 500 ms a save waits for the lock.
        let held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        config.state.lock().unwrap().file.save_due = Some(Instant::now());
        config.wake.notify_all();
        // The saver holds the file's mutex while it writes. On a machine that stalls here its
        // save may give the lock up first: it is over then, and counts as failed.
        let limit = Instant::now() + Duration::from_secs(10);
        while config.file_lock.try_lock().is_ok() && !config.holds_unsaved_change() {
            assert!(Instant::now() < limit, "the saver did not start its save");
            std::thread::yield_now();
        }
        config.close();
        // The next run on the folder writes its settings, and the other writer lets go.
        fs::write(&path, r#"{"UI_SCALING": 170}"#).unwrap();
        drop(held);
        // Whatever the old run still wrote is over once its file mutex is free.
        drop(config.file_lock.lock().unwrap());
        assert_eq!(on_disk()["UI_SCALING"], serde_json::json!(170), "the old run's saver wrote after its close");
    }

    // The saver looks for a due save without the file's mutex, so the settings can close between
    // its look and its save.
    #[test]
    fn a_save_the_saver_found_due_before_the_close_writes_nothing_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::open_with(test_env(dir.path()), MemoryStore::new());
        let path = dir.path().join("config.json");
        config.set("UI_SCALING", serde_json::json!(140)).unwrap();
        config.close();
        let next = r#"{"UI_SCALING": 170}"#;
        fs::write(&path, next).unwrap();
        config.save_due();
        assert_eq!(fs::read_to_string(&path).unwrap(), next);
        assert_eq!(config.try_save_now(), SaveOutcome::Saved, "a save a caller asks for still writes");
        assert_ne!(fs::read_to_string(&path).unwrap(), next);
    }

    // The saver handed the keys over before it looked whether the settings were closed, so an old
    // run's key could replace the one the next run on the store had kept.
    #[test]
    fn a_save_the_saver_found_due_before_the_close_hands_no_key_over_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new();
        let config = Config::open_with(test_env(dir.path()), store.clone());
        store.set_faults(crate::config::secrets::Faults { write: true, ..Default::default() });
        assert_eq!(config.keep_secret("TEST/entry", "old", Box::new(|| {})), Kept::InMemory);
        config.close();
        // The store answers again, and the next run keeps a key of its own.
        store.set_faults(Default::default());
        store.insert("TEST/entry", "new");
        config.save_due();
        assert_eq!(store.get("TEST/entry").as_deref(), Some("new"), "the old run's saver wrote its key after the close");
        assert!(config.holds_unsaved_change(), "the key still waits for a save a caller asks for");
    }

    /// A store that takes no key and counts the tries.
    #[derive(Default)]
    struct RefusingStore {
        writes: AtomicUsize,
    }

    impl secrets::SecretStore for RefusingStore {
        fn kind(&self) -> &'static str {
            "memory"
        }

        fn read(&self, _: &str) -> Result<Option<String>, secrets::StoreError> {
            Ok(None)
        }

        fn write(&self, _: &str, _: &str) -> Result<(), secrets::StoreError> {
            self.writes.fetch_add(1, Ordering::SeqCst);
            Err(secrets::StoreError::WriteFailed)
        }

        fn delete(&self, _: &str) -> Result<(), secrets::StoreError> {
            Ok(())
        }
    }

    // The close closed the settings only after its own save. A saver that found a save due while
    // the close was saving tried the store again, behind the close's own try.
    #[test]
    fn a_save_the_saver_finds_due_while_the_close_saves_hands_no_key_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(RefusingStore::default());
        let config = Config::open_with(test_env(dir.path()), store.clone());
        assert_eq!(config.keep_secret("TEST/entry", "value", Box::new(|| {})), Kept::InMemory);
        // Another writer keeps the lock, which holds the close's save where it writes for the
        // 500 ms a save waits for the lock: after its try of the store, before it returns. On a
        // machine that stalls for longer here the close is over first, and nothing is shown.
        let held = lock::FileLock::acquire(&dir.path().join("config.json.lock")).unwrap();
        let closing = config.clone();
        let close = std::thread::spawn(move || closing.close());
        let limit = Instant::now() + Duration::from_secs(10);
        while store.writes.load(Ordering::SeqCst) < 2 {
            assert!(Instant::now() < limit, "the close did not try the store");
            std::thread::yield_now();
        }
        config.save_due();
        drop(held);
        close.join().unwrap();
        assert_eq!(store.writes.load(Ordering::SeqCst), 2, "the store was tried by more than the request and the close");
    }

    #[test]
    fn a_catalog_probe_ignores_pending_keys_and_retries_a_failed_store_only_on_the_next_view() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new();
        let config = Config::open_with(test_env(dir.path()), store.clone());
        config.keep_secret("TEST/stored", "value", Box::new(|| {}));
        store.set_faults(crate::config::secrets::Faults { write: true, ..Default::default() });
        config.keep_secret("TEST/pending", "value", Box::new(|| {}));
        let mut probe = config.catalog_key_probe();
        assert!(!probe("TEST/pending"));
        store.set_faults(crate::config::secrets::Faults { read: true, ..Default::default() });
        assert!(!probe("TEST/stored"));
        store.set_faults(Default::default());
        assert!(!probe("TEST/stored"));
        assert!(config.catalog_key_probe()("TEST/stored"));
        config.close();
    }

    #[test]
    fn a_key_the_store_did_not_take_is_unsaved_until_a_save_hands_it_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new();
        let config = Config::open_with(test_env(dir.path()), store.clone());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        assert!(!config.holds_unsaved_change());

        // A key that is no setting asks for no save of the file; the store does not take it.
        store.set_faults(crate::config::secrets::Faults { write: true, ..Default::default() });
        assert_eq!(config.keep_secret("TEST/entry", "value", Box::new(|| {})), Kept::InMemory);
        assert!(config.holds_unsaved_change());
        // Closed settings try the store no more by themselves.
        config.close();
        assert!(config.holds_unsaved_change());

        store.set_faults(Default::default());
        assert_eq!(config.try_save_now(), SaveOutcome::Saved);
        assert!(!config.holds_unsaved_change());
        assert_eq!(store.get("TEST/entry").as_deref(), Some("value"));
    }

    #[test]
    fn infer_linux_ui_language_follows_lc_messages_then_lang_and_falls_back_to_en() {
        // LC_MESSAGES takes precedence over LANG.
        assert_eq!(infer_linux_ui_language(Some("ja_JP.UTF-8"), Some("en_US.UTF-8")), "ja");
        assert_eq!(infer_linux_ui_language(Some("en_US.UTF-8"), Some("ja_JP.UTF-8")), "en");
        // Empty or whitespace-only LC_MESSAGES falls back to LANG.
        assert_eq!(infer_linux_ui_language(Some(""), Some("ja_JP.UTF-8")), "ja");
        assert_eq!(infer_linux_ui_language(Some("   "), Some("ja-JP")), "ja");
        assert_eq!(infer_linux_ui_language(None, Some("JA_jp.eucJP@euro")), "ja");
        assert_eq!(infer_linux_ui_language(None, Some("ja")), "ja");
        // Explicit C/POSIX or unsupported LC_MESSAGES stays English instead of leaking LANG.
        assert_eq!(infer_linux_ui_language(Some("C"), Some("ja_JP.UTF-8")), "en");
        assert_eq!(infer_linux_ui_language(Some("POSIX"), Some("ja_JP.UTF-8")), "en");
        assert_eq!(infer_linux_ui_language(Some("C.UTF-8"), Some("ja_JP.UTF-8")), "en");
        assert_eq!(infer_linux_ui_language(Some("fr_FR.UTF-8"), Some("ja_JP.UTF-8")), "en");
        // Unsupported or unset values fall back to English.
        assert_eq!(infer_linux_ui_language(None, Some("zh_CN.UTF-8")), "en");
        assert_eq!(infer_linux_ui_language(None, Some("ko_KR.UTF-8")), "en");
        assert_eq!(infer_linux_ui_language(None, Some("")), "en");
        assert_eq!(infer_linux_ui_language(None, None), "en");
    }

    #[test]
    fn linux_first_run_infers_ui_language_without_overwriting_existing_profiles() {
        // Fresh Linux profile infers Japanese from LANG.
        let fresh = tempfile::tempdir().unwrap();
        let mut env = test_env(fresh.path());
        env.platform = Platform::Linux;
        let config = Config::open_with_linux_locale(env.clone(), MemoryStore::new(), None, Some("ja_JP.UTF-8"));
        assert_eq!(config.get("UI_LANGUAGE"), json!("ja"));
        config.close();

        // Reopening the same profile with an English locale keeps the saved Japanese language.
        let reopened = Config::open_with_linux_locale(env.clone(), MemoryStore::new(), Some("en_US.UTF-8"), Some("en_US.UTF-8"));
        assert_eq!(reopened.get("UI_LANGUAGE"), json!("ja"));
        reopened.close();

        // Existing profile with explicit English stays English even under Japanese locale.
        let existing_en = tempfile::tempdir().unwrap();
        fs::write(existing_en.path().join("config.json"), r#"{"UI_LANGUAGE":"en"}"#).unwrap();
        let mut env_en = test_env(existing_en.path());
        env_en.platform = Platform::Linux;
        let config = Config::open_with_linux_locale(env_en, MemoryStore::new(), Some("ja_JP.UTF-8"), Some("ja_JP.UTF-8"));
        assert_eq!(config.get("UI_LANGUAGE"), json!("en"));
        config.close();

        // Existing profile that omitted UI_LANGUAGE keeps the default English rather than changing it.
        let existing_other = tempfile::tempdir().unwrap();
        fs::write(existing_other.path().join("config.json"), r#"{"CHECK_SOFTWARE_UPDATES":false}"#).unwrap();
        let mut env_other = test_env(existing_other.path());
        env_other.platform = Platform::Linux;
        let config = Config::open_with_linux_locale(env_other, MemoryStore::new(), Some("ja_JP.UTF-8"), Some("ja_JP.UTF-8"));
        assert_eq!(config.get("UI_LANGUAGE"), json!("en"));
        config.close();

        // Windows fresh profile does not use Linux locale inference.
        let win = tempfile::tempdir().unwrap();
        let mut env_win = test_env(win.path());
        env_win.platform = Platform::Windows;
        let config = Config::open_with_linux_locale(env_win, MemoryStore::new(), Some("ja_JP.UTF-8"), Some("ja_JP.UTF-8"));
        assert_eq!(config.get("UI_LANGUAGE"), json!("en"));
        config.close();

        // An explicit installer_language.txt marker takes precedence over OS locale inference.
        let marker_dir = tempfile::tempdir().unwrap();
        fs::write(marker_dir.path().join("installer_language.txt"), "en\n").unwrap();
        let mut env_marker = test_env(marker_dir.path());
        env_marker.platform = Platform::Linux;
        let config = Config::open_with_linux_locale(env_marker, MemoryStore::new(), Some("ja_JP.UTF-8"), Some("ja_JP.UTF-8"));
        assert_eq!(config.get("UI_LANGUAGE"), json!("en"));
        config.close();
    }

    #[test]
    fn linux_transcription_engine_backfill_option_a_respects_all_boundaries() {
        let open = |platform: Platform, saved: Option<Value>| {
            let dir = tempfile::tempdir().unwrap();
            if let Some(saved) = saved {
                fs::write(dir.path().join("config.json"), serde_json::to_string(&saved).unwrap()).unwrap();
            }
            let mut env = test_env(dir.path());
            env.platform = platform;
            env.version = "0.10.0".into();
            let config = Config::open_with(env, MemoryStore::new());
            let engine = config.get("SELECTED_TRANSCRIPTION_ENGINE");
            config.close();
            let persisted: Value = fs::read_to_string(dir.path().join("config.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(Value::Null);
            (engine, persisted)
        };

        // 1. Fresh Linux profile (no config.json): stays unselected.
        let (engine, _) = open(Platform::Linux, None);
        assert_eq!(engine, Value::Null);

        // 2. Saved Linux profile with bundled server + both asr.{model, vad_model} set:
        //    null, omitted, empty, whitespace, and retired Google/Whisper all backfill SpeechCpp.
        for unset in [
            None,
            Some(Value::Null),
            Some(json!("")),
            Some(json!("   ")),
            Some(json!("Google")),
            Some(json!("Whisper")),
        ] {
            let mut saved = json!({
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": "/models/asr.gguf", "vad_model": "/models/vad.gguf" } }
                }
            });
            if let Some(val) = unset.clone() {
                saved["SELECTED_TRANSCRIPTION_ENGINE"] = val;
            }
            let (engine, persisted) = open(Platform::Linux, Some(saved));
            assert_eq!(engine, json!("SpeechCpp"), "bundled working settings with {unset:?}");
            assert_eq!(persisted["SELECTED_TRANSCRIPTION_ENGINE"], json!("SpeechCpp"));
        }

        // 3. Bundled server with only one of model / vad_model (or whitespace) stays unselected,
        //    including for retired Google/Whisper.
        for (engine_in, model, vad) in [
            (Value::Null, "/models/asr.gguf", ""),
            (Value::Null, "/models/asr.gguf", "   "),
            (Value::Null, "", "/models/vad.gguf"),
            (json!("Google"), "/models/asr.gguf", ""),
            (json!("Whisper"), "", ""),
        ] {
            let saved = json!({
                "SELECTED_TRANSCRIPTION_ENGINE": engine_in,
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": model, "vad_model": vad } }
                }
            });
            let (engine, _) = open(Platform::Linux, Some(saved));
            assert_eq!(engine, Value::Null, "incomplete bundled ({engine_in:?}, {model:?}, {vad:?})");
        }

        // 4. External server with valid local URL + non-empty model backfills SpeechCpp (even for
        //    retired Google/Whisper and empty/whitespace engine values).
        for engine_in in [Value::Null, json!(""), json!("  "), json!("Google"), json!("Whisper")] {
            let saved = json!({
                "SELECTED_TRANSCRIPTION_ENGINE": engine_in,
                "REALTIME_ASR_SETTINGS": {
                    "server": "external",
                    "base_url": "http://127.0.0.1:8080",
                    "model": "qwen3-asr"
                }
            });
            let (engine, persisted) = open(Platform::Linux, Some(saved));
            assert_eq!(engine, json!("SpeechCpp"), "working external settings with {engine_in:?}");
            assert_eq!(persisted["SELECTED_TRANSCRIPTION_ENGINE"], json!("SpeechCpp"));
        }

        // 5. External server with missing model OR refused URL stays unselected, even when
        //    bundled asr.{model, vad_model} paths happen to be filled.
        for (url, model) in [
            ("http://127.0.0.1:8080", ""),
            ("http://127.0.0.1:8080", "   "),
            ("http://example.invalid", "qwen3-asr"),
            ("http://100.64.0.1:8080", "qwen3-asr"),
            ("", "qwen3-asr"),
        ] {
            let saved = json!({
                "SELECTED_TRANSCRIPTION_ENGINE": null,
                "REALTIME_ASR_SETTINGS": { "server": "external", "base_url": url, "model": model },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": "/models/asr.gguf", "vad_model": "/models/vad.gguf" } }
                }
            });
            let (engine, _) = open(Platform::Linux, Some(saved));
            assert_eq!(engine, Value::Null, "invalid external ({url:?}, {model:?}) must not backfill");
        }

        // 6. Windows profiles are never backfilled, even with complete bundled or external ASR.
        for engine_in in [Value::Null, json!("Google"), json!("Whisper")] {
            let saved = json!({
                "SELECTED_TRANSCRIPTION_ENGINE": engine_in,
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": "/models/asr.gguf", "vad_model": "/models/vad.gguf" } }
                }
            });
            let (engine, _) = open(Platform::Windows, Some(saved));
            assert_eq!(engine, Value::Null, "Windows must never backfill for {engine_in:?}");
        }

        // 7. Existing valid engine choice (e.g. OpenAI_Whisper) is preserved untouched.
        let (engine, _) = open(
            Platform::Linux,
            Some(json!({
                "SELECTED_TRANSCRIPTION_ENGINE": "OpenAI_Whisper",
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": "/models/asr.gguf", "vad_model": "/models/vad.gguf" } }
                }
            })),
        );
        assert_eq!(engine, json!("OpenAI_Whisper"));

        // 8. An unknown engine written by a newer version is preserved in `newer`, not clobbered.
        let (engine, persisted) = open(
            Platform::Linux,
            Some(json!({
                NEWEST_SAVING_VERSION: "9.9.9",
                "SELECTED_TRANSCRIPTION_ENGINE": "FutureEngine",
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": "/models/asr.gguf", "vad_model": "/models/vad.gguf" } }
                }
            })),
        );
        assert_eq!(engine, Value::Null);
        assert_eq!(persisted["SELECTED_TRANSCRIPTION_ENGINE"], json!("FutureEngine"));

        // 9. An unknown engine WITHOUT a newer-version marker (rejected by validation to null in
        //    memory) must also stay unselected rather than being overwritten with SpeechCpp.
        for saved in [
            json!({
                "SELECTED_TRANSCRIPTION_ENGINE": "FutureEngine",
                "REALTIME_ASR_SETTINGS": {
                    "server": "external",
                    "base_url": "http://127.0.0.1:8080",
                    "model": "qwen3-asr"
                }
            }),
            json!({
                "SELECTED_TRANSCRIPTION_ENGINE": "FutureEngine",
                "REALTIME_ASR_SETTINGS": { "server": "bundled" },
                "SPEECH_SERVER_SETTINGS": {
                    "version": 1,
                    "profiles": { "asr": { "model": "/models/asr.gguf", "vad_model": "/models/vad.gguf" } }
                }
            }),
        ] {
            let (engine, persisted) = open(Platform::Linux, Some(saved));
            assert_eq!(engine, Value::Null, "unmarked unknown engine must stay unselected");
            assert_eq!(persisted["SELECTED_TRANSCRIPTION_ENGINE"], Value::Null);
        }
    }
}
