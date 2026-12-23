use crate::config::{project_file, write_project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{
        self,
        ErrorKind::{InvalidData, NotFound, PermissionDenied},
        Read, Write,
    },
    path::{Path, PathBuf},
};

const MAX: u64 = 8 << 20;
const EXAMPLE: &str = "org.astarot.prefix";
/// In a copy's folder, the SHA-256 of the program that the user allowed.
const ALLOWED: &str = "allowed";
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub program: String,
    pub license: String,
    pub os: String,
    pub arch: String,
    pub protocol: u32,
    pub kind: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub manifest: Manifest,
    pub sha256: String,
    pub(crate) installation: String,
}
/// A program the user chose, read once: what the user is shown and allows is what is registered.
#[derive(Clone, PartialEq, Eq)]
pub struct Candidate {
    pub manifest: Manifest,
    pub sha256: String,
    program: Vec<u8>,
}
impl std::fmt::Debug for Candidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Candidate")
            .field("manifest", &self.manifest)
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}
impl Candidate {
    fn new(manifest: Manifest, program: Vec<u8>) -> Self {
        let sha256 = digest(&program);
        Self {
            manifest,
            sha256,
            program,
        }
    }
    /// Reads a folder's `plugin.json` and the program it names. Nothing is copied or run.
    pub fn read(folder: &Path) -> io::Result<Self> {
        let raw = project_file::read(&folder.join("plugin.json"))?;
        if !raw.is_object() {
            return Err(InvalidData.into());
        }
        let m: Manifest = serde_json::from_value(raw)?;
        m.check()?;
        if m.id == EXAMPLE {
            return Err(InvalidData.into());
        }
        let program = read(&folder.join(&m.program))?;
        Ok(Self::new(m, program))
    }
    /// The one example in the app, which puts a prefix before the text.
    pub fn example() -> Self {
        let manifest = Manifest {
            id: EXAMPLE.into(),
            version: "1".into(),
            program: "prefix.exe".into(),
            license: "MIT".into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            protocol: 1,
            kind: "text.final".into(),
        };
        let program = include_bytes!(concat!(env!("OUT_DIR"), "/sample.bin"));
        Self::new(manifest, program.to_vec())
    }
}
fn token(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}
impl Manifest {
    fn check(&self) -> io::Result<()> {
        if ![&self.id, &self.version, &self.program, &self.license]
            .into_iter()
            .all(|s| token(s))
            || self.os != std::env::consts::OS
            || self.arch != std::env::consts::ARCH
            || self.kind != "text.final"
            || self.protocol != 1
            || (cfg!(windows) && !self.program.to_ascii_lowercase().ends_with(".exe"))
        {
            return Err(InvalidData.into());
        }
        Ok(())
    }
}
pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    project_file::open_regular(path, MAX)?
        .take(MAX + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX {
        return Err(InvalidData.into());
    }
    Ok(bytes)
}
pub(super) fn directory(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() {
        return Err(InvalidData.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(InvalidData.into());
        }
    }
    Ok(())
}
pub(super) fn load<T: serde::de::DeserializeOwned + Default>(
    path: &Path,
) -> io::Result<(Option<serde_json::Value>, T)> {
    match project_file::read(path) {
        Ok(raw) => {
            let data = serde_json::from_value(raw.clone())?;
            Ok((Some(raw), data))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((None, T::default())),
        Err(e) => Err(e),
    }
}
pub(super) fn save(
    path: &Path,
    old: Option<&serde_json::Value>,
    data: &impl Serialize,
) -> io::Result<()> {
    let value = serde_json::to_value(data)?;
    if crate::config::to_python_json(&value).len() as u64 > project_file::LIMIT {
        return Err(InvalidData.into());
    }
    write_project(path, old, &value)
}
type Index = BTreeMap<String, Entry>;
impl Entry {
    fn dir(&self, root: &Path) -> io::Result<PathBuf> {
        self.manifest.check()?;
        if self.installation.len() != 32
            || !self.installation.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(InvalidData.into());
        }
        Ok(root.join(&self.installation))
    }
    pub(super) fn verify(&self, root: &Path) -> io::Result<PathBuf> {
        let dir = self.dir(root)?;
        directory(&dir)?;
        let exe = dir.join("plugin.exe");
        if digest(&read(&exe)?) != self.sha256 {
            return Err(InvalidData.into());
        }
        Ok(exe)
    }
    /// The program, if it is still the registered copy and the user allowed it. The permission
    /// is for this copy at every node, so it goes with the copy when that is replaced or removed.
    /// `PermissionDenied` is only the user's part: a copy or a registry that the system does not let
    /// the app read is another error.
    pub(super) fn permitted(&self, root: &Path) -> io::Result<PathBuf> {
        let checked = entries(root).and_then(|index| {
            if index.get(&self.manifest.id) != Some(self) {
                return Err(NotFound.into());
            }
            self.verify(root)
        });
        let exe = checked.map_err(|e| match e.kind() {
            PermissionDenied => io::Error::other(e),
            _ => e,
        })?;
        let allowed = read(&self.dir(root)?.join(ALLOWED));
        if allowed.is_ok_and(|sha256| sha256 == self.sha256.as_bytes()) {
            Ok(exe)
        } else {
            Err(PermissionDenied.into())
        }
    }
    /// Records that the user allowed this copy.
    pub(super) fn allow(&self, root: &Path) -> io::Result<()> {
        self.verify(root)?;
        let mut file = fs::File::create(self.dir(root)?.join(ALLOWED))?;
        file.write_all(self.sha256.as_bytes())?;
        file.sync_all()
    }
}
// Manifest IDs must start with an alphanumeric character. Cleanup records
// share the atomic index update but must never be offered as programs.
fn cleanup_key(entry: &Entry) -> String {
    format!("!cleanup-{}", entry.installation)
}
fn active(mut index: Index) -> Index {
    index.retain(|key, entry| key == &entry.manifest.id && entry.manifest.check().is_ok());
    index
}
pub(super) fn entries(root: &Path) -> io::Result<Index> {
    directory(root)?;
    Ok(active(load::<Index>(&root.join("registry.json"))?.1))
}
pub(super) fn list(root: &Path) -> io::Result<Vec<Entry>> {
    directory(root)?;
    let path = root.join("registry.json");
    let (old, mut index) = load::<Index>(&path)?;
    let current = active(index.clone());
    // Resume only explicitly retired copies. A failed cleanup stays recorded
    // and must not hide the valid replacement from the management panel.
    let before = index.len();
    index.retain(|key, entry| {
        key != &cleanup_key(entry)
            || current
                .values()
                .any(|live| live.installation.eq_ignore_ascii_case(&entry.installation))
            || remove_copy(root, entry).is_err()
    });
    if index.len() != before {
        save(&path, old.as_ref(), &index)?;
    }
    Ok(current.into_values().collect())
}
#[derive(Debug)]
pub struct Installation {
    pub entry: Entry,
    pub cleanup_error: Option<io::ErrorKind>,
}
pub(super) fn install(
    root: &Path,
    program: &Candidate,
    replace: Option<&Entry>,
    host: &super::Host,
) -> io::Result<Installation> {
    install_with_cleanup(root, program, replace, host, remove_copy)
}
fn install_with_cleanup(
    root: &Path,
    program: &Candidate,
    replace: Option<&Entry>,
    host: &super::Host,
    cleanup: impl FnOnce(&Path, &Entry) -> io::Result<()>,
) -> io::Result<Installation> {
    let manifest = program.manifest.clone();
    directory(root)?;
    let path = root.join("registry.json");
    let (old, mut index) = load::<Index>(&path)?;
    if index.get(&manifest.id) != replace || replace.is_some_and(|r| r.manifest.id != manifest.id) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if let Some(previous) = replace {
        // Refuse a malformed location before publishing any changes.
        match previous.dir(root)?.symlink_metadata() {
            Ok(meta) if !meta.is_dir() => return Err(InvalidData.into()),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        index.insert(cleanup_key(previous), previous.clone());
    }
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| io::ErrorKind::Other)?;
    let installation = format!("{:032x}", u128::from_le_bytes(nonce));
    let entry = Entry {
        manifest,
        sha256: program.sha256.clone(),
        installation,
    };
    let dir = entry.dir(root)?;
    fs::create_dir(&dir)?;
    let result = (|| {
        let mut options = fs::File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o700);
        }
        let mut file = options.open(dir.join("plugin.exe"))?;
        file.write_all(&program.program)?;
        file.sync_all()?;
        drop(file);
        entry.allow(root)?;
        index.insert(entry.manifest.id.clone(), entry.clone());
        save(&path, old.as_ref(), &index)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result?;
    let cleanup_error = replace.and_then(|previous| {
        // The index now blocks new launches of the old copy. Release running
        // processes before removing their files, particularly on Windows.
        host.cancel_installation(&previous.installation);
        // Cleanup may already have removed the old executable. Never roll
        // back to it. An interruption leaves the cleanup record for list().
        let finish = || {
            cleanup(root, previous)?;
            let expected = serde_json::to_value(&index)?;
            index.remove(&cleanup_key(previous));
            save(&path, Some(&expected), &index)
        };
        finish().err().map(|error| error.kind())
    });
    Ok(Installation {
        entry,
        cleanup_error,
    })
}
pub(super) fn remove(root: &Path, entry: &Entry, host: &super::Host) -> io::Result<()> {
    let path = root.join("registry.json");
    let (old, mut index) = load::<Index>(&path)?;
    if index.remove(&entry.manifest.id).as_ref() != Some(entry) {
        return Err(InvalidData.into());
    }
    host.cancel_installation(&entry.installation);
    // Retain the entry on a cleanup error so the user can retry.
    remove_copy(root, entry)?;
    save(&path, old.as_ref(), &index)
}
fn remove_copy(root: &Path, entry: &Entry) -> io::Result<()> {
    match fs::remove_dir_all(entry.dir(root)?) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::Host;

    #[test]
    fn plugin_cleanup_record_cannot_delete_an_active_installation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let live = install(root, &Candidate::example(), None, &Host::default()).unwrap().entry;
        let path = root.join("registry.json");
        let (old, mut index) = load::<Index>(&path).unwrap();
        index.insert(cleanup_key(&live), live.clone());
        save(&path, old.as_ref(), &index).unwrap();
        assert_eq!(list(root).unwrap(), [live.clone()]);
        live.verify(root).unwrap();
    }

    #[test]
    fn plugin_replacement_returns_the_committed_entry_on_cleanup_failure() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::default();
        let root = dir.path();
        let old = install(root, &Candidate::example(), None, &host).unwrap().entry;
        let installed = install_with_cleanup(root, &Candidate::example(), Some(&old), &host, |_, _| {
            Err(io::ErrorKind::PermissionDenied.into())
        })
        .unwrap();
        assert_eq!(
            installed.cleanup_error,
            Some(io::ErrorKind::PermissionDenied)
        );
        assert_ne!(installed.entry.installation, old.installation);
        assert_eq!(entries(root).unwrap()[&old.manifest.id], installed.entry);
    }

    #[test]
    fn plugin_partial_cleanup_never_rolls_back_to_a_missing_executable() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::default();
        let root = dir.path().join("plugins");
        let old = install(&root, &Candidate::example(), None, &host).unwrap().entry;
        let path = old.dir(&root).unwrap();
        fs::create_dir(path.join("work")).unwrap();
        let result = install_with_cleanup(&root, &Candidate::example(), Some(&old), &host, |_, _| {
            fs::remove_file(path.join("plugin.exe"))?;
            Err(io::ErrorKind::PermissionDenied.into())
        });
        let committed = result.unwrap();
        assert_eq!(
            committed.cleanup_error,
            Some(io::ErrorKind::PermissionDenied)
        );
        let active = entries(&root).unwrap();
        let new = &active[&old.manifest.id];
        assert_eq!(new, &committed.entry);
        assert_ne!(new.installation, old.installation);
        new.verify(&root).unwrap();
        assert_eq!(list(&root).unwrap(), [new.clone()]);
        assert!(!path.exists());
    }

    #[test]
    fn plugin_interrupted_replacement_resumes_cleanup_on_next_listing() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::default();
        let root = dir.path().join("plugins");
        let old = install(&root, &Candidate::example(), None, &host).unwrap().entry;
        let path = old.dir(&root).unwrap();
        fs::create_dir(path.join("work")).unwrap();
        fs::write(path.join("work/old"), "fixture").unwrap();
        let mut interrupted = None;
        let new = install_with_cleanup(&root, &Candidate::example(), Some(&old), &host, |root, _| {
            interrupted = Some(fs::read(root.join("registry.json"))?);
            Ok(())
        })
        .unwrap()
        .entry;
        fs::write(root.join("registry.json"), interrupted.unwrap()).unwrap();
        assert!(path.exists());
        drop(host);
        assert_eq!(list(&root).unwrap(), [new.clone()]);
        assert!(!path.exists());
        new.verify(&root).unwrap();
    }
}
