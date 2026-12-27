//! Offline `.astarot-plugin` single-archive validation and deterministic packing.
//!
//! An `.astarot-plugin` archive is a gzip-compressed tar stream whose root matches a directory
//! plugin package (`plugin.json`, the declared executable, and any declared `files[]` entries).
//! Validation runs completely in memory before user consent and never writes to disk.

use super::registry::{
    Candidate, MAX_PACKAGE_BYTES, MAX_PROGRAM_BYTES, Manifest, PackageError, digest,
    is_reparse_or_symlink, is_windows_reserved_stem,
};
use crate::config::project_file;
use flate2::{Compression, GzBuilder, bufread::GzDecoder};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Cursor, ErrorKind::NotFound, Read, Write},
    path::{Path, PathBuf},
};

/// File extension for offline single-archive plugin packages.
pub const ARCHIVE_EXTENSION: &str = "astarot-plugin";
/// Maximum compressed archive file size on disk (32 MiB).
pub const MAX_ARCHIVE_BYTES: u64 = MAX_PACKAGE_BYTES;
/// Maximum uncompressed tar byte stream accepted during validation (blocks gzip bombs).
pub const MAX_UNCOMPRESSED_ARCHIVE_BYTES: u64 = MAX_PACKAGE_BYTES + (2 << 20);
/// Maximum number of tar entries accepted in a single plugin archive (blocks entry-count bombs).
pub const MAX_ARCHIVE_ENTRIES: usize = 160;
const MAX_ARCHIVE_PATH_CHARS: usize = 256;
const EXAMPLE_ID: &str = "org.astarot.prefix";

/// Summary returned by [`pack_archive`] after validating and writing a `.astarot-plugin` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePackage {
    pub candidate: Candidate,
    pub archive_bytes: u64,
    pub archive_sha256: String,
}

/// Returns whether `path` has the `.astarot-plugin` extension (ASCII case-insensitive).
pub fn is_archive_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ARCHIVE_EXTENSION))
}

struct BoundedReader<R> {
    inner: R,
    read: u64,
    limit: u64,
    overflowed: bool,
}

impl<R> BoundedReader<R> {
    fn new(inner: R, limit: u64) -> Self {
        Self {
            inner,
            read: 0,
            limit,
            overflowed: false,
        }
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.overflowed {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "uncompressed archive size limit exceeded",
            ));
        }
        let remaining = self.limit.saturating_sub(self.read);
        let cap = (remaining.saturating_add(1)).min(buf.len() as u64) as usize;
        if cap == 0 {
            self.overflowed = true;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "uncompressed archive size limit exceeded",
            ));
        }
        let n = self.inner.read(&mut buf[..cap])?;
        self.read = self.read.saturating_add(n as u64);
        if self.read > self.limit {
            self.overflowed = true;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "uncompressed archive size limit exceeded",
            ));
        }
        Ok(n)
    }
}

enum NormalizedPath {
    Root,
    Relative(String),
}

fn normalize_archive_path(raw: &str, is_dir: bool) -> Result<NormalizedPath, PackageError> {
    if raw.is_empty()
        || raw.chars().count() > MAX_ARCHIVE_PATH_CHARS
        || raw.chars().any(char::is_control)
        || raw.starts_with('/')
        || raw.contains('\\')
        || raw.contains(':')
    {
        return Err(PackageError::InvalidArchive(format!(
            "unsafe archive entry path '{raw}'"
        )));
    }
    let mut trimmed = raw;
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    if is_dir {
        trimmed = trimmed.trim_end_matches('/');
        if trimmed.is_empty() || trimmed == "." {
            return Ok(NormalizedPath::Root);
        }
    } else if trimmed.ends_with('/') {
        return Err(PackageError::InvalidArchive(format!(
            "regular file entry ends with '/': '{raw}'"
        )));
    }
    if trimmed.is_empty() {
        return Err(PackageError::InvalidArchive(format!(
            "empty archive entry path '{raw}'"
        )));
    }
    for seg in trimmed.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.ends_with('.')
            || seg.ends_with(' ')
            || is_windows_reserved_stem(seg)
        {
            return Err(PackageError::InvalidArchive(format!(
                "unsafe archive entry path '{raw}'"
            )));
        }
    }
    Ok(NormalizedPath::Relative(trimmed.to_owned()))
}

fn read_archive_file(path: &Path) -> Result<Vec<u8>, PackageError> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) => return Err(PackageError::Io(e)),
    };
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return Err(PackageError::SymlinkOrSpecial(
            path.display().to_string(),
        ));
    }
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(PackageError::ArchiveTooLarge {
            size: meta.len(),
            limit: MAX_ARCHIVE_BYTES,
        });
    }
    let mut bytes = Vec::new();
    project_file::open_regular(path, MAX_ARCHIVE_BYTES)
        .map_err(|e| match e.kind() {
            NotFound => PackageError::Io(e),
            io::ErrorKind::InvalidData => PackageError::SymlinkOrSpecial(path.display().to_string()),
            _ => PackageError::Io(e),
        })?
        .take(MAX_ARCHIVE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(PackageError::Io)?;
    if bytes.is_empty() {
        return Err(PackageError::InvalidArchive("archive file is empty".into()));
    }
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(PackageError::ArchiveTooLarge {
            size: bytes.len() as u64,
            limit: MAX_ARCHIVE_BYTES,
        });
    }
    Ok(bytes)
}

/// Validates an offline `.astarot-plugin` archive completely in memory without writing to disk.
pub(super) fn validate_archive(path: &Path) -> Result<Candidate, PackageError> {
    if !is_archive_path(path) {
        return Err(PackageError::InvalidArchive(format!(
            "plugin archive must end with '.{ARCHIVE_EXTENSION}'"
        )));
    }
    let raw_archive = read_archive_file(path)?;
    validate_archive_bytes(&raw_archive)
}

/// Validates raw `.astarot-plugin` gzip-tar archive bytes completely in memory without writing to disk.
/// Shared by offline archive import (stage 6a), external catalogs (stage 6b), and the official
/// plugin registry (stage 6c).
pub(super) fn validate_archive_bytes(raw_archive: &[u8]) -> Result<Candidate, PackageError> {
    if raw_archive.is_empty() {
        return Err(PackageError::InvalidArchive("archive file is empty".into()));
    }
    if raw_archive.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(PackageError::ArchiveTooLarge {
            size: raw_archive.len() as u64,
            limit: MAX_ARCHIVE_BYTES,
        });
    }
    let archive_sha256 = digest(raw_archive);

    let decoder = GzDecoder::new(Cursor::new(raw_archive));
    let bounded = BoundedReader::new(decoder, MAX_UNCOMPRESSED_ARCHIVE_BYTES);
    let mut tar = tar::Archive::new(bounded);

    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_lower: BTreeSet<String> = BTreeSet::new();
    let mut dirs: BTreeSet<String> = BTreeSet::new();
    let mut entry_count = 0usize;
    let mut payload_bytes = 0u64;

    {
        let entries = tar
            .entries()
            .map_err(|e| PackageError::InvalidArchive(format!("could not read archive: {e}")))?;
        for entry in entries {
            entry_count += 1;
            if entry_count > MAX_ARCHIVE_ENTRIES {
                return Err(PackageError::InvalidArchive(format!(
                    "archive exceeds maximum of {MAX_ARCHIVE_ENTRIES} entries"
                )));
            }
            let mut entry = entry.map_err(|e| {
                if e.to_string().contains("uncompressed archive size limit exceeded") {
                    PackageError::ArchiveTooLarge {
                        size: MAX_UNCOMPRESSED_ARCHIVE_BYTES + 1,
                        limit: MAX_UNCOMPRESSED_ARCHIVE_BYTES,
                    }
                } else {
                    PackageError::InvalidArchive(format!("corrupt archive entry: {e}"))
                }
            })?;
            let path_bytes = entry.path_bytes();
            let raw_path = std::str::from_utf8(path_bytes.as_ref()).map_err(|_| {
                PackageError::InvalidArchive("archive contains a non-UTF-8 entry path".into())
            })?;
            let entry_type = entry.header().entry_type();
            match entry_type {
                tar::EntryType::Directory => {
                    if let NormalizedPath::Relative(rel) = normalize_archive_path(raw_path, true)? {
                        dirs.insert(rel);
                    }
                }
                tar::EntryType::Regular => {
                    let NormalizedPath::Relative(rel) = normalize_archive_path(raw_path, false)?
                    else {
                        return Err(PackageError::InvalidArchive(format!(
                            "invalid regular file path '{raw_path}'"
                        )));
                    };
                    let lower = rel.to_ascii_lowercase();
                    if !seen_lower.insert(lower) {
                        return Err(PackageError::InvalidArchive(format!(
                            "duplicate archive entry '{rel}'"
                        )));
                    }
                    let declared_size = entry.header().size().map_err(|e| {
                        PackageError::InvalidArchive(format!("invalid size header for '{rel}': {e}"))
                    })?;
                    let is_manifest = rel == "plugin.json";
                    let max_for_entry = if is_manifest {
                        project_file::LIMIT
                    } else {
                        MAX_PACKAGE_BYTES.saturating_sub(payload_bytes)
                    };
                    if declared_size > max_for_entry {
                        return Err(if is_manifest {
                            PackageError::InvalidManifest(format!(
                                "plugin.json exceeds {} bytes",
                                project_file::LIMIT
                            ))
                        } else {
                            PackageError::TotalSizeExceeded {
                                total: payload_bytes.saturating_add(declared_size),
                                limit: MAX_PACKAGE_BYTES,
                            }
                        });
                    }
                    let mut buf = Vec::with_capacity(declared_size.min(64 * 1024) as usize);
                    entry
                        .by_ref()
                        .take(max_for_entry.saturating_add(1))
                        .read_to_end(&mut buf)
                        .map_err(|e| {
                            if e.to_string().contains("uncompressed archive size limit exceeded") {
                                PackageError::ArchiveTooLarge {
                                    size: MAX_UNCOMPRESSED_ARCHIVE_BYTES + 1,
                                    limit: MAX_UNCOMPRESSED_ARCHIVE_BYTES,
                                }
                            } else {
                                PackageError::InvalidArchive(format!(
                                    "failed to read archive entry '{rel}': {e}"
                                ))
                            }
                        })?;
                    if buf.len() as u64 > max_for_entry {
                        return Err(if is_manifest {
                            PackageError::InvalidManifest(format!(
                                "plugin.json exceeds {} bytes",
                                project_file::LIMIT
                            ))
                        } else {
                            PackageError::TotalSizeExceeded {
                                total: payload_bytes.saturating_add(buf.len() as u64),
                                limit: MAX_PACKAGE_BYTES,
                            }
                        });
                    }
                    if !is_manifest {
                        payload_bytes = payload_bytes.saturating_add(buf.len() as u64);
                    }
                    files.insert(rel, buf);
                }
                _ => {
                    return Err(PackageError::SymlinkOrSpecial(raw_path.to_owned()));
                }
            }
        }
    }

    // Drain any remaining tar padding and verify the gzip CRC32 + ISIZE trailer.
    let mut remainder = tar.into_inner();
    let mut drain = [0u8; 4096];
    loop {
        match remainder.read(&mut drain) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.to_string().contains("uncompressed archive size limit exceeded") => {
                return Err(PackageError::ArchiveTooLarge {
                    size: MAX_UNCOMPRESSED_ARCHIVE_BYTES + 1,
                    limit: MAX_UNCOMPRESSED_ARCHIVE_BYTES,
                });
            }
            Err(e) => {
                return Err(PackageError::InvalidArchive(format!(
                    "corrupt gzip stream or trailer: {e}"
                )));
            }
        }
    }
    // Ensure there are no trailing garbage bytes after the gzip member.
    let cursor = remainder.inner.into_inner();
    if cursor.position() as usize != raw_archive.len() {
        return Err(PackageError::InvalidArchive(
            "unexpected trailing data after gzip archive".into(),
        ));
    }

    let manifest_bytes = files
        .remove("plugin.json")
        .ok_or_else(|| PackageError::InvalidManifest("plugin.json is missing".into()))?;
    let raw = project_file::parse_json(&manifest_bytes).map_err(|e| {
        PackageError::InvalidManifest(format!("could not parse plugin.json: {e}"))
    })?;
    if !raw.is_object() {
        return Err(PackageError::InvalidManifest(
            "plugin.json root must be a JSON object".into(),
        ));
    }
    let m: Manifest = serde_json::from_value(raw)
        .map_err(|e| PackageError::InvalidManifest(e.to_string()))?;
    m.check_detailed()?;
    if m.id == EXAMPLE_ID {
        return Err(PackageError::ReservedId(m.id));
    }

    let program = files
        .remove(&m.program)
        .ok_or_else(|| PackageError::MissingProgram(m.program.clone()))?;
    if program.is_empty() {
        return Err(PackageError::InvalidManifest(format!(
            "program '{}' is empty",
            m.program
        )));
    }
    if program.len() as u64 > MAX_PROGRAM_BYTES {
        return Err(PackageError::ProgramTooLarge {
            size: program.len() as u64,
            limit: MAX_PROGRAM_BYTES,
        });
    }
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

    let mut bundled = BTreeMap::new();
    let mut total = program.len() as u64;
    let mut allowed_ancestors: BTreeSet<String> = BTreeSet::new();
    for decl in &m.files {
        let bytes = files
            .remove(&decl.path)
            .ok_or_else(|| PackageError::MissingBundledFile(decl.path.clone()))?;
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
        // Record every parent directory of a declared file so legitimate directory entries pass.
        let mut cursor = decl.path.as_str();
        while let Some((parent, _)) = cursor.rsplit_once('/') {
            allowed_ancestors.insert(parent.to_owned());
            cursor = parent;
        }
        bundled.insert(decl.path.clone(), bytes);
    }

    if let Some((extra, _)) = files.into_iter().next() {
        return Err(PackageError::UndeclaredFile(extra));
    }
    for dir in dirs {
        if !allowed_ancestors.contains(&dir) {
            return Err(PackageError::UndeclaredFile(dir));
        }
    }

    Ok(Candidate::from_archive(m, program, bundled, archive_sha256))
}

fn append_tar_file<W: Write>(
    builder: &mut tar::Builder<W>,
    rel_path: &str,
    bytes: &[u8],
    mode: u32,
) -> Result<(), PackageError> {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(bytes.len() as u64);
    header.set_mode(mode);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    builder
        .append_data(&mut header, rel_path, bytes)
        .map_err(|e| PackageError::InvalidArchive(format!("failed to pack '{rel_path}': {e}")))
}

fn output_inside_folder(folder: &Path, output: &Path) -> io::Result<bool> {
    let canon_folder = fs::canonicalize(folder)?;
    let parent = output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let canon_parent = fs::canonicalize(parent)?;
    Ok(canon_parent.starts_with(&canon_folder))
}

/// Validates a plugin package folder and packs it into a deterministic `.astarot-plugin` archive.
pub fn pack_archive(folder: &Path, output: &Path) -> Result<ArchivePackage, PackageError> {
    if !is_archive_path(output) {
        return Err(PackageError::InvalidArchive(format!(
            "output archive must end with '.{ARCHIVE_EXTENSION}'"
        )));
    }
    let candidate = Candidate::validate_folder(folder)?;
    let manifest_bytes =
        project_file::read_bytes(&folder.join("plugin.json")).map_err(PackageError::Io)?;

    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(PackageError::Io)?;
    }
    if output_inside_folder(folder, output).map_err(PackageError::Io)? {
        return Err(PackageError::InvalidArchive(
            "output archive path must be outside the source package folder".into(),
        ));
    }
    if let Ok(meta) = output.symlink_metadata()
        && (is_reparse_or_symlink(&meta) || meta.is_dir())
    {
        return Err(PackageError::SymlinkOrSpecial(
            output.display().to_string(),
        ));
    }

    let mut compressed = Vec::new();
    {
        let encoder = GzBuilder::new()
            .mtime(0)
            .write(&mut compressed, Compression::default());
        let mut builder = tar::Builder::new(encoder);
        append_tar_file(&mut builder, "plugin.json", &manifest_bytes, 0o644)?;
        append_tar_file(
            &mut builder,
            &candidate.manifest.program,
            candidate.program_bytes(),
            0o755,
        )?;
        for (rel, bytes) in candidate.bundled_files() {
            append_tar_file(&mut builder, rel, bytes, 0o644)?;
        }
        let encoder = builder.into_inner().map_err(PackageError::Io)?;
        encoder.finish().map_err(PackageError::Io)?;
    }

    if compressed.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(PackageError::ArchiveTooLarge {
            size: compressed.len() as u64,
            limit: MAX_ARCHIVE_BYTES,
        });
    }

    let archive_sha256 = digest(&compressed);
    let archive_bytes = compressed.len() as u64;

    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|_| PackageError::Io(io::Error::other("rng")))?;
    let suffix = format!("{:016x}", u64::from_le_bytes(nonce));
    let file_name = output
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| PackageError::InvalidArchive("invalid output filename".into()))?;
    let temp_path: PathBuf = output.with_file_name(format!(".{file_name}.{suffix}.part"));
    let write_res = (|| -> io::Result<()> {
        let mut f = fs::File::options()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        f.write_all(&compressed)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temp_path, output)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_res.map_err(PackageError::Io)?;

    let verified = validate_archive(output)?;
    Ok(ArchivePackage {
        candidate: verified,
        archive_bytes,
        archive_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{Host, registry};
    use flate2::write::GzEncoder;

    fn prog_name() -> &'static str {
        if cfg!(windows) { "tool.exe" } else { "tool" }
    }

    fn write_sample_folder(dir: &Path, include_program_sha: bool) -> (String, String) {
        let prog = prog_name();
        let prog_bytes = b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n";
        let dict_bytes = b"vrchat\tVRChat\n";
        let prog_sha = digest(prog_bytes);
        let dict_sha = digest(dict_bytes);
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(dir.join(prog), prog_bytes).unwrap();
        fs::write(dir.join("data/dict.tsv"), dict_bytes).unwrap();
        let mut manifest = serde_json::json!({
            "id": "org.example.archive_demo",
            "version": "1.0.0",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [
                {
                    "id": "prefix",
                    "name": "Prefix",
                    "description": "Adds a prefix",
                    "category": "transform",
                    "kind": "text.final",
                    "params": [{"key": "tag", "label": "Tag", "type": "string", "default": "[A] "}]
                },
                {
                    "id": "sink",
                    "name": "Archive Sink",
                    "category": "sink",
                    "kind": "text.sink"
                }
            ],
            "files": [
                {"path": "data/dict.tsv", "sha256": dict_sha}
            ]
        });
        if include_program_sha {
            manifest["program_sha256"] = serde_json::json!(prog_sha);
        }
        fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
        (prog_sha, dict_sha)
    }

    fn build_raw_archive(
        out: &Path,
        entries: impl FnOnce(&mut tar::Builder<GzEncoder<fs::File>>),
    ) {
        let file = fs::File::create(out).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = tar::Builder::new(enc);
        entries(&mut builder);
        let enc = builder.into_inner().unwrap();
        enc.finish().unwrap();
    }

    #[test]
    fn pack_validate_and_install_archive_round_trip_is_deterministic() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let (prog_sha, _) = write_sample_folder(src.path(), true);

        let a1 = out_dir.path().join("demo1.astarot-plugin");
        let a2 = out_dir.path().join("demo2.astarot-plugin");
        let pkg1 = pack_archive(src.path(), &a1).unwrap();
        let pkg2 = pack_archive(src.path(), &a2).unwrap();

        assert_eq!(pkg1.archive_sha256, pkg2.archive_sha256);
        assert_eq!(pkg1.archive_bytes, pkg2.archive_bytes);
        assert_eq!(pkg1.candidate.sha256, prog_sha);
        assert_eq!(
            pkg1.candidate.archive_sha256.as_deref(),
            Some(pkg1.archive_sha256.as_str())
        );
        assert_eq!(pkg1.candidate.manifest.nodes.len(), 2);
        assert_eq!(pkg1.candidate.manifest.files.len(), 1);

        let loaded = Candidate::validate_path(&a1).unwrap();
        assert_eq!(loaded, pkg1.candidate);
        let read_cand = Candidate::read(&a1).unwrap();
        assert_eq!(read_cand, loaded);

        // Installing from archive succeeds and passes permitted() even when program_sha256 was set.
        let root = store.path().join("plugins");
        let host = Host::default();
        let entry = registry::install(&root, &loaded, None, &host).unwrap().entry;
        assert!(entry.manifest.program_sha256.is_none());
        assert_eq!(registry::list(&root).unwrap(), [entry.clone()]);
        assert!(entry.permitted(&root).is_ok());

        // Packing into the source folder itself is refused.
        let inside = src.path().join("self.astarot-plugin");
        assert!(matches!(
            pack_archive(src.path(), &inside),
            Err(PackageError::InvalidArchive(_))
        ));
    }

    #[test]
    fn archive_validation_rejects_tampered_hashes_undeclared_files_links_and_traversal() {
        let src = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let (prog_sha, dict_sha) = write_sample_folder(src.path(), true);
        let prog = prog_name();
        let valid_manifest = fs::read(src.path().join("plugin.json")).unwrap();
        let prog_bytes = fs::read(src.path().join(prog)).unwrap();
        let dict_bytes = fs::read(src.path().join("data/dict.tsv")).unwrap();

        // 1. Wrong file extension rejected.
        let wrong_ext = out_dir.path().join("demo.tar.gz");
        fs::write(&wrong_ext, b"not an archive").unwrap();
        assert!(matches!(
            Candidate::validate_archive(&wrong_ext),
            Err(PackageError::InvalidArchive(_))
        ));
        assert!(matches!(
            Candidate::validate_path(&wrong_ext),
            Err(PackageError::InvalidArchive(_))
        ));

        // 2. program_sha256 mismatch rejected.
        let bad_prog_sha = out_dir.path().join("bad-prog-sha.astarot-plugin");
        let mut tampered_manifest: serde_json::Value =
            serde_json::from_slice(&valid_manifest).unwrap();
        tampered_manifest["program_sha256"] = serde_json::json!("0".repeat(64));
        let bad_m_bytes = tampered_manifest.to_string().into_bytes();
        build_raw_archive(&bad_prog_sha, |b| {
            append_tar_file(b, "plugin.json", &bad_m_bytes, 0o644).unwrap();
            append_tar_file(b, prog, &prog_bytes, 0o755).unwrap();
            append_tar_file(b, "data/dict.tsv", &dict_bytes, 0o644).unwrap();
        });
        assert!(matches!(
            Candidate::validate_archive(&bad_prog_sha),
            Err(PackageError::HashMismatch { ref path, ref actual, .. }) if path == prog && actual == &prog_sha
        ));

        // 3. Bundled file hash mismatch rejected.
        let bad_dict = out_dir.path().join("bad-dict.astarot-plugin");
        build_raw_archive(&bad_dict, |b| {
            append_tar_file(b, "plugin.json", &valid_manifest, 0o644).unwrap();
            append_tar_file(b, prog, &prog_bytes, 0o755).unwrap();
            append_tar_file(b, "data/dict.tsv", b"tampered\trow\n", 0o644).unwrap();
        });
        assert!(matches!(
            Candidate::validate_archive(&bad_dict),
            Err(PackageError::HashMismatch { ref path, ref expected, .. }) if path == "data/dict.tsv" && expected == &dict_sha
        ));

        // 4. Undeclared file rejected.
        let extra = out_dir.path().join("extra.astarot-plugin");
        build_raw_archive(&extra, |b| {
            append_tar_file(b, "plugin.json", &valid_manifest, 0o644).unwrap();
            append_tar_file(b, prog, &prog_bytes, 0o755).unwrap();
            append_tar_file(b, "data/dict.tsv", &dict_bytes, 0o644).unwrap();
            append_tar_file(b, "sneaky.txt", b"extra", 0o644).unwrap();
        });
        assert!(matches!(
            Candidate::validate_archive(&extra),
            Err(PackageError::UndeclaredFile(ref p)) if p == "sneaky.txt"
        ));

        // 5. Empty undeclared directory rejected, while ancestor directory of declared file is allowed.
        let with_ancestor = out_dir.path().join("ancestor.astarot-plugin");
        build_raw_archive(&with_ancestor, |b| {
            let mut dir_hdr = tar::Header::new_gnu();
            dir_hdr.set_entry_type(tar::EntryType::Directory);
            dir_hdr.set_size(0);
            dir_hdr.set_mode(0o755);
            dir_hdr.set_cksum();
            b.append_data(&mut dir_hdr, "./data/", &[][..]).unwrap();
            append_tar_file(b, "./plugin.json", &valid_manifest, 0o644).unwrap();
            append_tar_file(b, &format!("./{prog}"), &prog_bytes, 0o755).unwrap();
            append_tar_file(b, "./data/dict.tsv", &dict_bytes, 0o644).unwrap();
        });
        assert!(Candidate::validate_archive(&with_ancestor).is_ok());

        let empty_dir = out_dir.path().join("empty-dir.astarot-plugin");
        build_raw_archive(&empty_dir, |b| {
            let mut dir_hdr = tar::Header::new_gnu();
            dir_hdr.set_entry_type(tar::EntryType::Directory);
            dir_hdr.set_size(0);
            dir_hdr.set_mode(0o755);
            dir_hdr.set_cksum();
            b.append_data(&mut dir_hdr, "unused_dir/", &[][..]).unwrap();
            append_tar_file(b, "plugin.json", &valid_manifest, 0o644).unwrap();
            append_tar_file(b, prog, &prog_bytes, 0o755).unwrap();
            append_tar_file(b, "data/dict.tsv", &dict_bytes, 0o644).unwrap();
        });
        assert!(matches!(
            Candidate::validate_archive(&empty_dir),
            Err(PackageError::UndeclaredFile(ref p)) if p == "unused_dir"
        ));

        // 6. Symlink entry rejected.
        let symlink = out_dir.path().join("symlink.astarot-plugin");
        build_raw_archive(&symlink, |b| {
            append_tar_file(b, "plugin.json", &valid_manifest, 0o644).unwrap();
            append_tar_file(b, prog, &prog_bytes, 0o755).unwrap();
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Symlink);
            link.set_size(0);
            link.set_cksum();
            b.append_link(&mut link, "data/dict.tsv", "/etc/passwd").unwrap();
        });
        assert!(matches!(
            Candidate::validate_archive(&symlink),
            Err(PackageError::SymlinkOrSpecial(_))
        ));

        // 7. Path traversal & case-insensitive duplicate rejected.
        let dup = out_dir.path().join("dup.astarot-plugin");
        build_raw_archive(&dup, |b| {
            append_tar_file(b, "plugin.json", &valid_manifest, 0o644).unwrap();
            append_tar_file(b, "PLUGIN.JSON", &valid_manifest, 0o644).unwrap();
            append_tar_file(b, prog, &prog_bytes, 0o755).unwrap();
            append_tar_file(b, "data/dict.tsv", &dict_bytes, 0o644).unwrap();
        });
        assert!(matches!(
            Candidate::validate_archive(&dup),
            Err(PackageError::InvalidArchive(ref msg)) if msg.contains("duplicate")
        ));

        assert!(matches!(
            normalize_archive_path("../escape", false),
            Err(PackageError::InvalidArchive(_))
        ));
        assert!(matches!(
            normalize_archive_path("/etc/passwd", false),
            Err(PackageError::InvalidArchive(_))
        ));
        assert!(matches!(
            normalize_archive_path("data\\dict.tsv", false),
            Err(PackageError::InvalidArchive(_))
        ));
        assert!(matches!(
            normalize_archive_path("data/CON.txt", false),
            Err(PackageError::InvalidArchive(_))
        ));

        // 8. Trailing garbage after gzip stream rejected.
        let good = out_dir.path().join("good.astarot-plugin");
        pack_archive(src.path(), &good).unwrap();
        let mut bytes = fs::read(&good).unwrap();
        bytes.extend_from_slice(b"trailing");
        let trailing = out_dir.path().join("trailing.astarot-plugin");
        fs::write(&trailing, bytes).unwrap();
        assert!(matches!(
            Candidate::validate_archive(&trailing),
            Err(PackageError::InvalidArchive(ref msg)) if msg.contains("trailing")
        ));
    }

    #[test]
    fn archive_validation_blocks_gzip_bomb_and_entry_count_bomb() {
        let out_dir = tempfile::tempdir().unwrap();

        // 1. Gzip bomb: highly compressible zero stream exceeding MAX_UNCOMPRESSED_ARCHIVE_BYTES.
        let bomb = out_dir.path().join("bomb.astarot-plugin");
        {
            let file = fs::File::create(&bomb).unwrap();
            let mut enc = GzEncoder::new(file, Compression::best());
            let chunk = vec![0u8; 1 << 20];
            for _ in 0..36 {
                enc.write_all(&chunk).unwrap();
            }
            enc.finish().unwrap();
        }
        assert!(
            fs::metadata(&bomb).unwrap().len() < 128 * 1024,
            "compressed bomb should be tiny on disk"
        );
        assert!(matches!(
            Candidate::validate_archive(&bomb),
            Err(PackageError::ArchiveTooLarge { .. })
        ));

        // 2. Entry count bomb: more than MAX_ARCHIVE_ENTRIES tiny files.
        let many = out_dir.path().join("many.astarot-plugin");
        build_raw_archive(&many, |b| {
            for i in 0..=MAX_ARCHIVE_ENTRIES {
                append_tar_file(b, &format!("f{i}.txt"), b"x", 0o644).unwrap();
            }
        });
        assert!(matches!(
            Candidate::validate_archive(&many),
            Err(PackageError::InvalidArchive(ref msg)) if msg.contains("maximum")
        ));
    }
}
