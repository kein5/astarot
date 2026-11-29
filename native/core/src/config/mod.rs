//! The settings, kept in `config.json` ([`src-python/config.py`]).
//!
//! The file and its rules stay what the Python backend used, so a user's settings carry over:
//!
//! - The same keys, defaults and checks ([`schema`]). A saved value that fails its check is
//!   dropped and the default kept; fixed values and runtime state are ignored.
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
//!   that migration and its notice went in 0.6.0 (#288).
//! - A file that is not JSON (or not an object, or not UTF-8) is moved aside as
//!   `config.json.unreadable-<time>-<random>` and the app starts with defaults. Any other read
//!   failure keeps the file untouched and blocks saving for the run.
//! - Saving writes a temporary file next to `config.json`, flushes it and renames it over the
//!   old one, under the byte lock of `config.json.lock` that the Python backend also took. Most
//!   changes are saved 2 s after the last one; a few at once. A failed save is reported once,
//!   tried again every 30 s while the values stay in memory, and its recovery is reported too.
//!   At start the file is written only when that changes what it holds (or, on Unix, when others
//!   may read it): the Python backend wrote it on every start (#560).
//! - API keys are not written to `config.json` but to a store of their own ([`secrets`]: the OS
//!   credential store). Keys found in the file (written by an older version), and keys the
//!   store finds only in `secrets.json` (written by 0.5), are moved there when the settings are
//!   read: each is written and read back first, and only then removed from where it was. A key
//!   the store does not take stays where it was, stays usable, and is reported and tried again.
//!
//! [`src-python/config.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/config.py

pub mod bootstrap;
pub mod schema;
pub mod secrets;

use base64::Engine;
use serde_json::{Map, Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The last step of the local recognition migration of 0.3 to 0.5. This version no longer
/// migrates (#288), but it still writes this step as `LOCAL_ASR_MIGRATION`: 0.5 and earlier
/// read it, and without it they would migrate the file again when someone goes back to them.
pub const LOCAL_ASR_MIGRATION_LATEST: i64 = 2;
const RETIRED_UI_LANGUAGES: [&str; 3] = ["ko", "zh-Hant", "zh-Hans"];
/// The key of `config.json` naming the newest version that saved it. Each save writes the
/// newer of the file's and this version's, so a file a newer version saved stays marked as such
/// while an older one runs (#560). Not a setting: it is not in [`schema`].
pub const NEWEST_SAVING_VERSION: &str = "NEWEST_SAVING_VERSION";

/// Whether version `a` is newer than `b` (`0.6.0` > `0.6.0-beta.2` > `0.6.0-beta.1` > `0.5.2`).
/// A version that is not `major.minor.patch[-pre]` is newer than nothing.
pub fn version_newer(a: &str, b: &str) -> bool {
    fn parse(version: &str) -> Option<([u64; 3], Option<Vec<&str>>)> {
        let (core, pre) = version.split_once('-').map_or((version, None), |(c, p)| (c, Some(p)));
        let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        (parts.next().is_none()).then_some((numbers, pre.map(|p| p.split('.').collect())))
    }
    let (Some((a_core, a_pre)), Some((b_core, b_pre))) = (parse(a), parse(b)) else { return false };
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
/// unknown key is kept (#560). These are the keys of the local Whisper engine and its options,
/// removed with it (#288; `docs/spec/data-and-persistence.md`): every tagged version's settings
/// (the Python [`config.py`], `ManagedProperty` and `ValidatedProperty`, and this schema) were
/// compared with this schema, and they were the only ones it no longer had. The notice of that
/// removal went in 0.6.0 (`LOCAL_ASR_NOTICE_PENDING`, #288). A key retired from now on goes in
/// this list too, or the file keeps it for ever.
///
/// [`config.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/config.py
pub const RETIRED_KEYS: [&str; 6] = [
    "WHISPER_WEIGHT_TYPE",
    "SELECTED_TRANSCRIPTION_COMPUTE_DEVICE",
    "SELECTED_TRANSCRIPTION_COMPUTE_TYPE",
    "MIC_NO_REPEAT_NGRAM_SIZE",
    "SPEAKER_NO_REPEAT_NGRAM_SIZE",
    "LOCAL_ASR_NOTICE_PENDING",
];
const DEBOUNCE: Duration = Duration::from_secs(2);
const SAVE_RETRY: Duration = Duration::from_secs(30);

/// Settings whose change ends what the translation history may reuse.
const TRANSLATION_HISTORY_SETTINGS: [&str; 17] = [
    "ENABLE_TRANSLATION", "SELECTED_TAB_NO", "SELECTED_TRANSLATION_ENGINES", "CTRANSLATE2_WEIGHT_TYPE", "AUTH_KEYS",
    "LMSTUDIO_URL", "OLLAMA_URL", "PAPAGO_CLIENT_ID", "OPENAI_COMPATIBLE_URL", "SELECTED_PLAMO_MODEL", "SELECTED_GEMINI_MODEL", "SELECTED_OPENAI_MODEL",
    "SELECTED_GROQ_MODEL", "SELECTED_OPENROUTER_MODEL", "SELECTED_LMSTUDIO_MODEL", "SELECTED_OPENAI_COMPATIBLE_MODEL",
    "SELECTED_OLLAMA_MODEL",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) { Platform::Windows } else { Platform::Linux }
    }
}

/// The audio devices the device settings are checked against once they are listed.
pub trait DeviceLists: Send + Sync {
    fn mic_hosts(&self) -> Vec<String>;
    fn mic_devices(&self, host: &str) -> Vec<String>;
    fn speaker_devices(&self) -> Vec<String>;
}

/// What the settings need to know about the run.
#[derive(Clone)]
pub struct Environment {
    pub version: String,
    /// Where `config.json` and `logs/` live (`ASTAROT_CONFIG_DIR` or `VRCT_CONFIG_DIR`, or the
    /// app's own folder).
    pub state_dir: PathBuf,
    /// The application folder: where the installer leaves `installer_language.txt`.
    pub app_dir: PathBuf,
    /// Where weights and downloaded models live.
    pub data_dir: PathBuf,
    pub platform: Platform,
    /// The translation compute devices (`getComputeDeviceList`); the first is the default.
    pub compute_devices: Vec<Value>,
    pub devices: Option<Arc<dyn DeviceLists>>,
    /// A fixed WebSocket token for tests; otherwise a new one is made on a first start.
    pub websocket_token: Option<String>,
}

impl Environment {
    /// The CPU device as the translation settings have always listed it.
    pub fn cpu_device() -> Value {
        json!({ "device": "cpu", "device_index": 0, "device_name": "cpu", "compute_types": ["auto", "float32", "int8", "int8_float32"] })
    }
}

/// What a check may read: the current values and, while `config.json` is read, the file.
pub struct Ctx<'a> {
    pub values: &'a Map<String, Value>,
    pub saved: &'a Map<String, Value>,
    pub loading: bool,
    pub env: &'a Environment,
}

static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();

impl<'a> Ctx<'a> {
    pub fn empty(env: &'a Environment) -> Self {
        let empty = EMPTY.get_or_init(Map::new);
        Ctx { values: empty, saved: empty, loading: false, env }
    }

    pub fn get(&self, name: &str) -> Value {
        self.values.get(name).cloned().unwrap_or(Value::Null)
    }

    pub fn list(&self, name: &str) -> Vec<Value> {
        self.values.get(name).and_then(Value::as_array).cloned().unwrap_or_default()
    }
}

/// A value refused by its check (`ConfigValidationError`).
#[derive(Debug, Clone, PartialEq)]
pub struct Invalid {
    pub key: String,
}

/// Where a failed or recovered save is reported.
pub type SaveFailed = Arc<dyn Fn(&str, &Path) + Send + Sync>;
pub type SaveRecovered = Arc<dyn Fn() + Send + Sync>;
/// Where a failure of the key store is reported: what failed (`"read"`, `"write"`, `"delete"`,
/// `"migrate"`), the entries (names such as `AUTH_KEYS/DeepL_API`, never values) and the reason.
pub type SecretFailed = Arc<dyn Fn(&str, &[String], &str) + Send + Sync>;
/// Called once the store holds a key given to [`Config::keep_secret`].
pub type SecretStored = Box<dyn FnOnce() + Send>;

/// Where a key given to [`Config::keep_secret`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The store holds it.
    Stored,
    /// The store did not take it: it is in memory for this run, and tried again.
    InMemory,
}

/// The keys on their way to or from the store.
#[derive(Default)]
struct Secrets {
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

struct State {
    values: Map<String, Value>,
    loaded: bool,
    loading: bool,
    saved: Map<String, Value>,
    /// The keys of the file this version does not know, in the file's order: written back as
    /// they were (#560).
    unknown: Map<String, Value>,
    /// Values a newer version saved that fail this version's check: written back as they were
    /// until the setting is changed here (#560).
    newer: Map<String, Value>,
    /// What the next save writes as [`NEWEST_SAVING_VERSION`].
    newest_saving_version: String,
    save_due: Option<Instant>,
    retry_due: Option<Instant>,
    save_failed: bool,
    failure_reason: Option<String>,
    on_failed: Option<SaveFailed>,
    on_recovered: Option<SaveRecovered>,
    unreadable_backup: Option<PathBuf>,
    invalid_saved_api_urls: Vec<String>,
    history_generation: u64,
    closed: bool,
    secrets: Secrets,
}

pub struct Config {
    env: Environment,
    keys: Vec<schema::Key>,
    state: Mutex<State>,
    file_lock: Mutex<()>,
    wake: Condvar,
    store: Arc<dyn secrets::SecretStore>,
    /// One exchange with the key store at a time.
    store_lock: Mutex<()>,
}

/// `secrets.token_urlsafe(32)`.
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS gives random bytes");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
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
    /// Fills in the defaults, reads `config.json` and saves it back when that changes it. The
    /// keys go to the app's store ([`secrets::default_store`]).
    pub fn open(env: Environment) -> Arc<Config> {
        let store = secrets::default_store(&env);
        Self::open_with(env, store)
    }

    /// [`Config::open`] with the keys in `store`.
    pub fn open_with(env: Environment, store: Arc<dyn secrets::SecretStore>) -> Arc<Config> {
        let keys = schema::keys();
        let values = schema::defaults(&env);
        let version = env.version.clone();
        debug_assert!(keys.iter().all(|k| values.contains_key(k.name)), "every key has a default");
        let config = Arc::new(Config {
            env,
            keys,
            state: Mutex::new(State {
                values,
                loaded: false,
                loading: false,
                saved: Map::new(),
                unknown: Map::new(),
                newer: Map::new(),
                newest_saving_version: version,
                save_due: None,
                retry_due: None,
                save_failed: false,
                failure_reason: None,
                on_failed: None,
                on_recovered: None,
                unreadable_backup: None,
                invalid_saved_api_urls: Vec::new(),
                history_generation: 0,
                closed: false,
                secrets: Secrets::default(),
            }),
            file_lock: Mutex::new(()),
            wake: Condvar::new(),
            store,
            store_lock: Mutex::new(()),
        });
        let _ = fs::create_dir_all(config.env.state_dir.join("logs"));
        config.load();
        let saver = Arc::downgrade(&config);
        std::thread::Builder::new()
            .name("config_saver".into())
            .spawn(move || Self::saver(saver))
            .expect("the settings saver starts");
        config
    }

    pub fn environment(&self) -> &Environment {
        &self.env
    }

    pub fn path(&self) -> PathBuf {
        self.env.state_dir.join("config.json")
    }

    fn key(&self, name: &str) -> Option<&schema::Key> {
        self.keys.iter().find(|k| k.name == name)
    }

    pub fn get(&self, name: &str) -> Value {
        self.state.lock().unwrap().values.get(name).cloned().unwrap_or(Value::Null)
    }

    pub fn get_str(&self, name: &str) -> String {
        self.get(name).as_str().unwrap_or_default().to_string()
    }

    pub fn get_bool(&self, name: &str) -> bool {
        self.get(name).as_bool().unwrap_or(false)
    }

    /// Every value, for a snapshot.
    pub fn values(&self) -> Map<String, Value> {
        self.state.lock().unwrap().values.clone()
    }

    pub fn history_generation(&self) -> u64 {
        self.state.lock().unwrap().history_generation
    }

    pub fn unreadable_backup(&self) -> Option<PathBuf> {
        self.state.lock().unwrap().unreadable_backup.clone()
    }

    pub fn invalid_saved_api_urls(&self) -> Vec<String> {
        self.state.lock().unwrap().invalid_saved_api_urls.clone()
    }

    /// A value as `config.json` held it when the app started, before any check or move;
    /// `null` when the file did not have it.
    pub fn saved_at_start(&self, name: &str) -> Value {
        self.state.lock().unwrap().saved.get(name).cloned().unwrap_or(Value::Null)
    }

    fn check(&self, state: &State, name: &str, value: &Value) -> Result<Value, Invalid> {
        let invalid = || Invalid { key: name.to_string() };
        let key = self.key(name).ok_or_else(invalid)?;
        if key.readonly {
            return Err(invalid());
        }
        let check = key.check.as_ref().ok_or_else(invalid)?;
        let ctx = Ctx { values: &state.values, saved: &state.saved, loading: state.loading, env: &self.env };
        check(value, &ctx).ok_or_else(invalid)
    }

    fn store(state: &mut State, name: &str, value: Value) {
        if TRANSLATION_HISTORY_SETTINGS.contains(&name) && state.values.get(name) != Some(&value) {
            state.history_generation += 1;
        }
        if state.secrets.ready && secrets::SECRET_SETTINGS.contains(&name) {
            // A changed key goes to the store (see `flush_secrets`); the file no longer holds it.
            let old: std::collections::BTreeMap<String, Option<String>> =
                secrets::entries(name, state.values.get(name).unwrap_or(&Value::Null)).into_iter().collect();
            for (entry, new) in secrets::entries(name, &value) {
                if old.get(&entry) != Some(&new) {
                    state.secrets.in_file.remove(&entry);
                    state.secrets.unmoved.remove(&entry);
                    state.secrets.pending.insert(entry, new);
                }
            }
        }
        state.values.insert(name.to_string(), value);
    }

    /// The store this run keeps the keys in.
    pub fn secret_store(&self) -> &Arc<dyn secrets::SecretStore> {
        &self.store
    }

    /// Hands the changed keys to the store, and the keys `config.json` still holds. A failure
    /// keeps the key in memory (usable), is reported once per entry, and is tried again with the
    /// next save and every 30 s. Returns whether a key left the file (the file needs writing).
    fn flush_secrets(&self) -> bool {
        let (left_file, stored) = self.flush_secrets_locked();
        // Told after the exchange with the store, so that they may use the settings again.
        for hook in stored {
            hook();
        }
        left_file
    }

    fn flush_secrets_locked(&self) -> (bool, Vec<SecretStored>) {
        let _io = self.store_lock.lock().unwrap();
        let (pending, in_file, unmoved) = {
            let state = self.state.lock().unwrap();
            if !state.secrets.ready {
                return (false, Vec::new());
            }
            let with_values = |entries: &std::collections::BTreeSet<String>| -> Vec<(String, Option<String>)> {
                entries.iter().map(|entry| (entry.clone(), self.secret_value(&state, entry))).collect()
            };
            (state.secrets.pending.clone(), with_values(&state.secrets.in_file), with_values(&state.secrets.unmoved))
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
                    if state.secrets.pending.get(&entry) == Some(&value) {
                        state.secrets.pending.remove(&entry);
                        if value.is_some() {
                            stored.extend(state.secrets.on_stored.remove(&entry));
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
                    left_file |= state.secrets.in_file.remove(&entry);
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
                    state.secrets.unmoved.remove(&entry);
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
            state.secrets.pending.insert(entry.to_string(), Some(value.to_string()));
            state.secrets.on_stored.insert(entry.to_string(), on_stored);
        }
        self.flush_secrets();
        if self.secret_in_memory(entry) { Kept::InMemory } else { Kept::Stored }
    }

    /// Forgets a key given to [`Config::keep_secret`]: from memory now, and from the store now
    /// or, when the store does not answer, with the same tries as a deleted setting's key.
    pub fn forget_secret(&self, entry: &str) {
        {
            let mut state = self.state.lock().unwrap();
            state.secrets.pending.insert(entry.to_string(), None);
            state.secrets.on_stored.remove(entry);
        }
        self.flush_secrets();
    }

    /// Whether a key given to [`Config::keep_secret`] waits in memory for the store.
    pub fn secret_in_memory(&self, entry: &str) -> bool {
        matches!(self.state.lock().unwrap().secrets.pending.get(entry), Some(Some(_)))
    }

    /// The key of an entry that is not a setting: the one waiting in memory for the store, else
    /// the store's.
    pub fn secret(&self, entry: &str) -> Result<Option<String>, secrets::StoreError> {
        if let Some(waiting) = self.state.lock().unwrap().secrets.pending.get(entry) {
            return Ok(waiting.clone());
        }
        self.store.read(entry)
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
            state.secrets.reported.remove(entry);
        }
        let mut fresh: Vec<(&'static str, String, &'static str)> = Vec::new();
        for (operation, entry, reason) in failures {
            if state.secrets.reported.insert(entry.clone()) {
                fresh.push((operation, entry, reason));
            }
        }
        if state.secrets.left() && state.retry_due.is_none() {
            state.retry_due = Some(Instant::now() + SAVE_RETRY);
        }
        let callback = state.secrets.on_failed.clone();
        if callback.is_none() {
            state.secrets.unreported.extend(fresh);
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
            state.secrets.on_failed = Some(on_failed.clone());
            std::mem::take(&mut state.secrets.unreported)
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
        state.secrets.in_file.extend(in_file);
        state.secrets.unmoved.extend(unmoved);
        for (operation, entry, _) in &failures {
            if *operation == "migrate" {
                // Tried again with every save: reported once until it succeeds.
                state.secrets.reported.insert(entry.clone());
            }
        }
        state.secrets.unreported.extend(failures);
        state.secrets.ready = true;
        // Tried again even when `config.json` cannot be saved this run.
        if state.secrets.left() && state.retry_due.is_none() {
            state.retry_due = Some(Instant::now() + SAVE_RETRY);
        }
    }

    /// Checks and stores a value, then schedules the save. Returns the value as stored.
    pub fn set(&self, name: &str, value: Value) -> Result<Value, Invalid> {
        let (immediate, serialize) = {
            let mut state = self.state.lock().unwrap();
            let stored = self.check(&state, name, &value)?;
            Self::store(&mut state, name, stored);
            state.newer.remove(name);
            let key = self.key(name).expect("checked above");
            (key.immediate, key.serialize)
        };
        self.flush_changed_secrets();
        if serialize {
            self.schedule_save(immediate);
        }
        Ok(self.get(name))
    }

    /// Stores several values only if every one passes (`setSelectedLanguages`).
    pub fn set_many(&self, pairs: &[(&str, Value)]) -> Result<(), Invalid> {
        let mut immediate = false;
        let mut serialize = false;
        {
            let mut state = self.state.lock().unwrap();
            let mut checked = Vec::new();
            for (name, value) in pairs {
                checked.push((*name, self.check(&state, name, value)?));
            }
            for (name, value) in checked {
                let key = self.key(name).expect("checked above");
                immediate |= key.immediate;
                serialize |= key.serialize;
                Self::store(&mut state, name, value);
                state.newer.remove(name);
            }
        }
        self.flush_changed_secrets();
        if serialize {
            self.schedule_save(immediate);
        }
        Ok(())
    }

    /// Stores a value without its check, for state the backend computes itself.
    pub fn put(&self, name: &str, value: Value) {
        let serialize = self.key(name).is_some_and(|k| k.serialize);
        {
            let mut state = self.state.lock().unwrap();
            Self::store(&mut state, name, value);
            state.newer.remove(name);
        }
        self.flush_changed_secrets();
        if serialize {
            self.schedule_save(false);
        }
    }

    /// Hands changed keys to the store now, so that a key is kept before the request answers.
    fn flush_changed_secrets(&self) {
        if !self.state.lock().unwrap().secrets.pending.is_empty() {
            self.flush_secrets();
        }
    }

    /// Changes one credential without overwriting another provider's (`updateCredential`).
    pub fn update_credential(&self, map: &str, provider: &str, value: Option<&str>) -> Result<(), Invalid> {
        let invalid = || Invalid { key: map.to_string() };
        if map != "AUTH_KEYS" && map != "TRANSCRIPTION_AUTH_KEYS" {
            return Err(invalid());
        }
        let mut keys = self.get(map);
        let entry = keys.get_mut(provider).ok_or_else(invalid)?;
        *entry = value.map_or(Value::Null, |v| Value::String(v.to_string()));
        self.set(map, keys).map(|_| ())
    }

    fn schedule_save(&self, immediate: bool) {
        {
            let mut state = self.state.lock().unwrap();
            if !state.loaded || state.closed {
                return;
            }
            state.save_due = if immediate { None } else { Some(Instant::now() + DEBOUNCE) };
        }
        if immediate {
            self.save_now();
        } else {
            self.wake.notify_all();
        }
    }

    fn saver(config: std::sync::Weak<Config>) {
        loop {
            let Some(this) = config.upgrade() else { return };
            let mut state = this.state.lock().unwrap();
            if state.closed {
                return;
            }
            let due = [state.save_due, state.retry_due].into_iter().flatten().min();
            let now = Instant::now();
            match due {
                Some(due) if due <= now => {
                    if state.save_due.is_some_and(|d| d <= now) {
                        state.save_due = None;
                    }
                    if state.retry_due.is_some_and(|d| d <= now) {
                        state.retry_due = None;
                    }
                    drop(state);
                    this.save_now();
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
                    return secrets::file_value(k.name, &value, &state.secrets.in_file).map(|v| (k.name.to_string(), v));
                }
                if k.name == "DIRECT_VOICE_SETTINGS" {
                    // Readable by 0.4 while the new choices are unchanged.
                    return Some((k.name.to_string(), crate::voice_settings::file_direct(&value)));
                }
                if k.name == "VOICE_SETTINGS" {
                    // Readable by 0.5 while the new engine readings are unchanged.
                    return Some((k.name.to_string(), crate::voice_settings::file_voice(&value)));
                }
                // A newer version's value this one cannot use goes back as it was.
                Some((k.name.to_string(), state.newer.get(k.name).cloned().unwrap_or(value)))
            })
            .collect();
        // The mark goes after this version's keys, the keys it does not know after it.
        if !state.newest_saving_version.is_empty() {
            snapshot.insert(NEWEST_SAVING_VERSION.into(), Value::String(state.newest_saving_version.clone()));
        }
        snapshot.extend(state.unknown.iter().map(|(key, value)| (key.clone(), value.clone())));
        snapshot
    }

    /// Writes `config.json` now (`saveConfigToFile`), after handing changed keys to the store.
    pub fn save_now(&self) {
        self.save(false);
    }

    /// The start-up save: as [`Config::save_now`], but the file is left alone when it already
    /// holds what would be written (#560). Starting a version then does not rewrite the file of
    /// another one, and does not touch it at all when nothing changed. On Unix a file others may
    /// read is written anyway, so that it becomes the owner's only.
    fn save_if_changed(&self) {
        self.save(true);
    }

    fn save(&self, only_if_changed: bool) {
        let has_secrets = self.state.lock().unwrap().secrets.left();
        if has_secrets {
            self.flush_secrets();
        }
        let _file = self.file_lock.lock().unwrap();
        let snapshot = {
            let state = self.state.lock().unwrap();
            if !state.loaded {
                return;
            }
            let snapshot = self.snapshot(&state);
            // The comparison is by keys and values; the order of the keys does not matter.
            if only_if_changed && snapshot == state.saved && owner_only(&self.path()) {
                return;
            }
            snapshot
        };
        let result = write_config(&self.path(), &Value::Object(snapshot));
        let mut state = self.state.lock().unwrap();
        match result {
            Ok(()) => {
                let recovered = state.save_failed;
                state.save_failed = false;
                state.failure_reason = None;
                // Keys the store has not taken are tried again.
                state.retry_due = state.secrets.left().then(|| Instant::now() + SAVE_RETRY);
                let callback = state.on_recovered.clone();
                drop(state);
                if recovered {
                    if let Some(callback) = callback {
                        callback();
                    }
                }
            }
            Err(error) => {
                let reason = failure_reason(&error);
                self.failed(state, reason, true);
            }
        }
    }

    fn failed(&self, mut state: MutexGuard<'_, State>, reason: &str, retry: bool) {
        let first = !state.save_failed;
        state.save_failed = true;
        state.failure_reason = Some(reason.to_string());
        if retry && state.retry_due.is_none() {
            state.retry_due = Some(Instant::now() + SAVE_RETRY);
        }
        let callback = state.on_failed.clone();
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
    pub fn set_save_callbacks(&self, on_failed: SaveFailed, on_recovered: SaveRecovered) {
        let pending = {
            let mut state = self.state.lock().unwrap();
            state.on_failed = Some(on_failed.clone());
            state.on_recovered = Some(on_recovered);
            state.save_failed.then(|| state.failure_reason.clone()).flatten()
        };
        if let Some(reason) = pending {
            on_failed(&reason, &self.path());
        }
    }

    /// Saves what is pending and stops the saver.
    pub fn close(&self) {
        let pending = {
            let state = self.state.lock().unwrap();
            state.save_due.is_some() || state.retry_due.is_some()
        };
        if pending {
            self.save_now();
        }
        self.state.lock().unwrap().closed = true;
        self.wake.notify_all();
    }

    fn load(&self) {
        {
            let mut state = self.state.lock().unwrap();
            state.loaded = false;
            state.loading = true;
        }
        let result = self.read_file();
        match result {
            Ok(data) => {
                self.apply_saved(data);
                // The store takes the file's keys before the file is written without them.
                self.load_secrets();
                let mut state = self.state.lock().unwrap();
                state.loading = false;
                state.loaded = true;
                drop(state);
                self.save_if_changed();
            }
            Err(_) => {
                // The file stays as it is; the keys in the store are still used.
                self.load_secrets();
                let mut state = self.state.lock().unwrap();
                state.loading = false;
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
                self.state.lock().unwrap().unreadable_backup = Some(backup);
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
    fn apply_saved(&self, mut data: Map<String, Value>) {
        let saved = data.clone();
        self.state.lock().unwrap().saved = data.clone();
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
            // The retired engines load as none: the user chooses again, as on a first start. Up
            // to 0.5 a saved Whisper moved to speech.cpp instead (#288).
            if key == "SELECTED_TRANSCRIPTION_ENGINE"
                && [crate::languages::RETIRED_WHISPER_ENGINE, crate::languages::RETIRED_GOOGLE_ENGINE]
                    .iter()
                    .any(|retired| value.as_str() == Some(retired))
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
                    newer.insert(key.clone(), value.clone());
                }
                Err(_) => {}
            }
        }
        {
            let mut state = self.state.lock().unwrap();
            state.invalid_saved_api_urls = invalid_urls;
            state.unknown = unknown;
            state.newer = newer;
            state.newest_saving_version = if from_newer { marked.unwrap_or_default() } else { self.env.version.clone() };
        }
        // Written for 0.5 and earlier, which migrate a file without it (`LOCAL_ASR_MIGRATION_LATEST`).
        self.put_loading("LOCAL_ASR_MIGRATION", json!(LOCAL_ASR_MIGRATION_LATEST));
        self.migrate_usage_presets(&saved);
        self.migrate_speech_servers(&saved);
        self.migrate_realtime_server(&saved);
        self.migrate_tray_companion(&saved);
        // The update channel the user chose stays (#466); until a choice it follows the running
        // version, as it always did: a beta build is on the beta channel.
        if !self.get_bool("RELEASE_CHANNEL_CHOSEN") {
            let channel = if ["-beta", "-rc"].iter().any(|m| self.env.version.contains(m)) { "beta" } else { "stable" };
            self.put_loading("SELECTED_RELEASE_CHANNEL", json!(channel));
        }
        self.apply_installer_language();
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
    /// feature, as before; a new install (nothing saved) keeps the default, the basic preset. A
    /// file that could not be read loads as nothing saved, so it counts as a new install.
    fn migrate_usage_presets(&self, saved: &Map<String, Value>) {
        if !saved.is_empty() && !saved.contains_key("USAGE_PRESETS") {
            self.set_loading("USAGE_PRESETS", json!(["all"]));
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

    /// The tray companion graduated from the experimental features (#355): it lives in the tray in
    /// every run, and only its hexagram has a switch. A file saved before keeps the feature as
    /// `EXPERIMENTAL_FEATURES.tray_companion`, which the features' check now drops: the hexagram
    /// takes its value. On stays on; off or absent stays off. A file that already has
    /// `TRAY_COMPANION_HEXAGRAM` keeps what it says.
    fn migrate_tray_companion(&self, saved: &Map<String, Value>) {
        if saved.contains_key("TRAY_COMPANION_HEXAGRAM") {
            return;
        }
        if saved.get("EXPERIMENTAL_FEATURES").and_then(|features| features.get("tray_companion")).and_then(Value::as_bool) == Some(true) {
            self.set_loading("TRAY_COMPANION_HEXAGRAM", json!(true));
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

    /// `revalidate_selected_models`: a saved model no longer offered moves to the first offered.
    pub fn revalidate_selected_models(&self) {
        for (selected, list) in [
            ("SELECTED_PLAMO_MODEL", "SELECTABLE_PLAMO_MODEL_LIST"),
            ("SELECTED_GEMINI_MODEL", "SELECTABLE_GEMINI_MODEL_LIST"),
            ("SELECTED_OPENAI_MODEL", "SELECTABLE_OPENAI_MODEL_LIST"),
            ("SELECTED_GROQ_MODEL", "SELECTABLE_GROQ_MODEL_LIST"),
            ("SELECTED_OPENROUTER_MODEL", "SELECTABLE_OPENROUTER_MODEL_LIST"),
            ("SELECTED_LMSTUDIO_MODEL", "SELECTABLE_LMSTUDIO_MODEL_LIST"),
            ("SELECTED_OPENAI_COMPATIBLE_MODEL", "SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST"),
            ("SELECTED_OLLAMA_MODEL", "SELECTABLE_OLLAMA_MODEL_LIST"),
            ("SELECTED_GROQ_WHISPER_MODEL", "SELECTABLE_GROQ_WHISPER_MODEL_LIST"),
            ("SELECTED_OPENAI_WHISPER_MODEL", "SELECTABLE_OPENAI_WHISPER_MODEL_LIST"),
            ("SELECTED_CUSTOM_WHISPER_MODEL", "SELECTABLE_CUSTOM_WHISPER_MODEL_LIST"),
            ("SELECTED_DEEPGRAM_MODEL", "SELECTABLE_DEEPGRAM_MODEL_LIST"),
        ] {
            let current = self.get(selected);
            let offered = self.get(list);
            let Some(offered) = offered.as_array() else { continue };
            if !offered.is_empty() && !current.is_null() && !offered.contains(&current) {
                let _ = self.set(selected, offered[0].clone());
            }
        }
    }
}

impl Drop for Config {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
        }
        self.wake.notify_all();
    }
}

fn local_stamp() -> String {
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
pub(crate) fn write_config(path: &Path, value: &Value) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    let _lock = lock::FileLock::acquire(&path.with_file_name("config.json.lock"))?;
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

mod lock {
    //! The byte lock on `config.json.lock` (`_configFileLock`): `flock` on Linux, a lock on the
    //! first byte on Windows, so the Rust and the Python backends exclude each other.
    use super::*;

    pub struct FileLock {
        file: File,
    }

    impl FileLock {
        pub fn acquire(path: &Path) -> io::Result<Self> {
            let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("the settings lock is not a regular file"));
            }
            imp::lock(&file)?;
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

        pub fn lock(file: &File) -> io::Result<()> {
            loop {
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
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

        pub fn lock(file: &File) -> io::Result<()> {
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            let ok = unsafe { LockFileEx(file.as_raw_handle() as _, LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &mut overlapped) };
            if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
        }

        pub fn unlock(file: &File) {
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            unsafe { UnlockFileEx(file.as_raw_handle() as _, 0, 1, 0, &mut overlapped) };
        }
    }
}
