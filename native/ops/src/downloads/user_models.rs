//! Model files the user registers under a name, listed next to the reviewed catalog
//! ([`src-python/models/model_downloads/user_models.py`], #403).
//!
//! A registration only remembers where a file is: nothing is copied, moved, downloaded or
//! deleted, and removing a registration leaves the file alone. Using a registered model is a
//! separate request that writes its paths into the settings through the same checks as applying
//! a download.
//!
//! The registrations live in `user_models.json` next to config.json, in the format Python
//! writes, so either core reads what the other saved. Each file is recorded with its size and
//! modification time (nanoseconds since 1970); a file that is gone or differs is reported as
//! `missing` or `changed` and cannot be used until it is registered again. No SHA-256 is
//! computed. Names and paths are the user's own data and are never logged here.
//!
//! [`src-python/models/model_downloads/user_models.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/user_models.py

use serde_json::{Map, Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use super::Error;

pub const FILE_NAME: &str = "user_models.json";
const FORMAT_VERSION: u64 = 1;
const NAME_LIMIT: usize = 80;
const PATH_LIMIT: usize = 4096;
const MODEL_LIMIT: usize = 200;

/// The roles a target takes and the suffix of each, as its kind declares them
/// ([`super::catalog::Kind::user_files`]); `model` is required, the RVC index is not. Empty for a
/// target that takes no model of one's own, and for one that is not a target.
pub fn suffixes(target: &str) -> &'static [(&'static str, &'static str)] {
    super::catalog::kind(target).map_or(&[], |kind| kind.user_files)
}

/// Whether a model of one's own may be registered for `target` (`catalog::speech_field`, and RVC).
pub fn registrable(target: &str) -> bool {
    !suffixes(target).is_empty()
}

/// A name as Python's `valid_name`: 1 to 80 characters, no surrounding space, all printable.
pub fn valid_name(name: &str) -> bool {
    let count = name.chars().count();
    name == name.trim() && count > 0 && count <= NAME_LIMIT && name.chars().all(printable)
}

/// Python's `str.isprintable` for the characters a name may hold: no control, format,
/// separator other than the plain space, or unassigned characters. Rust has no Unicode
/// category table in std, so this refuses the categories that matter in practice.
fn printable(ch: char) -> bool {
    !(ch.is_control()
        || matches!(ch, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
        || (ch.is_whitespace() && ch != ' '))
}

pub(super) fn same_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        let norm = |p: &str| p.replace('/', "\\").to_lowercase();
        norm(a) == norm(b)
    } else {
        Path::new(a) == Path::new(b)
    }
}

fn mtime_ns(meta: &fs::Metadata) -> Option<i64> {
    let modified = meta.modified().ok()?;
    Some(match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).ok()?,
        Err(before) => -i64::try_from(before.duration().as_nanos()).ok()?,
    })
}

/// `{path, size, mtime_ns}` of a regular file (links followed), or `user_model_file_missing`.
fn file_record(path: &str) -> Result<Value, Error> {
    let meta = fs::metadata(path).map_err(|_| Error::Code("user_model_file_missing"))?;
    if !meta.is_file() {
        return Err(Error::Code("user_model_file_missing"));
    }
    let mtime = mtime_ns(&meta).ok_or(Error::Code("user_model_file_missing"))?;
    Ok(json!({ "path": path, "size": meta.len(), "mtime_ns": mtime }))
}

/// `ok`, `missing` or `changed` for one recorded file.
fn file_status(record: &Value) -> &'static str {
    match record["path"].as_str().map(file_record) {
        Some(Ok(current)) if current["size"] == record["size"] && current["mtime_ns"] == record["mtime_ns"] => "ok",
        Some(Ok(_)) => "changed",
        _ => "missing",
    }
}

fn file_total(files: &Map<String, Value>) -> Option<u64> {
    files.values().try_fold(0_u64, |sum, file| sum.checked_add(file["size"].as_u64()?))
}

fn valid_row(row: &Value) -> bool {
    let Some(target) = row["target"].as_str().filter(|t| registrable(t)) else { return false };
    let Some(files) = row["files"].as_object() else { return false };
    let roles = suffixes(target);
    row["id"].as_str().is_some_and(|id| !id.trim().is_empty())
        && row["name"].as_str().is_some_and(valid_name)
        && files.contains_key("model")
        && files.keys().all(|k| roles.iter().any(|(r, _)| r == k))
        && files.values().all(|f| f["path"].as_str().is_some_and(|path| !path.trim().is_empty()) && f["mtime_ns"].is_i64())
        && file_total(files).is_some()
}

/// Writes a whole file through a temporary file in the same folder and a rename, so that a
/// reader never sees it half-written. The temporary file is removed when anything fails.
pub(super) fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temporary = parent.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut output = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        output.write_all(text.as_bytes())?;
        output.sync_all()?;
        drop(output);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// The registrations of one state directory. Every method is safe to call from any thread.
pub struct UserModels {
    path: PathBuf,
    lock: Mutex<()>,
}

impl UserModels {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        UserModels { path: path.into(), lock: Mutex::new(()) }
    }

    fn read(&self) -> Result<Vec<Value>, Error> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(Error::Code("user_models_unreadable")),
        };
        let data: Value = serde_json::from_str(&text).map_err(|_| Error::Code("user_models_unreadable"))?;
        match (&data["version"], data["models"].as_array()) {
            // A file of a newer version or edited by hand is left as it is, never overwritten.
            (version, Some(models)) if version.as_u64() == Some(FORMAT_VERSION) && models.iter().all(valid_row) => Ok(models.clone()),
            _ => Err(Error::Code("user_models_unreadable")),
        }
    }

    fn write(&self, models: Vec<Value>) -> Result<(), Error> {
        let text = serde_json::to_string_pretty(&json!({ "version": FORMAT_VERSION, "models": models })).expect("plain JSON");
        write_atomically(&self.path, &text).map_err(|_| Error::Code("user_models_write_failed"))
    }

    fn view(row: &Value) -> Value {
        let files = row["files"].as_object().cloned().unwrap_or_default();
        let statuses: Vec<&str> = files.values().map(file_status).collect();
        let status = if statuses.contains(&"missing") { "missing" } else if statuses.contains(&"changed") { "changed" } else { "ok" };
        let paths: Map<String, Value> = files.iter().map(|(role, f)| (role.clone(), f["path"].clone())).collect();
        let total = file_total(&files);
        json!({
            "id": row["id"], "target": row["target"], "name": row["name"], "paths": paths,
            "total_bytes": total, "registered_at": row.get("registered_at").cloned().unwrap_or(Value::Null), "status": status,
        })
    }

    fn state_locked(&self) -> Value {
        match self.read() {
            Ok(models) => json!({ "models": models.iter().map(Self::view).collect::<Vec<_>>() }),
            Err(error) => json!({ "models": [], "error_code": error.to_string() }),
        }
    }

    /// `{models: [{id, target, name, paths, total_bytes, registered_at, status}]}`, and
    /// `error_code` when the file cannot be read.
    pub fn state(&self) -> Value {
        let _held = self.lock.lock().unwrap();
        self.state_locked()
    }

    /// Adds `{target, name, paths: {role: path}}`. The file must exist; it is not opened.
    pub fn register(&self, request: &Value) -> Result<Value, Error> {
        let invalid = Error::Code("user_model_invalid");
        let fields = request.as_object().filter(|o| o.len() == 3 && ["target", "name", "paths"].iter().all(|k| o.contains_key(*k)));
        let Some(fields) = fields else { return Err(invalid) };
        let Some(target) = fields["target"].as_str().filter(|t| registrable(t)) else { return Err(invalid) };
        let Some(paths) = fields["paths"].as_object() else { return Err(invalid) };
        let Some(name) = fields["name"].as_str().filter(|n| valid_name(n)) else { return Err(Error::Code("user_model_name_invalid")) };
        let roles = suffixes(target);
        if !paths.contains_key("model") || !paths.keys().all(|k| roles.iter().any(|(r, _)| r == k)) {
            return Err(invalid);
        }
        let mut files = Map::new();
        for (role, path) in paths {
            let Some(path) = path.as_str().filter(|p| !p.is_empty() && p.len() <= PATH_LIMIT && !p.contains('\0') && *p == p.trim() && Path::new(p).is_absolute())
            else {
                return Err(Error::Code("user_model_path_invalid"));
            };
            let suffix = roles.iter().find(|(r, _)| r == role).map(|(_, s)| *s).unwrap_or_default();
            if !path.to_lowercase().ends_with(suffix) {
                return Err(Error::Code("user_model_file_type"));
            }
            files.insert(role.clone(), Value::Null);
        }
        for (role, slot) in files.iter_mut() {
            *slot = file_record(paths[role].as_str().unwrap_or_default())?;
        }
        let model_path = paths["model"].as_str().unwrap_or_default();
        let _held = self.lock.lock().unwrap();
        let mut models = self.read()?;
        if models.len() >= MODEL_LIMIT {
            return Err(Error::Code("user_model_limit"));
        }
        let taken = models.iter().any(|row| {
            row["target"] == target && (row["name"] == name || row["files"]["model"]["path"].as_str().is_some_and(|p| same_path(p, model_path)))
        });
        if taken {
            return Err(Error::Code("user_model_exists"));
        }
        let id = format!("user-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let registered_at = super::registered_at(jiff::Timestamp::now());
        models.push(json!({ "id": id, "target": target, "name": name, "files": files, "registered_at": registered_at }));
        self.write(models)?;
        Ok(self.state_locked())
    }

    /// Forgets `{id}`. The files stay where they are, and settings that name them keep them.
    pub fn remove(&self, request: &Value) -> Result<Value, Error> {
        let Some(id) = request.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("id")).and_then(Value::as_str) else {
            return Err(Error::Code("user_model_invalid"));
        };
        let _held = self.lock.lock().unwrap();
        let models = self.read()?;
        let count = models.len();
        let kept: Vec<Value> = models.into_iter().filter(|row| row["id"] != id).collect();
        if kept.len() == count {
            return Err(Error::Code("user_model_unknown"));
        }
        self.write(kept)?;
        Ok(self.state_locked())
    }

    /// The target and `[(role, path)]` of a registration whose files are as recorded.
    ///
    /// Errors: `user_model_unknown`, `user_model_missing`, `user_model_changed`.
    pub fn usable(&self, id: &str) -> Result<(String, Vec<(String, String)>), Error> {
        let row = {
            let _held = self.lock.lock().unwrap();
            self.read()?.into_iter().find(|row| row["id"] == id)
        };
        let Some(row) = row else { return Err(Error::Code("user_model_unknown")) };
        let view = Self::view(&row);
        match view["status"].as_str() {
            Some("ok") => {}
            Some("missing") => return Err(Error::Code("user_model_missing")),
            _ => return Err(Error::Code("user_model_changed")),
        }
        let paths = view["paths"].as_object().map(|o| o.iter().map(|(r, p)| (r.clone(), p.as_str().unwrap_or_default().to_string())).collect()).unwrap_or_default();
        Ok((view["target"].as_str().unwrap_or_default().to_string(), paths))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, UserModels, String) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("voice.gguf");
        fs::write(&file, b"GGUF").unwrap();
        let models = UserModels::new(dir.path().join(FILE_NAME));
        (dir, models, file.to_string_lossy().into_owned())
    }

    #[test]
    fn a_registered_file_is_listed_and_usable_until_it_changes() {
        let (_dir, models, file) = setup();
        let state = models.register(&json!({ "target": "japanese", "name": "My voice", "paths": { "model": file } })).unwrap();
        let row = &state["models"][0];
        assert_eq!((row["name"].as_str(), row["status"].as_str(), row["total_bytes"].as_u64()), (Some("My voice"), Some("ok"), Some(4)));
        let id = row["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("user-"));
        assert_eq!(models.usable(&id).unwrap(), ("japanese".to_string(), vec![("model".to_string(), file.clone())]));
        fs::write(&file, b"GGUF but longer").unwrap();
        assert_eq!(models.state()["models"][0]["status"], "changed");
        assert_eq!(models.usable(&id).unwrap_err().to_string(), "user_model_changed");
        fs::remove_file(&file).unwrap();
        assert_eq!(models.state()["models"][0]["status"], "missing");
        models.remove(&json!({ "id": id })).unwrap();
        assert_eq!(models.state()["models"], json!([]));
    }

    #[test]
    fn bad_requests_are_refused_and_change_nothing() {
        let (dir, models, file) = setup();
        let relative = "voice.gguf";
        let cases = [
            (json!({ "target": "ocr", "name": "x", "paths": { "model": file } }), "user_model_invalid"),
            (json!({ "target": "japanese", "name": " x", "paths": { "model": file } }), "user_model_name_invalid"),
            (json!({ "target": "japanese", "name": "a\nb", "paths": { "model": file } }), "user_model_name_invalid"),
            (json!({ "target": "japanese", "name": "x", "paths": { "index": file } }), "user_model_invalid"),
            (json!({ "target": "japanese", "name": "x", "paths": { "model": relative } }), "user_model_path_invalid"),
            (json!({ "target": "rvc", "name": "x", "paths": { "model": file } }), "user_model_file_type"),
            (json!({ "target": "japanese", "name": "x", "paths": { "model": dir.path().join("none.gguf") } }), "user_model_file_missing"),
        ];
        for (request, code) in cases {
            assert_eq!(models.register(&request).unwrap_err().to_string(), code, "{request}");
        }
        assert!(!dir.path().join(FILE_NAME).exists());
        models.register(&json!({ "target": "japanese", "name": "x", "paths": { "model": file } })).unwrap();
        assert_eq!(models.register(&json!({ "target": "japanese", "name": "y", "paths": { "model": file } })).unwrap_err().to_string(), "user_model_exists");
        assert_eq!(models.register(&json!({ "target": "japanese", "name": "x", "paths": { "model": file } })).unwrap_err().to_string(), "user_model_exists");
        // The same file may serve another target.
        models.register(&json!({ "target": "multilingual", "name": "x", "paths": { "model": file } })).unwrap();
        assert_eq!(models.remove(&json!({ "id": "user-none" })).unwrap_err().to_string(), "user_model_unknown");
    }

    #[test]
    fn an_unreadable_file_is_reported_and_never_overwritten() {
        let (dir, models, file) = setup();
        fs::write(dir.path().join(FILE_NAME), b"{ not json").unwrap();
        assert_eq!(models.state()["error_code"], "user_models_unreadable");
        let request = json!({ "target": "japanese", "name": "x", "paths": { "model": file } });
        assert_eq!(models.register(&request).unwrap_err().to_string(), "user_models_unreadable");
        assert_eq!(fs::read(dir.path().join(FILE_NAME)).unwrap(), b"{ not json");
    }

    fn stored(file: &str) -> Value {
        let size = fs::metadata(file).unwrap().len();
        json!({ "id": "user-0123456789ab", "target": "japanese", "name": "Mine", "files": { "model": { "path": file, "size": size, "mtime_ns": 1 } } })
    }

    #[test]
    fn a_file_with_a_row_this_version_cannot_trust_is_not_read_and_stays_as_it_was() {
        let (dir, models, file) = setup();
        let path = dir.path().join(FILE_NAME);
        let write = |version: Value, rows: Vec<Value>| fs::write(&path, serde_json::to_string(&json!({ "version": version, "models": rows })).unwrap()).unwrap();
        write(json!(FORMAT_VERSION), vec![stored(&file)]);
        assert_eq!(models.state()["models"].as_array().unwrap().len(), 1, "the file as written is read");
        let mut broken: Vec<(String, Value)> = Vec::new();
        for (field, value) in [("id", json!(1)), ("id", json!("")), ("name", json!("")), ("target", json!("ocr")), ("files", json!([]))] {
            let mut row = stored(&file);
            row[field] = value.clone();
            broken.push((format!("{field}={value}"), row));
        }
        for (field, value) in [("path", json!(1)), ("path", json!("")), ("size", json!(-1)), ("size", json!("4")), ("mtime_ns", json!(1.5))] {
            let mut row = stored(&file);
            row["files"]["model"][field] = value.clone();
            broken.push((format!("model {field}={value}"), row));
        }
        let mut large = stored(&file);
        large["target"] = json!("rvc");
        large["files"]["model"]["size"] = json!(u64::MAX - 1);
        large["files"]["index"] = json!({"path": "voice.index", "size": 1, "mtime_ns": 1});
        assert!(valid_row(&large));
        assert_eq!(UserModels::view(&large)["total_bytes"], u64::MAX);
        large["files"]["model"]["size"] = json!(u64::MAX);
        broken.push(("overflowing file total".into(), large));
        let mut no_model = stored(&file);
        no_model["files"] = json!({ "index": no_model["files"]["model"].clone() });
        broken.push(("no model".into(), no_model));
        let mut stray = stored(&file);
        stray["files"]["index"] = stray["files"]["model"].clone();
        broken.push(("an index for a speech model".into(), stray));
        for (why, row) in broken {
            write(json!(FORMAT_VERSION), vec![stored(&file), row]);
            let before = fs::read(&path).unwrap();
            assert_eq!(models.state()["error_code"], "user_models_unreadable", "{why}");
            assert_eq!(fs::read(&path).unwrap(), before, "{why}");
        }
        write(json!(FORMAT_VERSION + 1), vec![stored(&file)]);
        assert_eq!(models.state()["error_code"], "user_models_unreadable", "a newer version");
        write(json!(null), vec![stored(&file)]);
        assert_eq!(models.state()["error_code"], "user_models_unreadable", "no version");
        // A file that cannot be read at all is not an empty list either; only no file is.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert_eq!(models.state()["error_code"], "user_models_unreadable");
        fs::remove_dir(&path).unwrap();
        assert_eq!(models.state(), json!({ "models": [] }));
    }

    #[test]
    fn a_name_is_printable_trimmed_and_at_most_80_characters() {
        assert!(valid_name("My voice") && valid_name("声のモデル") && valid_name(&"a".repeat(NAME_LIMIT)));
        assert!(!valid_name(&"a".repeat(NAME_LIMIT + 1)));
        for name in ["", " x", "x ", "a\tb", "a\u{200B}b", "a\u{00AD}b", "a\u{202E}b", "a\u{FEFF}b", "a\u{2028}b", "a\u{3000}b"] {
            assert!(!valid_name(name), "{name:?}");
        }
    }

    #[test]
    fn a_path_is_the_same_in_the_spellings_of_its_system() {
        assert!(same_path("models/voice.gguf", "models/voice.gguf"));
        assert!(!same_path("models/voice.gguf", "models/other.gguf"));
        if cfg!(windows) {
            // Windows paths ignore case and take either separator.
            assert!(same_path("C:/Models/Voice.gguf", "c:\\models\\voice.gguf"));
        } else {
            assert!(same_path("models//voice.gguf", "models/voice.gguf"));
            assert!(!same_path("Models/voice.gguf", "models/voice.gguf"));
        }
    }

    #[test]
    fn requests_name_exactly_their_fields_and_roles() {
        let (dir, models, file) = setup();
        let index = dir.path().join("voice.index");
        let pth = dir.path().join("voice.pth");
        fs::write(&index, b"I").unwrap();
        fs::write(&pth, b"P").unwrap();
        let (index, pth) = (index.to_string_lossy().into_owned(), pth.to_string_lossy().into_owned());
        let extra = json!({ "target": "japanese", "name": "x", "paths": { "model": file }, "more": 1 });
        assert_eq!(models.register(&extra).unwrap_err().to_string(), "user_model_invalid");
        let stray = json!({ "target": "japanese", "name": "x", "paths": { "model": file, "index": index } });
        assert_eq!(models.register(&stray).unwrap_err().to_string(), "user_model_invalid");
        // RVC takes a model and its index, each of its own suffix.
        let state = models.register(&json!({ "target": "rvc", "name": "Voice", "paths": { "model": pth, "index": index } })).unwrap();
        assert_eq!(state["models"][0]["paths"], json!({ "model": pth, "index": index }));
        let swapped = json!({ "target": "rvc", "name": "Swapped", "paths": { "model": index, "index": pth } });
        assert_eq!(models.register(&swapped).unwrap_err().to_string(), "user_model_file_type");
        // Another file under a name already taken for the target is refused too.
        let other = dir.path().join("other.pth");
        fs::write(&other, b"O").unwrap();
        let same_name = json!({ "target": "rvc", "name": "Voice", "paths": { "model": other.to_string_lossy() } });
        assert_eq!(models.register(&same_name).unwrap_err().to_string(), "user_model_exists");
    }

    #[test]
    fn a_file_rewritten_to_the_same_size_is_changed_and_a_missing_one_is_not_usable() {
        let (_dir, models, file) = setup();
        let state = models.register(&json!({ "target": "japanese", "name": "x", "paths": { "model": file } })).unwrap();
        let id = state["models"][0]["id"].as_str().unwrap().to_string();
        // Same size, another time: the file is not the one registered.
        let later = fs::metadata(&file).unwrap().modified().unwrap() + std::time::Duration::from_secs(60);
        fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        assert_eq!(models.state()["models"][0]["status"], "changed");
        assert_eq!(models.usable(&id).unwrap_err().to_string(), "user_model_changed");
        fs::remove_file(&file).unwrap();
        assert_eq!(models.usable(&id).unwrap_err().to_string(), "user_model_missing");
        assert_eq!(models.usable("user-none").unwrap_err().to_string(), "user_model_unknown");
    }

    #[test]
    fn a_time_before_1970_is_recorded_as_negative_nanoseconds() {
        let (dir, models, file) = setup();
        let before = UNIX_EPOCH - std::time::Duration::from_secs(2);
        fs::File::options().write(true).open(&file).unwrap().set_modified(before).unwrap();
        models.register(&json!({ "target": "japanese", "name": "old", "paths": { "model": file } })).unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(dir.path().join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(saved["models"][0]["files"]["model"]["mtime_ns"], -2_000_000_000i64);
        assert_eq!(models.state()["models"][0]["status"], "ok");
    }

    #[test]
    fn name_validation_counts_scalars_and_rejects_control_and_format_characters() {
        assert!(valid_name("猫"));
        let eighty = "🐾".repeat(NAME_LIMIT);
        assert!(valid_name(&eighty));
        assert!(!valid_name(&format!("{eighty}\u{0301}")));
        for ch in ['\u{007F}', '\u{009F}', '\u{00A0}', '\u{061C}', '\u{180E}', '\u{206F}', '\u{FFFB}'] {
            assert!(!valid_name(&format!("a{ch}b")), "{ch:?}");
        }
    }

    #[test]
    fn path_validation_enforces_byte_limit_trim_nul_and_case_insensitive_suffix() {
        let (dir, models, file) = setup();
        let prefix = format!("{}{}", dir.path().to_string_lossy(), std::path::MAIN_SEPARATOR);
        let suffix = ".gguf";
        let budget = PATH_LIMIT - prefix.len() - suffix.len();
        let multibyte = "猫".repeat(budget / 3);
        let pad = "a".repeat(budget % 3);
        let exact = format!("{prefix}{multibyte}{pad}{suffix}");
        assert_eq!(exact.len(), PATH_LIMIT);
        assert_eq!(
            models.register(&json!({ "target": "japanese", "name": "exact", "paths": { "model": exact } })).unwrap_err().to_string(),
            "user_model_file_missing"
        );
        let over = format!("{prefix}{multibyte}{pad}b{suffix}");
        assert_eq!(over.len(), PATH_LIMIT + 1);
        assert_eq!(
            models.register(&json!({ "target": "japanese", "name": "over", "paths": { "model": over } })).unwrap_err().to_string(),
            "user_model_path_invalid"
        );

        for bad in [String::new(), format!("{file} "), format!("{file}\u{3000}"), format!("{file}\0")] {
            assert_eq!(
                models.register(&json!({ "target": "japanese", "name": "bad", "paths": { "model": bad } })).unwrap_err().to_string(),
                "user_model_path_invalid",
                "{bad:?}"
            );
        }

        let upper_pth = dir.path().join("voice.PtH");
        fs::write(&upper_pth, b"P").unwrap();
        models.register(&json!({ "target": "rvc", "name": "upper", "paths": { "model": upper_pth } })).unwrap();
        let wrong_ext = dir.path().join("voice.pth.tmp");
        fs::write(&wrong_ext, b"P").unwrap();
        assert_eq!(
            models.register(&json!({ "target": "rvc", "name": "wrong", "paths": { "model": wrong_ext } })).unwrap_err().to_string(),
            "user_model_file_type"
        );
    }

    #[test]
    fn status_prioritizes_missing_over_changed_and_detects_shrunk_files_with_same_mtime() {
        let (dir, models, _) = setup();
        let pth = dir.path().join("voice.pth");
        let idx = dir.path().join("voice.index");
        fs::write(&pth, b"1234").unwrap();
        fs::write(&idx, b"5678").unwrap();
        let orig_mtime = fs::metadata(&pth).unwrap().modified().unwrap();
        models.register(&json!({ "target": "rvc", "name": "rvc", "paths": { "model": pth, "index": idx } })).unwrap();

        // Shrink model while preserving its exact mtime: must report changed.
        fs::write(&pth, b"12").unwrap();
        fs::File::options().write(true).open(&pth).unwrap().set_modified(orig_mtime).unwrap();
        assert_eq!(models.state()["models"][0]["status"], "changed");

        // Index changed ("index" sorts before "model") while model is missing: missing wins.
        fs::write(&idx, b"56789").unwrap();
        fs::remove_file(&pth).unwrap();
        assert_eq!(models.state()["models"][0]["status"], "missing");
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_same_path_keeps_leading_dot_distinct_and_ignores_trailing_slash() {
        assert!(same_path("猫/./a/.", "猫/a"));
        assert!(!same_path("./猫", "猫"));
        assert!(!same_path(".", ""));
        assert!(!same_path("a/../b", "b"));
        assert!(!same_path("/", ""));
        assert!(!same_path("/a", "a"));
        assert!(same_path("/a///", "/a"));
        assert!(same_path("/a/", "/a"));
    }

    #[test]
    fn register_checks_exact_limit_case_sensitive_names_and_error_priority() {
        let (dir, models, file) = setup();
        // Priority: non-object paths fails with user_model_invalid before name validation.
        assert_eq!(
            models.register(&json!({ "target": "japanese", "name": "", "paths": "not-an-object" })).unwrap_err().to_string(),
            "user_model_invalid"
        );
        // RVC refuses unknown extra roles.
        let pth = dir.path().join("v.pth");
        fs::write(&pth, b"P").unwrap();
        assert_eq!(
            models.register(&json!({ "target": "rvc", "name": "x", "paths": { "model": pth, "other": pth } })).unwrap_err().to_string(),
            "user_model_invalid"
        );

        // Names are case-sensitive: "Voice" and "VOICE" may coexist on the same target.
        let other = dir.path().join("other.gguf");
        fs::write(&other, b"G").unwrap();
        models.register(&json!({ "target": "japanese", "name": "Voice", "paths": { "model": file } })).unwrap();
        models.register(&json!({ "target": "japanese", "name": "VOICE", "paths": { "model": other } })).unwrap();

        // Populate 199 rows: 200th succeeds, 201st hits user_model_limit even on duplicate name.
        let rows: Vec<Value> = (0..199)
            .map(|i| json!({
                "id": format!("user-{i:012}"),
                "target": "japanese",
                "name": format!("n{i}"),
                "files": { "model": { "path": format!("/d/{i}.gguf"), "size": 1, "mtime_ns": 1 } }
            }))
            .collect();
        fs::write(dir.path().join(FILE_NAME), serde_json::to_string(&json!({ "version": FORMAT_VERSION, "models": rows })).unwrap()).unwrap();
        models.register(&json!({ "target": "japanese", "name": "n199", "paths": { "model": file } })).unwrap();
        assert_eq!(
            models.register(&json!({ "target": "japanese", "name": "n199", "paths": { "model": other } })).unwrap_err().to_string(),
            "user_model_limit"
        );
    }

    #[test]
    fn remove_usable_stored_validation_and_zero_byte_views_handle_edge_cases() {
        let (dir, models, file) = setup();
        let path = dir.path().join(FILE_NAME);

        // remove: rejects extra keys, preserves case-differing IDs, removes all duplicates.
        let write_rows = |version: u64, rows: Vec<Value>| {
            fs::write(&path, serde_json::to_string(&json!({ "version": version, "models": rows })).unwrap()).unwrap();
        };
        let row_with = |id: &str, name: &str, f: &str| {
            let size = fs::metadata(f).map(|m| m.len()).unwrap_or(1);
            json!({ "id": id, "target": "japanese", "name": name, "files": { "model": { "path": f, "size": size, "mtime_ns": 1 } } })
        };
        write_rows(FORMAT_VERSION, vec![row_with("user-a", "a", &file), row_with("user-A", "A", &file), row_with("user-a", "a2", &file)]);
        assert_eq!(models.remove(&json!({ "id": "user-a", "extra": 1 })).unwrap_err().to_string(), "user_model_invalid");
        assert_eq!(models.remove(&json!({})).unwrap_err().to_string(), "user_model_invalid");
        assert_eq!(models.remove(&json!({ "id": "" })).unwrap_err().to_string(), "user_model_unknown");
        let after = models.remove(&json!({ "id": "user-a" })).unwrap();
        assert_eq!(after["models"].as_array().unwrap().len(), 1);
        assert_eq!(after["models"][0]["id"], "user-A");

        // usable: returns first matching row on duplicate IDs and returns all RVC paths.
        let pth = dir.path().join("u.pth");
        let idx = dir.path().join("u.index");
        fs::write(&pth, b"P").unwrap();
        fs::write(&idx, b"I").unwrap();
        let pth_s = pth.to_string_lossy().into_owned();
        let idx_s = idx.to_string_lossy().into_owned();
        let mtime_p = mtime_ns(&fs::metadata(&pth).unwrap()).unwrap();
        let mtime_i = mtime_ns(&fs::metadata(&idx).unwrap()).unwrap();
        let rvc_ok = json!({
            "id": "user-rvc",
            "target": "rvc",
            "name": "ok",
            "files": {
                "model": { "path": pth_s, "size": 1, "mtime_ns": mtime_p },
                "index": { "path": idx_s, "size": 1, "mtime_ns": mtime_i }
            }
        });
        let dup_missing = json!({
            "id": "user-dup",
            "target": "japanese",
            "name": "gone",
            "files": { "model": { "path": dir.path().join("gone.gguf"), "size": 1, "mtime_ns": 1 } }
        });
        let dup_ok = json!({
            "id": "user-dup",
            "target": "japanese",
            "name": "ok",
            "files": { "model": { "path": file, "size": 4, "mtime_ns": mtime_ns(&fs::metadata(&file).unwrap()).unwrap() } }
        });
        write_rows(FORMAT_VERSION, vec![dup_missing, dup_ok, rvc_ok]);
        assert_eq!(models.usable("user-dup").unwrap_err().to_string(), "user_model_missing");
        assert_eq!(models.usable("USER-DUP").unwrap_err().to_string(), "user_model_unknown");
        let (target, paths) = models.usable("user-rvc").unwrap();
        assert_eq!(target, "rvc");
        assert_eq!(paths, vec![("index".into(), idx_s), ("model".into(), pth_s)]);

        // Stored validation: version 0 rejected; broken first row rejected; RVC without model or empty index path rejected.
        write_rows(0, vec![]);
        assert_eq!(models.state()["error_code"], "user_models_unreadable");
        let rvc_no_model = json!({
            "id": "user-1", "target": "rvc", "name": "x",
            "files": { "index": { "path": idx, "size": 1, "mtime_ns": 1 } }
        });
        assert!(!valid_row(&rvc_no_model));
        let rvc_bad_index = json!({
            "id": "user-2", "target": "rvc", "name": "x",
            "files": {
                "model": { "path": pth, "size": 1, "mtime_ns": 1 },
                "index": { "path": "   ", "size": 1, "mtime_ns": 1 }
            }
        });
        assert!(!valid_row(&rvc_bad_index));
        write_rows(FORMAT_VERSION, vec![rvc_no_model, stored(&file)]);
        assert_eq!(models.state()["error_code"], "user_models_unreadable");

        // Zero-byte file reports total_bytes == 0 and still exposes its path.
        let empty = dir.path().join("empty.gguf");
        fs::write(&empty, b"").unwrap();
        let empty_s = empty.to_string_lossy().into_owned();
        let empty_row = json!({
            "id": "user-empty", "target": "japanese", "name": "empty",
            "files": { "model": { "path": empty_s, "size": 0, "mtime_ns": mtime_ns(&fs::metadata(&empty).unwrap()).unwrap() } }
        });
        let view = UserModels::view(&empty_row);
        assert_eq!(view["total_bytes"], 0);
        assert_eq!(view["paths"]["model"], empty_s);
    }
}

