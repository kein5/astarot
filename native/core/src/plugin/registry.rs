use crate::config::{project_file, write_project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{
        self,
        ErrorKind::{InvalidData, NotFound, PermissionDenied},
        Read, Write,
    },
    path::{Path, PathBuf},
};

const MAX: u64 = 8 << 20;
const MAX_NODES: usize = 32;
const MAX_NODE_NAME_CHARS: usize = 64;
const MAX_NODE_DESC_CHARS: usize = 200;
const EXAMPLE: &str = "org.astarot.prefix";
/// In a copy's folder, the SHA-256 of the program (and, for protocol 2, its declared nodes)
/// that the user allowed.
const ALLOWED: &str = "allowed";
/// In a protocol 2 copy's folder, the declared nodes list stored apart from `registry.json`
/// so older versions can still read `registry.json` without failing on unknown fields.
const NODES_FILE: &str = "nodes.json";

/// Where a declared plugin node appears in the "Add a node" catalog.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategoryTag {
    Transform,
    #[default]
    Extension,
}

/// One node declared by a `protocol: 2` plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeclaredNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: NodeCategoryTag,
    pub kind: String,
}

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<DeclaredNode>,
}

/// The 0.10.0-compatible `registry.json` manifest shape (no `nodes` field).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct StoredManifest {
    id: String,
    version: String,
    program: String,
    license: String,
    os: String,
    arch: String,
    protocol: u32,
    kind: String,
}

impl From<&Manifest> for StoredManifest {
    fn from(m: &Manifest) -> Self {
        Self {
            id: m.id.clone(),
            version: m.version.clone(),
            program: m.program.clone(),
            license: m.license.clone(),
            os: m.os.clone(),
            arch: m.arch.clone(),
            protocol: m.protocol,
            kind: m.kind.clone(),
        }
    }
}

impl StoredManifest {
    fn into_manifest(self, nodes: Vec<DeclaredNode>) -> Manifest {
        Manifest {
            id: self.id,
            version: self.version,
            program: self.program,
            license: self.license,
            os: self.os,
            arch: self.arch,
            protocol: self.protocol,
            kind: self.kind,
            nodes,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct StoredEntry {
    manifest: StoredManifest,
    sha256: String,
    installation: String,
}

impl From<&Entry> for StoredEntry {
    fn from(entry: &Entry) -> Self {
        Self {
            manifest: StoredManifest::from(&entry.manifest),
            sha256: entry.sha256.clone(),
            installation: entry.installation.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
            nodes: Vec::new(),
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
fn plain_text(s: &str, max_chars: usize, allow_empty: bool) -> bool {
    let trimmed = s.trim();
    (allow_empty || !trimmed.is_empty())
        && s.chars().count() <= max_chars
        && !s.chars().any(char::is_control)
}

impl Manifest {
    /// Checks the 8 base fields shared by protocol 1 and protocol 2.
    fn check_base(&self) -> io::Result<()> {
        if ![&self.id, &self.version, &self.program, &self.license]
            .into_iter()
            .all(|s| token(s))
            || self.os != std::env::consts::OS
            || self.arch != std::env::consts::ARCH
            || self.kind != "text.final"
            || !matches!(self.protocol, 1 | 2)
            || (cfg!(windows) && !self.program.to_ascii_lowercase().ends_with(".exe"))
        {
            return Err(InvalidData.into());
        }
        Ok(())
    }

    fn check(&self) -> io::Result<()> {
        self.check_base()?;
        match self.protocol {
            1 => {
                if !self.nodes.is_empty() {
                    return Err(InvalidData.into());
                }
            }
            2 => {
                if !(1..=MAX_NODES).contains(&self.nodes.len()) {
                    return Err(InvalidData.into());
                }
                let mut seen = BTreeSet::new();
                for node in &self.nodes {
                    if !token(&node.id)
                        || !seen.insert(node.id.as_str())
                        || !plain_text(&node.name, MAX_NODE_NAME_CHARS, false)
                        || !plain_text(&node.description, MAX_NODE_DESC_CHARS, true)
                        || node.kind != "text.final"
                    {
                        return Err(InvalidData.into());
                    }
                }
            }
            _ => return Err(InvalidData.into()),
        }
        Ok(())
    }

    /// Finds a declared node by its ID (always `None` for protocol 1).
    pub fn declared_node(&self, id: &str) -> Option<&DeclaredNode> {
        (self.protocol == 2)
            .then(|| self.nodes.iter().find(|n| n.id == id))
            .flatten()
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
type Index = BTreeMap<String, StoredEntry>;

fn installation_dir(root: &Path, installation: &str) -> io::Result<PathBuf> {
    if installation.len() != 32 || !installation.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(InvalidData.into());
    }
    Ok(root.join(installation))
}

fn read_nodes_file(dir: &Path) -> io::Result<(Vec<u8>, Vec<DeclaredNode>)> {
    let bytes = read(&dir.join(NODES_FILE))?;
    if bytes.len() as u64 > project_file::LIMIT {
        return Err(InvalidData.into());
    }
    let nodes: Vec<DeclaredNode> = serde_json::from_slice(&bytes).map_err(|_| InvalidData)?;
    Ok((bytes, nodes))
}

fn hydrate(root: &Path, stored: StoredEntry) -> Entry {
    let nodes = if stored.manifest.protocol == 2 {
        installation_dir(root, &stored.installation)
            .and_then(|dir| read_nodes_file(&dir))
            .map(|(_, nodes)| nodes)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Entry {
        manifest: stored.manifest.into_manifest(nodes),
        sha256: stored.sha256,
        installation: stored.installation,
    }
}

impl Entry {
    fn dir(&self, root: &Path) -> io::Result<PathBuf> {
        self.manifest.check_base()?;
        installation_dir(root, &self.installation)
    }
    fn allowed_token(&self, dir: &Path) -> io::Result<String> {
        if self.manifest.protocol == 2 {
            let (bytes, nodes) = read_nodes_file(dir)?;
            if nodes != self.manifest.nodes {
                return Err(InvalidData.into());
            }
            Ok(format!("{}\n{}", self.sha256, digest(&bytes)))
        } else {
            Ok(self.sha256.clone())
        }
    }
    pub(super) fn verify(&self, root: &Path) -> io::Result<PathBuf> {
        self.manifest.check()?;
        let dir = self.dir(root)?;
        directory(&dir)?;
        let exe = dir.join("plugin.exe");
        if digest(&read(&exe)?) != self.sha256 {
            return Err(InvalidData.into());
        }
        if self.manifest.protocol == 2 {
            let (_, nodes) = read_nodes_file(&dir)?;
            if nodes != self.manifest.nodes {
                return Err(InvalidData.into());
            }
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
        let dir = self.dir(root)?;
        let expected = self.allowed_token(&dir)?;
        let allowed = read(&dir.join(ALLOWED));
        if allowed.is_ok_and(|token| token == expected.as_bytes()) {
            Ok(exe)
        } else {
            Err(PermissionDenied.into())
        }
    }
    /// Records that the user allowed this copy.
    pub(super) fn allow(&self, root: &Path) -> io::Result<()> {
        self.verify(root)?;
        let dir = self.dir(root)?;
        let token = self.allowed_token(&dir)?;
        let mut file = fs::File::create(dir.join(ALLOWED))?;
        file.write_all(token.as_bytes())?;
        file.sync_all()
    }
}
// Manifest IDs must start with an alphanumeric character. Cleanup records
// share the atomic index update but must never be offered as programs.
fn cleanup_key(installation: &str) -> String {
    format!("!cleanup-{installation}")
}
fn active(mut index: Index) -> Index {
    index.retain(|key, entry| {
        key == &entry.manifest.id
            && entry
                .manifest
                .clone()
                .into_manifest(Vec::new())
                .check_base()
                .is_ok()
    });
    index
}
pub(super) fn entries(root: &Path) -> io::Result<BTreeMap<String, Entry>> {
    directory(root)?;
    let stored = active(load::<Index>(&root.join("registry.json"))?.1);
    Ok(stored
        .into_iter()
        .map(|(key, entry)| (key, hydrate(root, entry)))
        .collect())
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
        key != &cleanup_key(&entry.installation)
            || current
                .values()
                .any(|live| live.installation.eq_ignore_ascii_case(&entry.installation))
            || remove_copy_installation(root, &entry.installation).is_err()
    });
    if index.len() != before {
        save(&path, old.as_ref(), &index)?;
    }
    Ok(current
        .into_values()
        .map(|entry| hydrate(root, entry))
        .collect())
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
    manifest.check()?;
    directory(root)?;
    let path = root.join("registry.json");
    let (old, mut index) = load::<Index>(&path)?;
    let replace_stored = replace.map(StoredEntry::from);
    if index.get(&manifest.id) != replace_stored.as_ref()
        || replace.is_some_and(|r| r.manifest.id != manifest.id)
    {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if let Some(previous) = replace {
        // Refuse a malformed location before publishing any changes.
        match previous.dir(root)?.symlink_metadata() {
            Ok(meta) if !meta.is_dir() => return Err(InvalidData.into()),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        index.insert(cleanup_key(&previous.installation), StoredEntry::from(previous));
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
        if entry.manifest.protocol == 2 {
            let nodes_bytes = serde_json::to_vec(&entry.manifest.nodes)?;
            if nodes_bytes.len() as u64 > project_file::LIMIT {
                return Err(InvalidData.into());
            }
            let mut nodes_file = fs::File::create(dir.join(NODES_FILE))?;
            nodes_file.write_all(&nodes_bytes)?;
            nodes_file.sync_all()?;
        }
        entry.allow(root)?;
        index.insert(entry.manifest.id.clone(), StoredEntry::from(&entry));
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
            index.remove(&cleanup_key(&previous.installation));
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
    if index.remove(&entry.manifest.id).as_ref() != Some(&StoredEntry::from(entry)) {
        return Err(InvalidData.into());
    }
    host.cancel_installation(&entry.installation);
    // Retain the entry on a cleanup error so the user can retry.
    remove_copy(root, entry)?;
    save(&path, old.as_ref(), &index)
}
fn remove_copy(root: &Path, entry: &Entry) -> io::Result<()> {
    remove_copy_installation(root, &entry.installation)
}
fn remove_copy_installation(root: &Path, installation: &str) -> io::Result<()> {
    match fs::remove_dir_all(installation_dir(root, installation)?) {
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
        index.insert(cleanup_key(&live.installation), StoredEntry::from(&live));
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

    fn v2_manifest_json(nodes: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "id": "org.example.multi",
            "version": "2",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": if cfg!(windows) { "multi.exe" } else { "multi" },
            "protocol": 2,
            "kind": "text.final",
            "nodes": nodes,
        })
    }

    fn write_v2_folder(dir: &Path, manifest: &serde_json::Value) {
        fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
        let prog = if cfg!(windows) { "multi.exe" } else { "multi" };
        fs::write(dir.join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
    }

    #[test]
    fn v2_manifest_installs_keeps_registry_v1_compatible_and_detects_nodes_tamper() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let root = store.path().join("plugins");
        let host = Host::default();
        let manifest = v2_manifest_json(serde_json::json!([
            {
                "id": "prefix",
                "name": "Prefix",
                "description": "Adds a prefix",
                "category": "transform",
                "kind": "text.final"
            },
            {
                "id": "suffix",
                "name": "Suffix",
                "description": "Adds a suffix",
                "category": "extension",
                "kind": "text.final"
            }
        ]));
        write_v2_folder(src.path(), &manifest);
        let candidate = Candidate::read(src.path()).unwrap();
        assert_eq!(candidate.manifest.protocol, 2);
        assert_eq!(candidate.manifest.nodes.len(), 2);
        assert_eq!(candidate.manifest.nodes[0].category, NodeCategoryTag::Transform);
        assert_eq!(candidate.manifest.nodes[1].category, NodeCategoryTag::Extension);

        let entry = install(&root, &candidate, None, &host).unwrap().entry;
        assert_eq!(list(&root).unwrap(), [entry.clone()]);
        assert!(entry.permitted(&root).is_ok());

        // registry.json keeps only the 8 original manifest fields so 0.10.0 can still read it.
        let raw_registry: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join("registry.json")).unwrap()).unwrap();
        let stored_manifest = raw_registry["org.example.multi"]["manifest"].as_object().unwrap();
        assert!(!stored_manifest.contains_key("nodes"));
        assert_eq!(stored_manifest["protocol"], 2);

        // Editing nodes.json invalidates permission against the live entry and reloaded entry.
        let nodes_path = entry.dir(&root).unwrap().join(NODES_FILE);
        let mut tampered = entry.manifest.nodes.clone();
        tampered[0].name = "Tampered".into();
        fs::write(&nodes_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert!(entry.permitted(&root).is_err());
        let reloaded = list(&root).unwrap().remove(0);
        assert_eq!(reloaded.permitted(&root).unwrap_err().kind(), PermissionDenied);

        // Deleting nodes.json makes the entry damaged yet still listed and removable.
        fs::remove_file(&nodes_path).unwrap();
        let damaged = list(&root).unwrap().remove(0);
        assert!(damaged.manifest.nodes.is_empty());
        assert_eq!(damaged.permitted(&root).unwrap_err().kind(), InvalidData);
        remove(&root, &damaged, &host).unwrap();
        assert!(list(&root).unwrap().is_empty());
    }

    #[test]
    fn manifest_validation_rejects_invalid_v1_and_v2_declarations() {
        let dir = tempfile::tempdir().unwrap();
        let valid_node = serde_json::json!({
            "id": "a", "name": "Node A", "description": "", "category": "extension", "kind": "text.final"
        });
        let cases = [
            // v1 with nodes field
            serde_json::json!({
                "id": "org.example.v1",
                "version": "1",
                "license": "MIT",
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "program": if cfg!(windows) { "multi.exe" } else { "multi" },
                "protocol": 1,
                "kind": "text.final",
                "nodes": [valid_node.clone()]
            }),
            // v2 with empty nodes
            v2_manifest_json(serde_json::json!([])),
            // v2 with duplicate node id
            v2_manifest_json(serde_json::json!([valid_node.clone(), valid_node.clone()])),
            // v2 with unsupported node kind
            v2_manifest_json(serde_json::json!([
                {"id": "a", "name": "Audio", "description": "", "category": "extension", "kind": "audio.pcm"}
            ])),
            // v2 with blank name
            v2_manifest_json(serde_json::json!([
                {"id": "a", "name": "   ", "description": "", "category": "extension", "kind": "text.final"}
            ])),
            // v2 with control char in description
            v2_manifest_json(serde_json::json!([
                {"id": "a", "name": "A", "description": "line1\nline2", "category": "extension", "kind": "text.final"}
            ])),
            // v2 with too many nodes
            v2_manifest_json(serde_json::Value::Array(
                (0..33)
                    .map(|i| serde_json::json!({
                        "id": format!("n{i}"), "name": format!("Node {i}"), "kind": "text.final"
                    }))
                    .collect(),
            )),
        ];
        for (idx, manifest) in cases.iter().enumerate() {
            write_v2_folder(dir.path(), manifest);
            assert!(
                Candidate::read(dir.path()).is_err(),
                "case {idx} should be rejected: {manifest}"
            );
        }
    }
}
