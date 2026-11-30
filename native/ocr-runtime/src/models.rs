//! The PP-OCR files the user downloaded through the consented catalog, and the
//! recogniser's character list.
//!
//! Layout (owned by the download manager): `<root>/<catalog id>/<revision>/<file>`, the
//! root being `downloaded_models` next to `config.json`. Only catalog entries are
//! resolved, and only after their size and SHA-256 match the catalog. Nothing here
//! downloads anything.
//!
//! The entries are the `ocr` entries of the model catalog (`native/model-catalog`), the table the
//! download manager offers them from (#1349): chat reading keeps no copy of their pins.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use astarot_model_catalog::{Artifact, Model, OCR_TARGET};

use crate::error::{Error, Result};
use crate::languages::{OcrModelSpec, BASE_MODEL_ID};

pub use astarot_model_catalog::{DETECTOR_FILE_NAME, DETECTOR_MODEL_ID};

/// The chat-reading entries of the model catalog (`target == "ocr"`), in its order.
pub fn catalog() -> impl Iterator<Item = &'static Model> {
    astarot_model_catalog::of_target(OCR_TARGET)
}

pub fn catalog_entry(model_id: &str) -> Option<&'static Model> {
    catalog().find(|entry| entry.id == model_id)
}

fn artifact_path(root: &Path, entry: &Model, artifact: &Artifact) -> PathBuf {
    root.join(entry.id).join(entry.revision).join(artifact.filename)
}

/// Every file of the download is present with the catalog size (no hashing).
pub fn is_installed(root: &Path, model_id: &str) -> bool {
    let Some(entry) = catalog_entry(model_id) else { return false };
    entry.artifacts.iter().all(|artifact| {
        let path = artifact_path(root, entry, artifact);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta.file_type().is_file() && meta.len() == artifact.size,
            Err(_) => false,
        }
    })
}

pub fn missing_models(root: &Path, spec: &OcrModelSpec) -> Vec<String> {
    spec.model_ids().into_iter().filter(|id| !is_installed(root, id)).map(str::to_string).collect()
}

/// (path, size, mtime) → SHA-256 already verified in this process. Hashing ~31 MB takes
/// tens of milliseconds: cheap at start-up, pointless on every language switch.
type VerifiedFiles = Mutex<HashMap<(PathBuf, u64, i128), &'static str>>;

fn verified() -> &'static VerifiedFiles {
    static VERIFIED: std::sync::OnceLock<VerifiedFiles> = std::sync::OnceLock::new();
    VERIFIED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn mtime_ns(meta: &std::fs::Metadata) -> i128 {
    meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as i128).unwrap_or(-1)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn verify(path: &Path, artifact: &Artifact) -> Result<()> {
    let meta = std::fs::metadata(path)?;
    let key = (path.to_path_buf(), meta.len(), mtime_ns(&meta));
    if verified().lock().map(|cache| cache.get(&key) == Some(&artifact.sha256)).unwrap_or(false) {
        return Ok(());
    }
    if meta.len() != artifact.size {
        return Err(Error::ModelsInvalid(format!("size mismatch: {}", file_name(path))));
    }
    let mut hasher = Sha256::new();
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if digest != artifact.sha256 {
        return Err(Error::ModelsInvalid(format!("hash mismatch: {}", file_name(path))));
    }
    if let Ok(mut cache) = verified().lock() {
        cache.insert(key, artifact.sha256);
    }
    Ok(())
}

/// The verified path of one file of a download (`resolveArtifact`).
pub fn resolve_artifact(root: &Path, model_id: &str, role: &str) -> Result<PathBuf> {
    let missing = || Error::ModelsMissing(vec![model_id.to_string()]);
    let entry = catalog_entry(model_id).ok_or_else(missing)?;
    if !is_installed(root, model_id) {
        return Err(missing());
    }
    let artifact = entry.artifacts.iter().find(|artifact| artifact.role == role).ok_or_else(missing)?;
    let path = artifact_path(root, entry, artifact);
    verify(&path, artifact)?;
    Ok(path)
}

/// Verified files for one language's models.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelFiles {
    pub det: PathBuf,
    pub rec: PathBuf,
    pub dict: PathBuf,
}

/// `resolveModelFiles`: every file of every download `spec` needs, verified.
pub fn resolve_model_files(root: Option<&Path>, spec: &OcrModelSpec) -> Result<ModelFiles> {
    let Some(root) = root else {
        return Err(Error::ModelsMissing(spec.model_ids().into_iter().map(str::to_string).collect()));
    };
    let missing = missing_models(root, spec);
    if !missing.is_empty() {
        return Err(Error::ModelsMissing(missing));
    }
    let (mut det, mut rec, mut dict) = (None, None, None);
    for model_id in spec.model_ids() {
        let entry = catalog_entry(model_id).ok_or_else(|| Error::ModelsMissing(vec![model_id.to_string()]))?;
        for artifact in entry.artifacts {
            let path = artifact_path(root, entry, artifact);
            verify(&path, artifact)?;
            if model_id == BASE_MODEL_ID && artifact.role == "det" {
                det = Some(path.clone());
            }
            if model_id == spec.rec_model_id {
                match artifact.role {
                    "rec" => rec = Some(path.clone()),
                    "dict" => dict = Some(path.clone()),
                    _ => {}
                }
            }
        }
    }
    match (det, rec, dict) {
        (Some(det), Some(rec), Some(dict)) => Ok(ModelFiles { det, rec, dict }),
        _ => Err(Error::ModelsMissing(spec.model_ids().into_iter().map(str::to_string).collect())),
    }
}

/// `PostProcess.character_dict` of a PaddleOCR `inference.yml`, read the way
/// `yaml.safe_load` and `str()` read the pinned files: one character per list item,
/// plain or single-quoted. Anything else is refused rather than guessed.
pub fn characters(dict_yml: &Path) -> Result<Vec<String>> {
    let name = file_name(dict_yml);
    let text = std::fs::read_to_string(dict_yml)?;
    let invalid = |detail: &str| Error::ModelsInvalid(format!("{detail} in {name}"));
    let mut in_post = false;
    let mut in_dict = false;
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.starts_with(' ') && !line.is_empty() {
            if in_dict {
                break;
            }
            in_post = line.trim_end() == "PostProcess:";
            continue;
        }
        if !in_post {
            continue;
        }
        if !in_dict {
            in_dict = line.trim_end() == "  character_dict:";
            continue;
        }
        let Some(item) = line.strip_prefix("  - ") else {
            break;
        };
        out.push(yaml_scalar(item).ok_or_else(|| invalid("unsupported character entry"))?);
    }
    if out.is_empty() {
        return Err(invalid("no character_dict"));
    }
    Ok(out)
}

fn yaml_scalar(item: &str) -> Option<String> {
    if let Some(inner) = item.strip_prefix('\'') {
        let inner = inner.strip_suffix('\'')?;
        if inner.contains('\n') || inner.contains('\r') {
            return None;
        }
        return Some(inner.replace("''", "'"));
    }
    if item.starts_with('"') {
        return None;
    }
    let mut chars = item.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        // Multi-character plain scalars could resolve to numbers, booleans or dates.
        return None;
    }
    Some(if c == '~' { "None".to_string() } else { c.to_string() })
}
