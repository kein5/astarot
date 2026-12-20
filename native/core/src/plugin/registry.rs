use crate::config::{project_file, write_project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind::InvalidData, Read, Write},
    path::{Path, PathBuf},
};

const MAX: u64 = 8 << 20;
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
fn digest(bytes: &[u8]) -> String {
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
}
pub(super) fn entries(root: &Path) -> io::Result<Index> {
    directory(root)?;
    Ok(load::<Index>(&root.join("registry.json"))?.1)
}
pub(super) fn install(
    root: &Path,
    folder: Option<&Path>,
    replace: Option<&Entry>,
    host: &super::Host,
) -> io::Result<Entry> {
    let (manifest, bytes) = if let Some(folder) = folder {
        let raw = project_file::read(&folder.join("plugin.json"))?;
        if !raw.is_object() {
            return Err(InvalidData.into());
        }
        let m: Manifest = serde_json::from_value(raw)?;
        m.check()?;
        if m.id == "org.astarot.prefix" {
            return Err(InvalidData.into());
        }
        let data = read(&folder.join(&m.program))?;
        (m, data)
    } else {
        (
            Manifest {
                id: "org.astarot.prefix".into(),
                version: "1".into(),
                program: "prefix.exe".into(),
                license: "MIT".into(),
                os: std::env::consts::OS.into(),
                arch: std::env::consts::ARCH.into(),
                protocol: 1,
                kind: "text.final".into(),
            },
            include_bytes!(concat!(env!("OUT_DIR"), "/sample.bin")).to_vec(),
        )
    };
    directory(root)?;
    let path = root.join("registry.json");
    let (old, mut index) = load::<Index>(&path)?;
    if index.get(&manifest.id) != replace || replace.is_some_and(|r| r.manifest.id != manifest.id) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| io::ErrorKind::Other)?;
    let installation = format!("{:032x}", u128::from_le_bytes(nonce));
    let entry = Entry {
        manifest,
        sha256: digest(&bytes),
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
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        entry.verify(root)?;
        index.insert(entry.manifest.id.clone(), entry.clone());
        save(&path, old.as_ref(), &index)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result?;
    if let Some(previous) = replace {
        // The index now blocks new launches of the old copy. Release running
        // processes before removing their files, particularly on Windows.
        host.cancel_installation(&previous.installation);
        if let Err(error) = remove_copy(root, previous) {
            // Only discard the staged copy once the prior entry is visible again.
            save(&path, Some(&serde_json::to_value(&index)?), &old)?;
            remove_copy(root, &entry)?;
            return Err(error);
        }
    }
    Ok(entry)
}
pub(super) fn remove(root: &Path, entry: &Entry) -> io::Result<()> {
    let path = root.join("registry.json");
    let (old, mut index) = load::<Index>(&path)?;
    if index.remove(&entry.manifest.id).as_ref() != Some(entry) {
        return Err(InvalidData.into());
    }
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
