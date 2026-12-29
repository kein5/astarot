use super::params::{self, ParamKind, ParamOption, ParamSpec};
use crate::config::{project_file, write_project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs,
    io::{
        self,
        ErrorKind::{InvalidData, NotFound, PermissionDenied},
        Read, Write,
    },
    path::{Path, PathBuf},
};

pub const MAX_PROGRAM_BYTES: u64 = 8 << 20;
pub const MAX_PACKAGE_BYTES: u64 = 32 << 20;
pub const MAX_BUNDLED_FILES: usize = 64;
pub const MAX_ACTIONS: usize = 16;
const MAX: u64 = MAX_PROGRAM_BYTES;
const MAX_NODES: usize = 32;
const MAX_NODE_NAME_CHARS: usize = 64;
const MAX_NODE_DESC_CHARS: usize = 200;
const MAX_ACTION_LABEL_CHARS: usize = 48;
const MAX_ACTION_DESC_CHARS: usize = 160;
const MAX_FILE_PATH_CHARS: usize = 256;
const EXAMPLE: &str = "org.astarot.prefix";
/// Core lifecycle event topics an `event.sink` plugin node may subscribe to (ADR-034).
pub const CORE_EVENT_TOPICS: &[&str] = &[
    "speech.start",
    "speech.end",
    "vrchat.mute_change",
    "vrchat.avatar_change",
    "workflow.applied",
];
/// In a copy's folder, the SHA-256 of the program (and, for protocol 2/3, its declared nodes,
/// bundled files, capabilities and actions manifests) that the user allowed.
const ALLOWED: &str = "allowed";
/// Written beside a copy when the official signed revocation list marks it `revoked`.
/// Prevents launch and blind re-allow while preserving the copy's files on disk for inspection.
const REVOKED_MARKER: &str = "revoked.json";
/// In a protocol 2/3 copy's folder, the declared nodes list stored apart from `registry.json`
/// so older versions can still read `registry.json` without failing on unknown fields.
const NODES_FILE: &str = "nodes.json";
/// In a protocol 2/3 copy's folder with bundled data files, the declared files manifest stored apart
/// from `registry.json`.
const FILES_MANIFEST: &str = "files.json";
/// In a protocol 3 copy's folder, the declared capability list stored apart from `registry.json`.
const CAPABILITIES_FILE: &str = "capabilities.json";
/// In a protocol 3 copy's folder, the declared safe UI actions stored apart from `registry.json`.
const ACTIONS_FILE: &str = "actions.json";
/// Subdirectory inside a copy's folder holding installed bundled data files.
pub(crate) const FILES_DIR: &str = "files";

/// Explicit capability declared by a `protocol: 3` plugin manifest (ADR-034).
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PluginCapability {
    /// Long-lived stdio NDJSON process kept running while the workflow is applied.
    Resident,
    /// Actively generates receiver-side text entering the workflow graph (`text.input`).
    Input,
    /// Emits or subscribes to workflow and lifecycle events (`event.source` / `event.sink`).
    Event,
    /// Declares bounded, parameterless safe actions callable from desktop and VR UI.
    Actions,
    /// Declares outbound or local network communication beyond local file processing.
    Network,
    AudioAi,
    WindowRegion,
    LiveVoice,
    PostSpeech,
    Synthesis,
    Gpu,
}

impl PluginCapability {
    /// Canonical wire name used in `plugin.json` and permission digests.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resident => "resident",
            Self::Input => "input",
            Self::Event => "event",
            Self::Actions => "actions",
            Self::Network => "network",
            Self::AudioAi => "audio_ai",
            Self::WindowRegion => "window_region",
            Self::LiveVoice => "live_voice",
            Self::PostSpeech => "post_speech",
            Self::Synthesis => "synthesis",
            Self::Gpu => "gpu",
        }
    }
}

/// One bounded, parameterless safe action declared by a `protocol: 3` resident plugin (ADR-034, Issue #2793).
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeclaredAction {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub vr_menu: bool,
}

/// One bundled data file declared by a `protocol: 2` plugin manifest.
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeclaredFile {
    pub path: String,
    pub sha256: String,
}

/// Structured error returned when validating a plugin package folder or `.astarot-plugin` archive.
#[derive(Debug)]
pub enum PackageError {
    Io(io::Error),
    InvalidManifest(String),
    InvalidArchive(String),
    ArchiveTooLarge { size: u64, limit: u64 },
    ReservedId(String),
    MissingProgram(String),
    ProgramTooLarge { size: u64, limit: u64 },
    UndeclaredFile(String),
    MissingBundledFile(String),
    SymlinkOrSpecial(String),
    HashMismatch {
        path: String,
        expected: String,
        actual: String,
    },
    TotalSizeExceeded { total: u64, limit: u64 },
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::InvalidManifest(msg) => write!(f, "invalid plugin.json: {msg}"),
            Self::InvalidArchive(msg) => write!(f, "invalid plugin archive: {msg}"),
            Self::ArchiveTooLarge { size, limit } => {
                write!(f, "archive size {size} bytes exceeds limit {limit} bytes")
            }
            Self::ReservedId(id) => write!(f, "plugin id '{id}' is reserved"),
            Self::MissingProgram(name) => write!(f, "declared program '{name}' is missing"),
            Self::ProgramTooLarge { size, limit } => {
                write!(f, "program size {size} bytes exceeds limit {limit} bytes")
            }
            Self::UndeclaredFile(path) => {
                write!(f, "undeclared file or directory in package: '{path}'")
            }
            Self::MissingBundledFile(path) => {
                write!(f, "declared bundled file is missing: '{path}'")
            }
            Self::SymlinkOrSpecial(path) => {
                write!(f, "symlinks and special files are not allowed: '{path}'")
            }
            Self::HashMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "SHA-256 mismatch for '{path}': expected {expected}, got {actual}"
            ),
            Self::TotalSizeExceeded { total, limit } => write!(
                f,
                "total package size {total} bytes exceeds limit {limit} bytes"
            ),
        }
    }
}

impl std::error::Error for PackageError {}

impl From<PackageError> for io::Error {
    fn from(err: PackageError) -> Self {
        match err {
            PackageError::Io(e) => e,
            other => io::Error::new(InvalidData, other.to_string()),
        }
    }
}

/// Where a declared plugin node appears in the "Add a node" catalog.
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategoryTag {
    Input,
    Transform,
    Sink,
    #[default]
    Extension,
}

/// One node declared by a `protocol: 2` or `protocol: 3` plugin manifest.
#[cfg_attr(test, derive(schemars::JsonSchema))]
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, schemars(with = "Vec<super::params::ParamSpecWire>"))]
    pub params: Vec<ParamSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

impl DeclaredNode {
    /// Whether this declared node is an output-only sink (`kind: "text.sink"`).
    pub fn is_sink(&self) -> bool {
        self.kind == "text.sink"
    }
    /// Whether this declared node is an active receiver-side text input (`kind: "text.input"`).
    pub fn is_input(&self) -> bool {
        self.kind == "text.input"
    }
    /// Whether this declared node emits `PortKind::Event` frames (`kind: "event.source"`).
    pub fn is_event_source(&self) -> bool {
        self.kind == "event.source"
    }
    /// Whether this declared node consumes `PortKind::Event` frames (`kind: "event.sink"`).
    pub fn is_event_sink(&self) -> bool {
        self.kind == "event.sink"
    }
    /// The `settings.pluginRole` value written onto a bound `core.plugin` graph node (`None` for
    /// standard `text.final` transform nodes to preserve 0.10.0 compatibility).
    pub fn plugin_role(&self) -> Option<&'static str> {
        match self.kind.as_str() {
            "text.sink" => Some("sink"),
            "text.input" => Some("input"),
            "event.source" => Some("event_source"),
            "event.sink" => Some("event_sink"),
            "audio.convert" => Some("audio.convert"),
            "audio.recognize" => Some("audio.recognize"),
            "screen.region" => Some("screen.region"),
            "audio.mic" => Some("audio.mic"),
            "audio.post" => Some("audio.post"),
            "audio.tts" => Some("audio.tts"),
            _ => None,
        }
    }
}

#[cfg_attr(test, derive(schemars::JsonSchema))]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<DeclaredNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<DeclaredFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<PluginCapability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<DeclaredAction>,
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
    fn into_manifest(
        self,
        nodes: Vec<DeclaredNode>,
        files: Vec<DeclaredFile>,
        capabilities: Vec<PluginCapability>,
        actions: Vec<DeclaredAction>,
    ) -> Manifest {
        Manifest {
            id: self.id,
            version: self.version,
            program: self.program,
            license: self.license,
            os: self.os,
            arch: self.arch,
            protocol: self.protocol,
            kind: self.kind,
            program_sha256: None,
            nodes,
            files,
            capabilities,
            actions,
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
    /// SHA-256 of the source `.astarot-plugin` archive when loaded from an offline package file.
    pub archive_sha256: Option<String>,
    program: Vec<u8>,
    files: BTreeMap<String, Vec<u8>>,
}
impl std::fmt::Debug for Candidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Candidate")
            .field("manifest", &self.manifest)
            .field("sha256", &self.sha256)
            .field("archive_sha256", &self.archive_sha256)
            .field("bundled_files", &self.files.len())
            .finish_non_exhaustive()
    }
}
impl Candidate {
    fn new(manifest: Manifest, program: Vec<u8>, files: BTreeMap<String, Vec<u8>>) -> Self {
        let sha256 = digest(&program);
        Self {
            manifest,
            sha256,
            archive_sha256: None,
            program,
            files,
        }
    }
    pub(super) fn from_archive(
        manifest: Manifest,
        program: Vec<u8>,
        files: BTreeMap<String, Vec<u8>>,
        archive_sha256: String,
    ) -> Self {
        let sha256 = digest(&program);
        Self {
            manifest,
            sha256,
            archive_sha256: Some(archive_sha256),
            program,
            files,
        }
    }
    pub(super) fn program_bytes(&self) -> &[u8] {
        &self.program
    }
    pub(super) fn bundled_files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }
    /// Total byte size of the executable and all declared bundled files.
    pub fn total_bytes(&self) -> u64 {
        self.program.len() as u64
            + self.files.values().map(|b| b.len() as u64).sum::<u64>()
    }
    /// Reads and validates a plugin package folder, returning structured diagnostics on failure.
    /// Nothing is copied or run.
    pub fn validate_folder(folder: &Path) -> Result<Self, PackageError> {
        let manifest_path = folder.join("plugin.json");
        let raw = project_file::read(&manifest_path).map_err(|e| {
            if e.kind() == NotFound {
                PackageError::InvalidManifest("plugin.json is missing".into())
            } else {
                PackageError::InvalidManifest(format!("could not parse plugin.json: {e}"))
            }
        })?;
        if !raw.is_object() {
            return Err(PackageError::InvalidManifest(
                "plugin.json root must be a JSON object".into(),
            ));
        }
        let m: Manifest = serde_json::from_value(raw)
            .map_err(|e| PackageError::InvalidManifest(e.to_string()))?;
        m.check_detailed()?;
        if m.id == EXAMPLE {
            return Err(PackageError::ReservedId(m.id));
        }
        let program_path = folder.join(&m.program);
        let program = read_program_checked(&program_path, &m.program)?;
        if let Some(expected_program_sha) = &m.program_sha256 {
            let actual = digest(&program);
            if actual != *expected_program_sha {
                return Err(PackageError::HashMismatch {
                    path: m.program.clone(),
                    expected: expected_program_sha.clone(),
                    actual,
                });
            }
        }
        let mut files = BTreeMap::new();
        if matches!(m.protocol, 2 | 3) {
            let mut allowed_files = BTreeSet::new();
            allowed_files.insert("plugin.json".to_owned());
            allowed_files.insert(m.program.clone());
            for f in &m.files {
                allowed_files.insert(f.path.clone());
            }
            let found = scan_package_tree(folder)?;
            for rel in &found {
                if !allowed_files.contains(rel) {
                    return Err(PackageError::UndeclaredFile(rel.clone()));
                }
            }
            let mut total = program.len() as u64;
            for decl in &m.files {
                let target = join_relative_posix(folder, &decl.path);
                let remaining = MAX_PACKAGE_BYTES.saturating_sub(total);
                let bytes = read_bundled_file(&target, &decl.path, total, remaining)?;
                total = total.saturating_add(bytes.len() as u64);
                if total > MAX_PACKAGE_BYTES {
                    return Err(PackageError::TotalSizeExceeded {
                        total,
                        limit: MAX_PACKAGE_BYTES,
                    });
                }
                let actual = digest(&bytes);
                if actual != decl.sha256 {
                    return Err(PackageError::HashMismatch {
                        path: decl.path.clone(),
                        expected: decl.sha256.clone(),
                        actual,
                    });
                }
                files.insert(decl.path.clone(), bytes);
            }
        }
        Ok(Self::new(m, program, files))
    }
    /// Reads and validates an offline `.astarot-plugin` archive completely in memory.
    /// Nothing is copied, extracted or run.
    pub fn validate_archive(path: &Path) -> Result<Self, PackageError> {
        super::archive::validate_archive(path)
    }
    /// Validates raw `.astarot-plugin` archive bytes completely in memory.
    /// Nothing is copied, extracted or run.
    pub fn validate_archive_bytes(bytes: &[u8]) -> Result<Self, PackageError> {
        super::archive::validate_archive_bytes(bytes)
    }
    /// Validates either a plugin package folder or an offline `.astarot-plugin` archive file.
    /// Nothing is copied, extracted or run.
    pub fn validate_path(path: &Path) -> Result<Self, PackageError> {
        let meta = path.symlink_metadata().map_err(PackageError::Io)?;
        if is_reparse_or_symlink(&meta) {
            return Err(PackageError::SymlinkOrSpecial(path.display().to_string()));
        }
        if meta.is_dir() {
            Self::validate_folder(path)
        } else if meta.is_file() {
            Self::validate_archive(path)
        } else {
            Err(PackageError::SymlinkOrSpecial(path.display().to_string()))
        }
    }
    /// Reads a plugin package folder or `.astarot-plugin` archive.
    /// Nothing is copied, extracted or run.
    pub fn read(path: &Path) -> io::Result<Self> {
        Self::validate_path(path).map_err(io::Error::from)
    }
    /// The one example in the app, which adds a configurable prefix or suffix to final text.
    pub fn example() -> Self {
        let manifest = Manifest {
            id: EXAMPLE.into(),
            version: "2".into(),
            program: "prefix.exe".into(),
            license: "MIT".into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            protocol: 2,
            kind: "text.final".into(),
            program_sha256: None,
            nodes: vec![DeclaredNode {
                id: "prefix".into(),
                name: "Prefix".into(),
                description: "Adds a configurable text tag to each sentence.".into(),
                category: NodeCategoryTag::Extension,
                kind: "text.final".into(),
                params: vec![
                    ParamSpec {
                        key: "prefix".into(),
                        label: "Prefix text".into(),
                        description: "Text added to each sentence.".into(),
                        kind: ParamKind::String {
                            default: "[ASTAROT] ".into(),
                            max_length: Some(64),
                            placeholder: "[ASTAROT] ".into(),
                        },
                    },
                    ParamSpec {
                        key: "repeat".into(),
                        label: "Repeat count".into(),
                        description: "How many times to repeat the tag.".into(),
                        kind: ParamKind::Int {
                            default: 1,
                            min: Some(1),
                            max: Some(3),
                            step: Some(1),
                        },
                    },
                    ParamSpec {
                        key: "uppercase".into(),
                        label: "Uppercase".into(),
                        description: "Convert the text to uppercase.".into(),
                        kind: ParamKind::Bool { default: false },
                    },
                    ParamSpec {
                        key: "position".into(),
                        label: "Placement".into(),
                        description: "Where to place the tag.".into(),
                        kind: ParamKind::Select {
                            default: "start".into(),
                            options: vec![
                                ParamOption {
                                    value: "start".into(),
                                    label: "Before text".into(),
                                },
                                ParamOption {
                                    value: "end".into(),
                                    label: "After text".into(),
                                },
                            ],
                        },
                    },
                ],
                events: Vec::new(),
            }],
            files: Vec::new(),
            capabilities: Vec::new(),
            actions: Vec::new(),
        };
        let program = include_bytes!(concat!(env!("OUT_DIR"), "/sample.bin"));
        Self::new(manifest, program.to_vec(), BTreeMap::new())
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

fn is_lower_hex_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn is_windows_reserved_stem(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn valid_bundled_path(path: &str, program: &str) -> bool {
    if path.is_empty()
        || path.chars().count() > MAX_FILE_PATH_CHARS
        || path.chars().any(char::is_control)
        || path.starts_with('/')
        || path.ends_with('/')
        || path.contains('\\')
        || path.contains(':')
    {
        return false;
    }
    let segments: Vec<&str> = path.split('/').collect();
    if segments.iter().any(|seg| {
        seg.is_empty()
            || *seg == "."
            || *seg == ".."
            || seg.ends_with('.')
            || seg.ends_with(' ')
            || is_windows_reserved_stem(seg)
    }) {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    if lower == "plugin.json"
        || lower == program.to_ascii_lowercase()
        || lower == "plugin.exe"
        || lower == NODES_FILE
        || lower == FILES_MANIFEST
        || lower == CAPABILITIES_FILE
        || lower == ACTIONS_FILE
        || lower == ALLOWED
        || lower == "work"
        || lower.starts_with("work/")
    {
        return false;
    }
    true
}

fn join_relative_posix(root: &Path, rel: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for seg in rel.split('/') {
        out.push(seg);
    }
    out
}

pub(super) fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

/// Recursively walks `root` without following symlinks and returns every regular file's
/// POSIX-style relative path. Rejects symlinks, special files, and empty subdirectories.
fn scan_package_tree(root: &Path) -> Result<BTreeSet<String>, PackageError> {
    let root_meta = root.symlink_metadata().map_err(PackageError::Io)?;
    if !root_meta.is_dir() || is_reparse_or_symlink(&root_meta) {
        return Err(PackageError::SymlinkOrSpecial(".".into()));
    }
    let mut found = BTreeSet::new();
    scan_dir_recursive(root, "", &mut found)?;
    Ok(found)
}

fn scan_dir_recursive(
    dir: &Path,
    prefix: &str,
    found: &mut BTreeSet<String>,
) -> Result<usize, PackageError> {
    let mut file_count = 0usize;
    for entry in fs::read_dir(dir).map_err(PackageError::Io)? {
        let entry = entry.map_err(PackageError::Io)?;
        let name_os = entry.file_name();
        let name = name_os
            .to_str()
            .ok_or_else(|| PackageError::UndeclaredFile("<non-utf8>".into()))?;
        let rel = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        let meta = path.symlink_metadata().map_err(PackageError::Io)?;
        if is_reparse_or_symlink(&meta) {
            return Err(PackageError::SymlinkOrSpecial(rel));
        }
        if meta.is_dir() {
            let child_files = scan_dir_recursive(&path, &rel, found)?;
            if child_files == 0 {
                return Err(PackageError::UndeclaredFile(rel));
            }
            file_count += child_files;
        } else if meta.is_file() {
            found.insert(rel);
            file_count += 1;
        } else {
            return Err(PackageError::SymlinkOrSpecial(rel));
        }
    }
    Ok(file_count)
}

fn read_program_checked(path: &Path, name: &str) -> Result<Vec<u8>, PackageError> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == NotFound => return Err(PackageError::MissingProgram(name.into())),
        Err(e) => return Err(PackageError::Io(e)),
    };
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return Err(PackageError::SymlinkOrSpecial(name.into()));
    }
    if meta.len() > MAX_PROGRAM_BYTES {
        return Err(PackageError::ProgramTooLarge {
            size: meta.len(),
            limit: MAX_PROGRAM_BYTES,
        });
    }
    let mut bytes = Vec::new();
    project_file::open_regular(path, MAX_PROGRAM_BYTES)
        .map_err(|e| match e.kind() {
            NotFound => PackageError::MissingProgram(name.into()),
            InvalidData => PackageError::SymlinkOrSpecial(name.into()),
            _ => PackageError::Io(e),
        })?
        .take(MAX_PROGRAM_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(PackageError::Io)?;
    if bytes.is_empty() {
        return Err(PackageError::InvalidManifest(format!(
            "program '{name}' is empty"
        )));
    }
    if bytes.len() as u64 > MAX_PROGRAM_BYTES {
        return Err(PackageError::ProgramTooLarge {
            size: bytes.len() as u64,
            limit: MAX_PROGRAM_BYTES,
        });
    }
    Ok(bytes)
}

fn read_bundled_file(
    path: &Path,
    rel: &str,
    used_before: u64,
    remaining: u64,
) -> Result<Vec<u8>, PackageError> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == NotFound => {
            return Err(PackageError::MissingBundledFile(rel.into()));
        }
        Err(e) => return Err(PackageError::Io(e)),
    };
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return Err(PackageError::SymlinkOrSpecial(rel.into()));
    }
    if meta.len() > remaining {
        return Err(PackageError::TotalSizeExceeded {
            total: used_before.saturating_add(meta.len()),
            limit: MAX_PACKAGE_BYTES,
        });
    }
    let mut bytes = Vec::new();
    project_file::open_regular(path, remaining)
        .map_err(|e| match e.kind() {
            NotFound => PackageError::MissingBundledFile(rel.into()),
            InvalidData => PackageError::SymlinkOrSpecial(rel.into()),
            _ => PackageError::Io(e),
        })?
        .take(remaining.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(PackageError::Io)?;
    if bytes.len() as u64 > remaining {
        return Err(PackageError::TotalSizeExceeded {
            total: used_before.saturating_add(bytes.len() as u64),
            limit: MAX_PACKAGE_BYTES,
        });
    }
    Ok(bytes)
}

#[cfg(test)]
mod schema;

const V1_KINDS: &[&str] = &["text.final"];
const V2_KINDS: &[&str] = &["text.final", "text.sink"];
const V3_NODES: &[&str] = &["text.final", "text.sink", "text.input", "event.source", "event.sink"];
const TEXT_CAPABILITIES: &[PluginCapability] = &[
    PluginCapability::Network,
    PluginCapability::Resident,
    PluginCapability::Input,
    PluginCapability::Event,
    PluginCapability::Actions,
];
const V3_SPECIAL: &[&str] = &["resident", "media"];

impl Manifest {
    /// Checks the 8 base fields shared by protocol 1, 2 and 3.
    fn check_base(&self) -> io::Result<()> {
        let kind = self.kind.as_str();
        let valid_kind = match self.protocol {
            1 => V1_KINDS.contains(&kind),
            2 => V2_KINDS.contains(&kind),
            3 => V3_NODES.contains(&kind) || V3_SPECIAL.contains(&kind),
            _ => false,
        };
        if ![&self.id, &self.version, &self.program, &self.license]
            .into_iter()
            .all(|s| token(s))
            || self.os != std::env::consts::OS
            || self.arch != std::env::consts::ARCH
            || !valid_kind
            || !matches!(self.protocol, 1 | 2 | 3)
            || (cfg!(windows) && !self.program.to_ascii_lowercase().ends_with(".exe"))
        {
            return Err(InvalidData.into());
        }
        Ok(())
    }

    pub(crate) fn check_detailed(&self) -> Result<(), PackageError> {
        self.check_base().map_err(|_| {
            PackageError::InvalidManifest(
                "base fields (id, version, program, license, os, arch, protocol, kind) are invalid or do not match this platform".into(),
            )
        })?;
        match self.protocol {
            1 => {
                if self.program_sha256.is_some() {
                    return Err(PackageError::InvalidManifest(
                        "protocol 1 manifests must not declare program_sha256".into(),
                    ));
                }
                if !self.nodes.is_empty() {
                    return Err(PackageError::InvalidManifest(
                        "protocol 1 manifests must not declare nodes".into(),
                    ));
                }
                if !self.files.is_empty() {
                    return Err(PackageError::InvalidManifest(
                        "protocol 1 manifests must not declare bundled files".into(),
                    ));
                }
                if !self.capabilities.is_empty() || !self.actions.is_empty() {
                    return Err(PackageError::InvalidManifest(
                        "protocol 1 manifests must not declare capabilities or actions".into(),
                    ));
                }
            }
            2 | 3 => {
                if self.protocol == 2 && (!self.capabilities.is_empty() || !self.actions.is_empty()) {
                    return Err(PackageError::InvalidManifest(
                        "protocol 2 manifests must not declare capabilities or actions".into(),
                    ));
                }
                if let Some(expected) = &self.program_sha256
                    && !is_lower_hex_sha256(expected)
                {
                    return Err(PackageError::InvalidManifest(
                        "invalid program_sha256".into(),
                    ));
                }
                if !(1..=MAX_NODES).contains(&self.nodes.len()) {
                    return Err(PackageError::InvalidManifest(format!(
                        "protocol {} manifests must declare between 1 and {MAX_NODES} nodes",
                        self.protocol
                    )));
                }
                let mut seen_caps = BTreeSet::new();
                for &cap in &self.capabilities {
                    if !seen_caps.insert(cap) {
                        return Err(PackageError::InvalidManifest(format!(
                            "duplicate capability '{}'",
                            cap.as_str()
                        )));
                    }
                }
                let media = self.kind == "media";
                if media {
                    let Some(required) = self.nodes.first().and_then(|n| super::stream::capability(&n.kind)) else {
                        return Err(PackageError::InvalidManifest("unknown media node".into()));
                    };
                    if self.nodes.len() != 1 || !seen_caps.contains(&required)
                        || seen_caps.iter().any(|c| *c != required && !matches!(c, PluginCapability::Network | PluginCapability::Gpu))
                        || !self.actions.is_empty() || !self.files.is_empty()
                    {
                        return Err(PackageError::InvalidManifest("invalid media grants".into()));
                    }
                } else if seen_caps.iter().any(|c| !TEXT_CAPABILITIES.contains(c)) {
                    return Err(PackageError::InvalidManifest("media capability on text plugin".into()));
                }
                let has_resident = seen_caps.contains(&PluginCapability::Resident);
                let has_input = seen_caps.contains(&PluginCapability::Input);
                let has_event = seen_caps.contains(&PluginCapability::Event);
                let has_actions = seen_caps.contains(&PluginCapability::Actions);

                if self.protocol == 3 && self.kind == "resident" && !has_resident {
                    return Err(PackageError::InvalidManifest(
                        "manifest kind 'resident' requires the 'resident' capability".into(),
                    ));
                }

                let mut seen = BTreeSet::new();
                for node in &self.nodes {
                    let valid_node_kind = if media {
                        super::stream::capability(&node.kind).is_some()
                    } else if self.protocol == 2 {
                        V2_KINDS.contains(&node.kind.as_str())
                    } else {
                        V3_NODES.contains(&node.kind.as_str())
                    };
                    if !token(&node.id)
                        || !seen.insert(node.id.as_str())
                        || !plain_text(&node.name, MAX_NODE_NAME_CHARS, false)
                        || !plain_text(&node.description, MAX_NODE_DESC_CHARS, true)
                        || !valid_node_kind
                    {
                        return Err(PackageError::InvalidManifest(format!(
                            "invalid declared node '{}'",
                            node.id
                        )));
                    }
                    if self.protocol == 2 && node.category == NodeCategoryTag::Input {
                        return Err(PackageError::InvalidManifest(format!(
                            "protocol 2 node '{}' cannot use input category",
                            node.id
                        )));
                    }
                    if !node.events.is_empty() {
                        if self.protocol != 3 || !node.is_event_sink() {
                            return Err(PackageError::InvalidManifest(format!(
                                "node '{}' cannot declare event subscriptions",
                                node.id
                            )));
                        }
                        let mut seen_topics = BTreeSet::new();
                        for topic in &node.events {
                            if !CORE_EVENT_TOPICS.contains(&topic.as_str())
                                || !seen_topics.insert(topic.as_str())
                            {
                                return Err(PackageError::InvalidManifest(format!(
                                    "invalid or duplicate event subscription '{}' on node '{}'",
                                    topic, node.id
                                )));
                            }
                        }
                    }
                    if node.is_input() && (!has_resident || !has_input) {
                        return Err(PackageError::InvalidManifest(format!(
                            "input node '{}' requires 'resident' and 'input' capabilities",
                            node.id
                        )));
                    }
                    if (node.is_event_source() || node.is_event_sink())
                        && (!has_resident || !has_event)
                    {
                        return Err(PackageError::InvalidManifest(format!(
                            "event node '{}' requires 'resident' and 'event' capabilities",
                            node.id
                        )));
                    }
                    params::check_specs(&node.params).map_err(|_| {
                        PackageError::InvalidManifest(format!(
                            "invalid parameter schema on node '{}'",
                            node.id
                        ))
                    })?;
                }
                if !self.actions.is_empty() {
                    if !has_resident || !has_actions {
                        return Err(PackageError::InvalidManifest(
                            "declaring actions requires 'resident' and 'actions' capabilities"
                                .into(),
                        ));
                    }
                    if self.actions.len() > MAX_ACTIONS {
                        return Err(PackageError::InvalidManifest(format!(
                            "at most {MAX_ACTIONS} actions may be declared"
                        )));
                    }
                    let mut seen_actions = BTreeSet::new();
                    for action in &self.actions {
                        if !token(&action.id)
                            || !seen_actions.insert(action.id.as_str())
                            || !plain_text(&action.label, MAX_ACTION_LABEL_CHARS, false)
                            || !plain_text(&action.description, MAX_ACTION_DESC_CHARS, true)
                        {
                            return Err(PackageError::InvalidManifest(format!(
                                "invalid declared action '{}'",
                                action.id
                            )));
                        }
                    }
                }
                if self.files.len() > MAX_BUNDLED_FILES {
                    return Err(PackageError::InvalidManifest(format!(
                        "at most {MAX_BUNDLED_FILES} bundled files may be declared"
                    )));
                }
                let mut seen_lower = BTreeSet::new();
                let mut normalized_paths = Vec::with_capacity(self.files.len());
                for file in &self.files {
                    if !valid_bundled_path(&file.path, &self.program) {
                        return Err(PackageError::InvalidManifest(format!(
                            "invalid bundled file path '{}'",
                            file.path
                        )));
                    }
                    if !is_lower_hex_sha256(&file.sha256) {
                        return Err(PackageError::InvalidManifest(format!(
                            "invalid sha256 for bundled file '{}'",
                            file.path
                        )));
                    }
                    let lower = file.path.to_ascii_lowercase();
                    if !seen_lower.insert(lower.clone()) {
                        return Err(PackageError::InvalidManifest(format!(
                            "duplicate bundled file path '{}'",
                            file.path
                        )));
                    }
                    normalized_paths.push(lower);
                }
                // Reject prefix collisions such as "dict" and "dict/terms.tsv".
                for (i, a) in normalized_paths.iter().enumerate() {
                    let dir_prefix = format!("{a}/");
                    for (j, b) in normalized_paths.iter().enumerate() {
                        if i != j && b.starts_with(&dir_prefix) {
                            return Err(PackageError::InvalidManifest(format!(
                                "bundled file path conflict between '{}' and '{}'",
                                self.files[i].path, self.files[j].path
                            )));
                        }
                    }
                }
            }
            _ => {
                return Err(PackageError::InvalidManifest(
                    "unsupported protocol version".into(),
                ));
            }
        }
        Ok(())
    }

    fn check(&self) -> io::Result<()> {
        self.check_detailed().map_err(io::Error::from)
    }

    /// Whether this manifest declares resident stdio execution (`protocol: 3` + `resident`).
    pub fn is_resident(&self) -> bool {
        self.protocol == 3 && self.capabilities.contains(&PluginCapability::Resident)
    }

    /// Whether this manifest declares `cap`.
    pub fn has_capability(&self, cap: PluginCapability) -> bool {
        self.capabilities.contains(&cap)
    }

    /// The set of Stage 4 capabilities that must be explicitly acknowledged at registration.
    pub fn required_capabilities(&self) -> BTreeSet<PluginCapability> {
        self.capabilities.iter().copied().collect()
    }

    /// Finds a declared node by its ID (always `None` for protocol 1).
    pub fn declared_node(&self, id: &str) -> Option<&DeclaredNode> {
        matches!(self.protocol, 2 | 3)
            .then(|| self.nodes.iter().find(|n| n.id == id))
            .flatten()
    }

    /// Finds a declared safe action by its ID (always `None` before protocol 3).
    pub fn declared_action(&self, id: &str) -> Option<&DeclaredAction> {
        (self.protocol == 3)
            .then(|| self.actions.iter().find(|a| a.id == id))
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
    let nodes: Vec<DeclaredNode> =
        serde_json::from_slice(&bytes).map_err(|e| io::Error::new(InvalidData, e))?;
    Ok((bytes, nodes))
}

fn read_files_manifest(dir: &Path) -> io::Result<(Vec<u8>, Vec<DeclaredFile>)> {
    let bytes = read(&dir.join(FILES_MANIFEST))?;
    if bytes.len() as u64 > project_file::LIMIT {
        return Err(InvalidData.into());
    }
    let files: Vec<DeclaredFile> =
        serde_json::from_slice(&bytes).map_err(|e| io::Error::new(InvalidData, e))?;
    Ok((bytes, files))
}

fn read_capabilities_file(dir: &Path) -> io::Result<(Vec<u8>, Vec<PluginCapability>)> {
    let bytes = read(&dir.join(CAPABILITIES_FILE))?;
    if bytes.len() as u64 > project_file::LIMIT {
        return Err(InvalidData.into());
    }
    let caps: Vec<PluginCapability> =
        serde_json::from_slice(&bytes).map_err(|e| io::Error::new(InvalidData, e))?;
    Ok((bytes, caps))
}

fn read_actions_file(dir: &Path) -> io::Result<(Vec<u8>, Vec<DeclaredAction>)> {
    let bytes = read(&dir.join(ACTIONS_FILE))?;
    if bytes.len() as u64 > project_file::LIMIT {
        return Err(InvalidData.into());
    }
    let actions: Vec<DeclaredAction> =
        serde_json::from_slice(&bytes).map_err(|e| io::Error::new(InvalidData, e))?;
    Ok((bytes, actions))
}

fn hydrate(root: &Path, stored: StoredEntry) -> Entry {
    let (nodes, files, capabilities, actions) = if matches!(stored.manifest.protocol, 2 | 3) {
        match installation_dir(root, &stored.installation) {
            Ok(dir) => {
                let nodes = read_nodes_file(&dir).map(|(_, n)| n).unwrap_or_default();
                let files = read_files_manifest(&dir).map(|(_, f)| f).unwrap_or_default();
                let (capabilities, actions) = if stored.manifest.protocol == 3 {
                    (
                        read_capabilities_file(&dir)
                            .map(|(_, c)| c)
                            .unwrap_or_default(),
                        read_actions_file(&dir).map(|(_, a)| a).unwrap_or_default(),
                    )
                } else {
                    (Vec::new(), Vec::new())
                };
                (nodes, files, capabilities, actions)
            }
            Err(_) => (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
        }
    } else {
        (Vec::new(), Vec::new(), Vec::new(), Vec::new())
    };
    Entry {
        manifest: stored
            .manifest
            .into_manifest(nodes, files, capabilities, actions),
        sha256: stored.sha256,
        installation: stored.installation,
    }
}

impl Entry {
    fn dir(&self, root: &Path) -> io::Result<PathBuf> {
        self.manifest.check_base()?;
        installation_dir(root, &self.installation)
    }
    pub(super) fn files_dir(&self, root: &Path) -> io::Result<Option<PathBuf>> {
        if self.manifest.files.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.dir(root)?.join(FILES_DIR)))
    }
    fn allowed_token(&self, dir: &Path) -> io::Result<String> {
        match self.manifest.protocol {
            3 => {
                let (nodes_bytes, nodes) = read_nodes_file(dir)?;
                if nodes != self.manifest.nodes {
                    return Err(InvalidData.into());
                }
                let files_digest = if !self.manifest.files.is_empty() {
                    let (files_bytes, files) = read_files_manifest(dir)?;
                    if files != self.manifest.files {
                        return Err(InvalidData.into());
                    }
                    digest(&files_bytes)
                } else {
                    "-".to_owned()
                };
                let caps_digest = if !self.manifest.capabilities.is_empty() {
                    let (caps_bytes, caps) = read_capabilities_file(dir)?;
                    if caps != self.manifest.capabilities {
                        return Err(InvalidData.into());
                    }
                    digest(&caps_bytes)
                } else {
                    "-".to_owned()
                };
                let actions_digest = if !self.manifest.actions.is_empty() {
                    let (actions_bytes, actions) = read_actions_file(dir)?;
                    if actions != self.manifest.actions {
                        return Err(InvalidData.into());
                    }
                    digest(&actions_bytes)
                } else {
                    "-".to_owned()
                };
                let caps_names = self
                    .manifest
                    .required_capabilities()
                    .into_iter()
                    .map(PluginCapability::as_str)
                    .collect::<Vec<_>>()
                    .join(",");
                Ok(format!(
                    "v3\n{}\n{}\n{}\n{}\n{}\n{}",
                    self.sha256,
                    digest(&nodes_bytes),
                    files_digest,
                    caps_digest,
                    actions_digest,
                    caps_names
                ))
            }
            2 => {
                let (nodes_bytes, nodes) = read_nodes_file(dir)?;
                if nodes != self.manifest.nodes {
                    return Err(InvalidData.into());
                }
                if !self.manifest.files.is_empty() {
                    let (files_bytes, files) = read_files_manifest(dir)?;
                    if files != self.manifest.files {
                        return Err(InvalidData.into());
                    }
                    Ok(format!(
                        "{}\n{}\n{}",
                        self.sha256,
                        digest(&nodes_bytes),
                        digest(&files_bytes)
                    ))
                } else {
                    Ok(format!("{}\n{}", self.sha256, digest(&nodes_bytes)))
                }
            }
            _ => Ok(self.sha256.clone()),
        }
    }
    pub(super) fn verify(&self, root: &Path) -> io::Result<PathBuf> {
        self.manifest.check()?;
        let dir = self.dir(root)?;
        directory(&dir)?;
        let exe = dir.join("plugin.exe");
        let exe_bytes = read(&exe)?;
        if digest(&exe_bytes) != self.sha256 {
            return Err(InvalidData.into());
        }
        if matches!(self.manifest.protocol, 2 | 3) {
            let (_, nodes) = read_nodes_file(&dir)?;
            if nodes != self.manifest.nodes {
                return Err(InvalidData.into());
            }
            let files_manifest_path = dir.join(FILES_MANIFEST);
            let files_root = dir.join(FILES_DIR);
            if self.manifest.files.is_empty() {
                if files_manifest_path.symlink_metadata().is_ok()
                    || files_root.symlink_metadata().is_ok()
                {
                    return Err(InvalidData.into());
                }
            } else {
                let (_, files) = read_files_manifest(&dir)?;
                if files != self.manifest.files {
                    return Err(InvalidData.into());
                }
                let found = scan_package_tree(&files_root).map_err(io::Error::from)?;
                let declared: BTreeSet<&str> =
                    self.manifest.files.iter().map(|f| f.path.as_str()).collect();
                if found.len() != declared.len()
                    || !found.iter().all(|rel| declared.contains(rel.as_str()))
                {
                    return Err(InvalidData.into());
                }
                let mut total = exe_bytes.len() as u64;
                for decl in &self.manifest.files {
                    let target = join_relative_posix(&files_root, &decl.path);
                    let remaining = MAX_PACKAGE_BYTES.saturating_sub(total);
                    let bytes = read_bundled_file(&target, &decl.path, total, remaining)
                        .map_err(io::Error::from)?;
                    total = total.saturating_add(bytes.len() as u64);
                    if total > MAX_PACKAGE_BYTES || digest(&bytes) != decl.sha256 {
                        return Err(InvalidData.into());
                    }
                }
            }
            let caps_path = dir.join(CAPABILITIES_FILE);
            let actions_path = dir.join(ACTIONS_FILE);
            if self.manifest.protocol == 3 {
                if self.manifest.capabilities.is_empty() {
                    if caps_path.symlink_metadata().is_ok() {
                        return Err(InvalidData.into());
                    }
                } else {
                    let (_, caps) = read_capabilities_file(&dir)?;
                    if caps != self.manifest.capabilities {
                        return Err(InvalidData.into());
                    }
                }
                if self.manifest.actions.is_empty() {
                    if actions_path.symlink_metadata().is_ok() {
                        return Err(InvalidData.into());
                    }
                } else {
                    let (_, actions) = read_actions_file(&dir)?;
                    if actions != self.manifest.actions {
                        return Err(InvalidData.into());
                    }
                }
            } else if caps_path.symlink_metadata().is_ok()
                || actions_path.symlink_metadata().is_ok()
            {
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
        if dir.join(REVOKED_MARKER).exists() {
            return Err(PermissionDenied.into());
        }
        let expected = self.allowed_token(&dir)?;
        let allowed = read(&dir.join(ALLOWED));
        if allowed.is_ok_and(|token| token == expected.as_bytes()) {
            Ok(exe)
        } else {
            Err(PermissionDenied.into())
        }
    }
    /// Returns the recorded emergency revocation reason if this copy was revoked by the official
    /// signed revocation list.
    pub(super) fn revocation_reason(&self, root: &Path) -> Option<String> {
        let dir = self.dir(root).ok()?;
        let raw = fs::read_to_string(dir.join(REVOKED_MARKER)).ok()?;
        let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
        Some(
            parsed
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("revoked")
                .to_owned(),
        )
    }
    /// Automatically invalidates local permission for a copy marked `revoked` by the official
    /// signed revocation list, without deleting the plugin's files on disk.
    pub(super) fn revoke_permission(
        &self,
        root: &Path,
        reason: &str,
        sha256: &str,
        issued_at: &str,
    ) -> io::Result<()> {
        let dir = self.dir(root)?;
        if !dir.is_dir() {
            return Ok(());
        }
        match fs::remove_file(dir.join(ALLOWED)) {
            Ok(()) => {}
            Err(e) if e.kind() == NotFound => {}
            Err(e) => return Err(e),
        }
        let marker = serde_json::json!({
            "reason": reason,
            "sha256": sha256,
            "issued_at": issued_at,
        });
        let bytes = serde_json::to_vec_pretty(&marker)
            .map_err(|e| io::Error::new(InvalidData, e.to_string()))?;
        let mut file = fs::File::create(dir.join(REVOKED_MARKER))?;
        file.write_all(&bytes)?;
        file.sync_all()
    }
    /// Records that the user allowed this copy after acknowledging every declared capability
    /// (ADR-034, Decision 4).
    pub(super) fn allow_with_consent(
        &self,
        root: &Path,
        acknowledged: &BTreeSet<PluginCapability>,
    ) -> io::Result<()> {
        if !self.manifest.required_capabilities().is_subset(acknowledged) {
            return Err(PermissionDenied.into());
        }
        self.verify(root)?;
        let dir = self.dir(root)?;
        if dir.join(REVOKED_MARKER).exists() {
            return Err(PermissionDenied.into());
        }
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
                .into_manifest(Vec::new(), Vec::new(), Vec::new(), Vec::new())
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
#[cfg(test)]
pub(super) fn install(
    root: &Path,
    program: &Candidate,
    replace: Option<&Entry>,
    host: &super::Host,
) -> io::Result<Installation> {
    install_with_consent(root, program, replace, &BTreeSet::new(), host)
}
pub(super) fn install_with_consent(
    root: &Path,
    program: &Candidate,
    replace: Option<&Entry>,
    acknowledged: &BTreeSet<PluginCapability>,
    host: &super::Host,
) -> io::Result<Installation> {
    install_with_cleanup(root, program, replace, acknowledged, host, remove_copy)
}
fn install_with_cleanup(
    root: &Path,
    program: &Candidate,
    replace: Option<&Entry>,
    acknowledged: &BTreeSet<PluginCapability>,
    host: &super::Host,
    cleanup: impl FnOnce(&Path, &Entry) -> io::Result<()>,
) -> io::Result<Installation> {
    let mut manifest = program.manifest.clone();
    manifest.check()?;
    if !manifest.required_capabilities().is_subset(acknowledged) {
        return Err(PermissionDenied.into());
    }
    // `Entry.sha256` records the canonical executable digest; clear the optional manifest input
    // field so `Installation.entry` matches `hydrate()` when `entries()` reloads `registry.json`.
    manifest.program_sha256 = None;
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
        if matches!(entry.manifest.protocol, 2 | 3) {
            let nodes_bytes = serde_json::to_vec(&entry.manifest.nodes)?;
            if nodes_bytes.len() as u64 > project_file::LIMIT {
                return Err(InvalidData.into());
            }
            let mut nodes_file = fs::File::create(dir.join(NODES_FILE))?;
            nodes_file.write_all(&nodes_bytes)?;
            nodes_file.sync_all()?;
            if !entry.manifest.files.is_empty() {
                if program.files.len() != entry.manifest.files.len()
                    || program.total_bytes() > MAX_PACKAGE_BYTES
                {
                    return Err(InvalidData.into());
                }
                let files_bytes = serde_json::to_vec(&entry.manifest.files)?;
                if files_bytes.len() as u64 > project_file::LIMIT {
                    return Err(InvalidData.into());
                }
                let mut files_manifest = fs::File::create(dir.join(FILES_MANIFEST))?;
                files_manifest.write_all(&files_bytes)?;
                files_manifest.sync_all()?;
                let files_root = dir.join(FILES_DIR);
                fs::create_dir(&files_root)?;
                for decl in &entry.manifest.files {
                    let bytes = program.files.get(&decl.path).ok_or(InvalidData)?;
                    if digest(bytes) != decl.sha256 {
                        return Err(InvalidData.into());
                    }
                    let dst = join_relative_posix(&files_root, &decl.path);
                    if let Some(parent) = dst.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut opts = fs::File::options();
                    opts.write(true).create_new(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        opts.mode(0o600);
                    }
                    let mut f = opts.open(&dst)?;
                    f.write_all(bytes)?;
                    f.sync_all()?;
                }
            }
            if entry.manifest.protocol == 3 {
                if !entry.manifest.capabilities.is_empty() {
                    let caps_bytes = serde_json::to_vec(&entry.manifest.capabilities)?;
                    if caps_bytes.len() as u64 > project_file::LIMIT {
                        return Err(InvalidData.into());
                    }
                    let mut caps_file = fs::File::create(dir.join(CAPABILITIES_FILE))?;
                    caps_file.write_all(&caps_bytes)?;
                    caps_file.sync_all()?;
                }
                if !entry.manifest.actions.is_empty() {
                    let actions_bytes = serde_json::to_vec(&entry.manifest.actions)?;
                    if actions_bytes.len() as u64 > project_file::LIMIT {
                        return Err(InvalidData.into());
                    }
                    let mut actions_file = fs::File::create(dir.join(ACTIONS_FILE))?;
                    actions_file.write_all(&actions_bytes)?;
                    actions_file.sync_all()?;
                }
            }
        }
        entry.allow_with_consent(root, acknowledged)?;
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
        let installed = install_with_cleanup(root, &Candidate::example(), Some(&old), &BTreeSet::new(), &host, |_, _| {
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
        let result = install_with_cleanup(&root, &Candidate::example(), Some(&old), &BTreeSet::new(), &host, |_, _| {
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
        let new = install_with_cleanup(&root, &Candidate::example(), Some(&old), &BTreeSet::new(), &host, |root, _| {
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

    #[test]
    fn params_schema_supports_five_types_and_rejects_secret_or_invalid_declarations() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let root = store.path().join("plugins");
        let host = Host::default();
        let manifest = v2_manifest_json(serde_json::json!([
            {
                "id": "all_types",
                "name": "All Types",
                "description": "Covers all five non-secret parameter types",
                "category": "transform",
                "kind": "text.final",
                "params": [
                    {"key": "tag", "label": "Tag", "type": "string", "default": "[OK] ", "max_length": 32, "placeholder": "Prefix"},
                    {"key": "count", "label": "Count", "type": "int", "default": 2, "min": 1, "max": 5, "step": 1},
                    {"key": "scale", "label": "Scale", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0, "step": 0.25},
                    {"key": "loud", "label": "Loud", "type": "bool", "default": true},
                    {"key": "mode", "label": "Mode", "type": "select", "default": "a", "options": [{"value": "a", "label": "Alpha"}, {"value": "b", "label": "Beta"}]}
                ]
            }
        ]));
        write_v2_folder(src.path(), &manifest);
        let cand = Candidate::validate_folder(src.path()).unwrap();
        assert_eq!(cand.manifest.nodes[0].params.len(), 5);
        let entry = install(&root, &cand, None, &host).unwrap().entry;
        assert_eq!(list(&root).unwrap(), [entry.clone()]);
        assert!(entry.permitted(&root).is_ok());

        // Reject secret types, unknown secret fields, and invalid bounds/defaults.
        let bad_params: [serde_json::Value; 10] = [
            serde_json::json!([{"key": "k", "label": "K", "type": "secret", "default": ""}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "password", "default": ""}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "string", "default": "", "secret": true}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "string", "default": "x"}, {"key": "k", "label": "K2", "type": "bool", "default": false}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "int", "default": 10, "min": 1, "max": 5}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "int", "default": 2, "step": 0}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "float", "default": 2.0, "min": 0.0, "max": 1.0}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "select", "default": "missing", "options": [{"value": "a", "label": "A"}]}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "string", "default": "a\nb"}]),
            serde_json::json!([{"key": "k", "label": "K", "type": "string", "default": "", "max_length": 513}]),
        ];
        for (idx, params) in bad_params.iter().enumerate() {
            let bad_dir = tempfile::tempdir().unwrap();
            let bad = v2_manifest_json(serde_json::json!([
                {"id": "n", "name": "N", "kind": "text.final", "params": params}
            ]));
            write_v2_folder(bad_dir.path(), &bad);
            assert!(
                matches!(
                    Candidate::validate_folder(bad_dir.path()),
                    Err(PackageError::InvalidManifest(_))
                ),
                "bad param case {idx} should fail: {params}"
            );
        }
    }

    #[test]
    fn directory_package_validates_declared_files_and_rejects_undeclared_mismatch_and_oversize() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let root = store.path().join("plugins");
        let host = Host::default();
        let prog = if cfg!(windows) { "multi.exe" } else { "multi" };
        let dict_bytes = b"foo\tbar\n";
        let dict_hash = digest(dict_bytes);
        let rules_bytes = br#"{"replace":true}"#;
        let rules_hash = digest(rules_bytes);

        fs::create_dir_all(src.path().join("data")).unwrap();
        fs::write(src.path().join("data/dict.tsv"), dict_bytes).unwrap();
        fs::write(src.path().join("rules.json"), rules_bytes).unwrap();
        fs::write(src.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let manifest = serde_json::json!({
            "id": "org.example.bundle",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [{"id": "dict", "name": "Dict", "kind": "text.final"}],
            "files": [
                {"path": "data/dict.tsv", "sha256": dict_hash},
                {"path": "rules.json", "sha256": rules_hash}
            ]
        });
        fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();

        let cand = Candidate::validate_folder(src.path()).unwrap();
        assert_eq!(cand.manifest.files.len(), 2);
        let entry = install(&root, &cand, None, &host).unwrap().entry;
        assert_eq!(list(&root).unwrap(), [entry.clone()]);
        assert!(entry.permitted(&root).is_ok());

        // 1. Undeclared file in package folder is rejected.
        fs::write(src.path().join("extra.txt"), b"sneaky").unwrap();
        assert!(matches!(
            Candidate::validate_folder(src.path()),
            Err(PackageError::UndeclaredFile(ref p)) if p == "extra.txt"
        ));
        fs::remove_file(src.path().join("extra.txt")).unwrap();

        // Empty undeclared subdirectory is also rejected.
        fs::create_dir(src.path().join("empty_dir")).unwrap();
        assert!(matches!(
            Candidate::validate_folder(src.path()),
            Err(PackageError::UndeclaredFile(ref p)) if p == "empty_dir"
        ));
        fs::remove_dir(src.path().join("empty_dir")).unwrap();

        // 2. Hash mismatch is rejected.
        fs::write(src.path().join("data/dict.tsv"), b"foo\tbaz\n").unwrap();
        assert!(matches!(
            Candidate::validate_folder(src.path()),
            Err(PackageError::HashMismatch { ref path, .. }) if path == "data/dict.tsv"
        ));
        fs::write(src.path().join("data/dict.tsv"), dict_bytes).unwrap();
        assert!(Candidate::validate_folder(src.path()).is_ok());

        // 3. Total size limit exceeded is rejected.
        let big_dir = tempfile::tempdir().unwrap();
        let chunk = vec![b'x'; (17 << 20) as usize];
        let chunk_hash = digest(&chunk);
        fs::write(big_dir.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        fs::write(big_dir.path().join("part1.bin"), &chunk).unwrap();
        fs::write(big_dir.path().join("part2.bin"), &chunk).unwrap();
        let big_manifest = serde_json::json!({
            "id": "org.example.big",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [{"id": "big", "name": "Big", "kind": "text.final"}],
            "files": [
                {"path": "part1.bin", "sha256": chunk_hash},
                {"path": "part2.bin", "sha256": chunk_hash}
            ]
        });
        fs::write(big_dir.path().join("plugin.json"), big_manifest.to_string()).unwrap();
        assert!(matches!(
            Candidate::validate_folder(big_dir.path()),
            Err(PackageError::TotalSizeExceeded { .. })
        ));

        // 4. Installed bundled file tampering or undeclared planting fails closed.
        let install_dir = entry.dir(&root).unwrap();
        let installed_dict = install_dir.join(FILES_DIR).join("data/dict.tsv");
        fs::write(&installed_dict, b"tampered").unwrap();
        assert_eq!(entry.permitted(&root).unwrap_err().kind(), InvalidData);
        fs::write(&installed_dict, dict_bytes).unwrap();
        assert!(entry.permitted(&root).is_ok());

        let planted = install_dir.join(FILES_DIR).join("planted.txt");
        fs::write(&planted, b"extra").unwrap();
        assert_eq!(entry.permitted(&root).unwrap_err().kind(), InvalidData);
        fs::remove_file(&planted).unwrap();
        assert!(entry.permitted(&root).is_ok());

        // Deleting files.json while files/ remains fails verification as damaged (InvalidData).
        fs::remove_file(install_dir.join(FILES_MANIFEST)).unwrap();
        let reloaded = list(&root).unwrap().remove(0);
        assert_eq!(reloaded.permitted(&root).unwrap_err().kind(), InvalidData);
        // Deleting files/ as well leaves a 3-line allowed token mismatch -> PermissionDenied.
        fs::remove_dir_all(install_dir.join(FILES_DIR)).unwrap();
        let reloaded = list(&root).unwrap().remove(0);
        assert_eq!(reloaded.permitted(&root).unwrap_err().kind(), PermissionDenied);
    }

    // CT-35 (docs/spec/contracts.md): Stage 4 capabilities and actions require explicit consent and
    // stay bound to the local permission token so tampering invalidates permission.
    #[test]
    fn v3_manifest_capabilities_actions_consent_and_tamper_detection() {
        let src = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let root = store.path().join("plugins");
        let host = Host::default();
        let prog = if cfg!(windows) { "resident.exe" } else { "resident" };
        fs::write(src.path().join(prog), b"#!/bin/sh\nexit 0\n").unwrap();
        let manifest = serde_json::json!({
            "id": "org.example.stage4",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 3,
            "kind": "resident",
            "capabilities": ["resident", "input", "event", "actions", "network"],
            "nodes": [
                {
                    "id": "stream_in",
                    "name": "Stream Chat",
                    "description": "Emits stream messages as receiver-side text.",
                    "category": "input",
                    "kind": "text.input"
                },
                {
                    "id": "ev_src",
                    "name": "Timer Events",
                    "kind": "event.source"
                },
                {
                    "id": "ev_sink",
                    "name": "Overlay Notifier",
                    "kind": "event.sink",
                    "events": ["speech.start", "vrchat.mute_change"]
                }
            ],
            "actions": [
                {
                    "id": "reload",
                    "label": "Reload rules",
                    "description": "Reloads filter rules.",
                    "vr_menu": true
                }
            ]
        });
        fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();

        let candidate = Candidate::validate_folder(src.path()).unwrap();
        assert!(candidate.manifest.is_resident());
        assert_eq!(candidate.manifest.capabilities.len(), 5);
        assert_eq!(candidate.manifest.actions.len(), 1);
        assert!(candidate.manifest.actions[0].vr_menu);

        // Installing without acknowledging declared capabilities is refused.
        assert_eq!(
            install(&root, &candidate, None, &host).unwrap_err().kind(),
            PermissionDenied
        );
        let partial = BTreeSet::from([PluginCapability::Resident, PluginCapability::Input]);
        assert_eq!(
            install_with_consent(&root, &candidate, None, &partial, &host)
                .unwrap_err()
                .kind(),
            PermissionDenied
        );

        // Acknowledging every declared capability succeeds.
        let all_caps = candidate.manifest.required_capabilities();
        let entry = install_with_consent(&root, &candidate, None, &all_caps, &host)
            .unwrap()
            .entry;
        assert!(entry.permitted(&root).is_ok());

        // registry.json keeps the 0.10.0-compatible StoredManifest shape.
        let reg_raw = fs::read_to_string(root.join("registry.json")).unwrap();
        assert!(!reg_raw.contains("capabilities"));
        assert!(!reg_raw.contains("vr_menu"));

        // Hydrating from disk restores capabilities, nodes, and actions.
        let listed = list(&root).unwrap();
        assert_eq!(listed, [entry.clone()]);

        // Tampering with capabilities.json or actions.json invalidates permission.
        let dir = entry.dir(&root).unwrap();
        let orig_caps = fs::read(dir.join(CAPABILITIES_FILE)).unwrap();
        fs::write(dir.join(CAPABILITIES_FILE), b"[\"resident\"]").unwrap();
        assert_eq!(entry.permitted(&root).unwrap_err().kind(), NotFound);
        let reloaded = list(&root).unwrap().remove(0);
        assert_eq!(reloaded.permitted(&root).unwrap_err().kind(), InvalidData);
        fs::write(dir.join(CAPABILITIES_FILE), &orig_caps).unwrap();
        assert!(entry.permitted(&root).is_ok());

        let orig_actions = fs::read(dir.join(ACTIONS_FILE)).unwrap();
        fs::write(
            dir.join(ACTIONS_FILE),
            b"[{\"id\":\"reload\",\"label\":\"Tampered\",\"vr_menu\":true}]",
        )
        .unwrap();
        assert_eq!(entry.permitted(&root).unwrap_err().kind(), NotFound);
        let reloaded = list(&root).unwrap().remove(0);
        assert_eq!(reloaded.permitted(&root).unwrap_err().kind(), PermissionDenied);
        fs::write(dir.join(ACTIONS_FILE), &orig_actions).unwrap();
        assert!(entry.permitted(&root).is_ok());
    }

    #[test]
    fn v3_manifest_rejects_undeclared_capabilities_and_v2_rejects_stage4_fields() {
        let prog = if cfg!(windows) { "p.exe" } else { "p" };
        let make = |val: serde_json::Value| -> Result<Candidate, PackageError> {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("plugin.json"), val.to_string()).unwrap();
            fs::write(dir.path().join(prog), b"#!/bin/sh\nexit 0\n").unwrap();
            Candidate::validate_folder(dir.path())
        };

        // text.input without input capability is refused.
        assert!(make(serde_json::json!({
            "id": "org.example.bad1", "version": "1", "license": "MIT",
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "program": prog, "protocol": 3, "kind": "resident",
            "capabilities": ["resident"],
            "nodes": [{"id": "in", "name": "In", "kind": "text.input"}]
        })).is_err());

        // event.sink with unknown core event topic is refused.
        assert!(make(serde_json::json!({
            "id": "org.example.bad2", "version": "1", "license": "MIT",
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "program": prog, "protocol": 3, "kind": "resident",
            "capabilities": ["resident", "event"],
            "nodes": [{"id": "ev", "name": "Ev", "kind": "event.sink", "events": ["unknown.topic"]}]
        })).is_err());

        // actions without actions capability is refused.
        assert!(make(serde_json::json!({
            "id": "org.example.bad3", "version": "1", "license": "MIT",
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "program": prog, "protocol": 3, "kind": "resident",
            "capabilities": ["resident"],
            "nodes": [{"id": "t", "name": "T", "kind": "text.final"}],
            "actions": [{"id": "a", "label": "Run"}]
        })).is_err());

        // protocol 2 rejects Stage 4 capabilities and node kinds.
        assert!(make(serde_json::json!({
            "id": "org.example.bad4", "version": "1", "license": "MIT",
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "program": prog, "protocol": 2, "kind": "text.final",
            "capabilities": ["resident"],
            "nodes": [{"id": "t", "name": "T", "kind": "text.final"}]
        })).is_err());
    }
}
