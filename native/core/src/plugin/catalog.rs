//! User-added external plugin catalogs (stage 6b) and shared snapshot-bound consent download
//! manager.
//!
//! Safety invariants enforced in this module:
//! - Adding, listing, or removing external catalog URLs performs zero network I/O.
//! - Refreshing a catalog downloads only bounded metadata JSON (at most [`MAX_CATALOG_BYTES`]) and
//!   never fetches any plugin archive.
//! - Every package URL and catalog URL must satisfy strict public HTTPS + SSRF blocking
//!   (`https`, port 443, no user info/fragments/control characters, non-local host, public IP).
//! - Downloading any plugin archive requires a [`PluginDownloadRequest`] carrying explicit
//!   `consent: true`, every required risk acknowledgement, every declared license restriction,
//!   an exact match to the cached [`PluginOffer::offer_digest`], and (when updating) the exact
//!   currently installed copy SHA-256. Any failure refuses the request with zero network traffic
//!   and zero disk writes.
//! - Downloaded archives are validated in two stages: archive size and SHA-256 against the catalog
//!   offer, followed by Stage 6a's in-memory [`Candidate::validate_archive_bytes`] and a complete
//!   cross-check between the embedded `plugin.json` and the consented offer (TOCTOU defense).

use super::{
    Candidate, DeclaredFile, DeclaredNode, Entry, Installation, MAX_ARCHIVE_BYTES, PackageError,
    registry,
};
use astarot_ops::downloads::transport::{
    Cancel, PLUGIN_CATALOG_USER_AGENT, open_public_ssrf_safe, validate_public_https_url,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

/// Maximum metadata JSON size accepted for a catalog document (1 MiB).
pub const MAX_CATALOG_BYTES: u64 = 1 << 20;
/// Maximum number of saved external catalogs per user state directory.
pub const MAX_EXTERNAL_CATALOGS: usize = 32;
/// Maximum number of plugin entries accepted in a single catalog document.
pub const MAX_CATALOG_ENTRIES: usize = 256;
/// Timeout for metadata JSON fetches.
pub const METADATA_TIMEOUT: Duration = Duration::from_secs(20);
/// Timeout for plugin archive reads.
pub const ARCHIVE_TIMEOUT: Duration = Duration::from_secs(60);

const EXTERNAL_CATALOGS_FILE: &str = "external_catalogs.json";
const STAGING_DIR: &str = ".staging";
const STAGING_OWNER_MARKER: &str = ".astarot-plugin-staging";

/// Risk acknowledgement identifiers enforced by the core on every plugin download request.
pub const RISK_PLUGIN_DATA: &str = "plugin_data";
pub const RISK_PLUGIN_RIGHTS: &str = "plugin_rights";
pub const RISK_PLUGIN_BOTH_SIDES: &str = "plugin_both_sides";
pub const RISK_PLUGIN_ONCE: &str = "plugin_once";
pub const RISK_DOWNLOAD_CONSENT: &str = "plugin_download_consent";
pub const RISK_UNREVIEWED_EXTERNAL_CATALOG: &str = "unreviewed_external_catalog";

const SUPPORTED_CAPABILITIES: [&str; 2] = ["text.final", "text.sink"];

/// Where a plugin offer came from.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum OfferSourceKind {
    ExternalCatalog,
    OfficialRegistry,
}

/// One user-added static HTTPS external catalog saved under `state_dir/plugins/external_catalogs.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExternalCatalogSource {
    pub id: String,
    pub name: String,
    pub url: String,
}

/// Persisted list of user-added external catalogs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ExternalCatalogFile {
    #[serde(default = "default_catalog_file_version")]
    version: u32,
    #[serde(default)]
    catalogs: Vec<ExternalCatalogSource>,
}

const fn default_catalog_file_version() -> u32 {
    1
}

/// Raw static catalog JSON schema (`schema_version: 1`) shared by external catalogs (stage 6b)
/// and the official plugin registry (stage 6c).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogDocument {
    pub schema_version: u32,
    pub catalog_name: String,
    #[serde(default)]
    pub generated_at: String,
    #[serde(default)]
    pub seq: Option<u64>,
    #[serde(default)]
    pub expires_at: Option<String>,
    pub plugins: Vec<CatalogPluginEntry>,
}

/// One plugin version entry inside a [`CatalogDocument`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogPluginEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub repository: String,
    pub license: String,
    #[serde(default)]
    pub license_url: String,
    #[serde(default)]
    pub restrictions: Vec<String>,
    pub protocol: u32,
    pub kind: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub official: bool,
    pub nodes: Vec<CatalogNodeSpec>,
    pub packages: Vec<CatalogPackageSpec>,
}

/// Node declaration summary listed in a catalog entry and cross-checked against `plugin.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogNodeSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub kind: String,
}

/// Platform-specific `.astarot-plugin` package entry inside a [`CatalogPluginEntry`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogPackageSpec {
    pub os: String,
    pub arch: String,
    pub url: String,
    pub archive_sha256: String,
    pub archive_bytes: u64,
    pub unpacked_bytes: u64,
    pub program: String,
    pub program_sha256: String,
    #[serde(default)]
    pub files: Vec<DeclaredFile>,
}

/// Normalized, snapshot-bound offer presented to the user in the consent screen.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginOffer {
    pub source_kind: OfferSourceKind,
    pub catalog_id: String,
    pub catalog_name: String,
    pub catalog_url: String,
    pub catalog_host: String,
    pub package_host: String,
    pub different_package_host: bool,
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub publisher: String,
    pub repository: String,
    pub license: String,
    pub license_url: String,
    pub restrictions: Vec<String>,
    pub protocol: u32,
    pub kind: String,
    pub capabilities: Vec<String>,
    pub official: bool,
    pub nodes: Vec<CatalogNodeSpec>,
    pub os: String,
    pub arch: String,
    pub url: String,
    pub archive_sha256: String,
    pub archive_bytes: u64,
    pub unpacked_bytes: u64,
    pub program: String,
    pub program_sha256: String,
    pub files: Vec<DeclaredFile>,
    pub supported_for_current_platform: bool,
    pub unsupported_capabilities: Vec<String>,
    pub offer_digest: String,
}

impl PluginOffer {
    /// Whether this offer can be downloaded and installed on this ASTAROT build.
    pub fn is_installable(&self) -> bool {
        self.supported_for_current_platform
            && self.protocol == 2
            && self.unsupported_capabilities.is_empty()
    }

    /// Required `acknowledged_risks` identifiers for consenting to this offer.
    pub fn required_risks(&self) -> Vec<&'static str> {
        let mut risks = vec![
            RISK_PLUGIN_DATA,
            RISK_PLUGIN_RIGHTS,
            RISK_PLUGIN_BOTH_SIDES,
            RISK_PLUGIN_ONCE,
            RISK_DOWNLOAD_CONSENT,
        ];
        if self.source_kind == OfferSourceKind::ExternalCatalog {
            risks.push(RISK_UNREVIEWED_EXTERNAL_CATALOG);
        }
        risks
    }
}

/// Result of refreshing a catalog's metadata JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSnapshot {
    pub source_kind: OfferSourceKind,
    pub catalog_id: String,
    pub catalog_name: String,
    pub catalog_url: String,
    pub catalog_host: String,
    pub generated_at: String,
    pub seq: Option<u64>,
    pub expires_at: Option<String>,
    pub offers: Vec<PluginOffer>,
}

/// Strict consent-bound download request enforced by the core before any package byte is fetched.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginDownloadRequest {
    pub source_kind: OfferSourceKind,
    pub catalog_id: String,
    pub plugin_id: String,
    pub version: String,
    pub offer_digest: String,
    /// Must match the installed copy's `sha256` when updating an already-registered plugin, and
    /// must be `None` when installing a plugin ID that is not yet registered.
    pub replace_installation_sha256: Option<String>,
    pub consent: bool,
    pub acknowledged_risks: Vec<String>,
    pub acknowledged_restrictions: Vec<String>,
}

impl PluginDownloadRequest {
    /// Builds a fully-consented request for `offer` after the user ticked every required checkbox
    /// in the desktop consent modal.
    pub fn from_approved_offer(offer: &PluginOffer, replace: Option<&Entry>) -> Self {
        Self {
            source_kind: offer.source_kind,
            catalog_id: offer.catalog_id.clone(),
            plugin_id: offer.plugin_id.clone(),
            version: offer.version.clone(),
            offer_digest: offer.offer_digest.clone(),
            replace_installation_sha256: replace.map(|e| e.sha256.clone()),
            consent: true,
            acknowledged_risks: offer
                .required_risks()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            acknowledged_restrictions: offer.restrictions.clone(),
        }
    }
}

/// Structured error for catalog management and consent-gated plugin downloads.
#[derive(Debug)]
pub enum PluginCatalogError {
    InvalidUrl,
    DuplicateCatalog,
    CatalogNotFound,
    InvalidCatalog(String),
    RequestInvalid(String),
    ConsentRequired(&'static str),
    RestrictionUnacknowledged(String),
    CatalogChanged,
    VersionRevoked,
    UnsupportedCapability(String),
    ReplaceMismatch,
    DownloadBusy,
    Cancelled,
    Network(String),
    SizeExceeded,
    ArchiveHashMismatch,
    CatalogMismatch(String),
    Package(PackageError),
    Io(io::Error),
}

impl PluginCatalogError {
    /// Stable diagnostic code aligned with plugin catalog and model download conventions.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidUrl => "download_url_rejected",
            Self::DuplicateCatalog => "plugin_catalog_duplicate",
            Self::CatalogNotFound => "plugin_catalog_not_found",
            Self::InvalidCatalog(_) => "plugin_catalog_invalid",
            Self::RequestInvalid(_) => "plugin_download_request_invalid",
            Self::ConsentRequired(_) => "plugin_consent_required",
            Self::RestrictionUnacknowledged(_) => "plugin_restriction_unacknowledged",
            Self::CatalogChanged => "plugin_catalog_changed",
            Self::VersionRevoked => "plugin_version_revoked",
            Self::UnsupportedCapability(_) => "plugin_unsupported_capability",
            Self::ReplaceMismatch => "plugin_replace_mismatch",
            Self::DownloadBusy => astarot_error_codes::UiErrorCode::DownloadBusy.as_str(),
            Self::Cancelled => "download_cancelled",
            Self::Network(_) => astarot_error_codes::UiErrorCode::DownloadFailed.as_str(),
            Self::SizeExceeded => "plugin_archive_too_large",
            Self::ArchiveHashMismatch => "plugin_archive_hash_mismatch",
            Self::CatalogMismatch(_) => "plugin_catalog_mismatch",
            Self::Package(_) => "plugin_package_invalid",
            Self::Io(_) => "plugin_io_error",
        }
    }
}

impl fmt::Display for PluginCatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl => f.write_str("URL must be a public HTTPS address on port 443"),
            Self::DuplicateCatalog => f.write_str("catalog URL is already saved"),
            Self::CatalogNotFound => f.write_str("catalog was not found"),
            Self::InvalidCatalog(msg) => write!(f, "invalid catalog: {msg}"),
            Self::RequestInvalid(msg) => write!(f, "invalid download request: {msg}"),
            Self::ConsentRequired(missing) => write!(f, "missing required consent: {missing}"),
            Self::RestrictionUnacknowledged(tag) => {
                write!(f, "license restriction not acknowledged: {tag}")
            }
            Self::CatalogChanged => {
                f.write_str("catalog snapshot changed since consent was shown")
            }
            Self::VersionRevoked => f.write_str("this plugin version is revoked or yanked"),
            Self::UnsupportedCapability(cap) => {
                write!(f, "unsupported plugin capability or target: {cap}")
            }
            Self::ReplaceMismatch => {
                f.write_str("installed plugin state changed; re-consent is required")
            }
            Self::DownloadBusy => f.write_str("another download for this plugin is in progress"),
            Self::Cancelled => f.write_str("download was cancelled"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::SizeExceeded => f.write_str("downloaded archive exceeded declared or maximum size"),
            Self::ArchiveHashMismatch => f.write_str("downloaded archive SHA-256 did not match"),
            Self::CatalogMismatch(msg) => {
                write!(f, "downloaded archive does not match catalog metadata: {msg}")
            }
            Self::Package(err) => write!(f, "package validation failed: {err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for PluginCatalogError {}

/// Transport abstraction for bounded HTTPS fetching with SSRF blocking and cancellation.
pub trait PluginFetcher: Send + Sync {
    fn fetch_bytes(
        &self,
        url: &str,
        max_bytes: u64,
        timeout: Duration,
        allowed_hosts: Option<&[&str]>,
        cancel: &Cancel,
    ) -> Result<Vec<u8>, PluginCatalogError>;
}

/// Production SSRF-safe public HTTPS fetcher backed by [`open_public_ssrf_safe`].
#[derive(Debug, Default, Clone, Copy)]
pub struct PublicSsrfSafeFetcher;

impl PluginFetcher for PublicSsrfSafeFetcher {
    fn fetch_bytes(
        &self,
        url: &str,
        max_bytes: u64,
        timeout: Duration,
        allowed_hosts: Option<&[&str]>,
        cancel: &Cancel,
    ) -> Result<Vec<u8>, PluginCatalogError> {
        if cancel.is_cancelled() {
            return Err(PluginCatalogError::Cancelled);
        }
        let mut resp = open_public_ssrf_safe(
            url,
            timeout,
            allowed_hosts,
            cancel,
            PLUGIN_CATALOG_USER_AGENT,
        )
        .map_err(|err| match err {
            astarot_ops::downloads::Error::Code("download_url_rejected") => {
                PluginCatalogError::InvalidUrl
            }
            astarot_ops::downloads::Error::Io(e)
                if e.kind() == io::ErrorKind::ConnectionAborted || cancel.is_cancelled() =>
            {
                PluginCatalogError::Cancelled
            }
            other => PluginCatalogError::Network(format!("{other:?}")),
        })?;
        if let Some(len) = resp.length()
            && len > max_bytes
        {
            return Err(PluginCatalogError::SizeExceeded);
        }
        let mut out = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            if cancel.is_cancelled() {
                return Err(PluginCatalogError::Cancelled);
            }
            let n = resp.read(&mut buf).map_err(|e| {
                if e.kind() == io::ErrorKind::ConnectionAborted || cancel.is_cancelled() {
                    PluginCatalogError::Cancelled
                } else {
                    PluginCatalogError::Network(e.to_string())
                }
            })?;
            if n == 0 {
                break;
            }
            if (out.len() as u64).saturating_add(n as u64) > max_bytes {
                return Err(PluginCatalogError::SizeExceeded);
            }
            out.extend_from_slice(&buf[..n]);
        }
        Ok(out)
    }
}

/// Per-`Core` runtime state holding the latest verified catalog snapshots and active download leases.
#[derive(Default)]
pub(crate) struct CatalogRuntime {
    snapshots: HashMap<(OfferSourceKind, String), CatalogSnapshot>,
    active_downloads: HashSet<String>,
}

impl CatalogRuntime {
    pub(crate) fn store_snapshot(&mut self, snapshot: CatalogSnapshot) {
        self.snapshots
            .insert((snapshot.source_kind, snapshot.catalog_id.clone()), snapshot);
    }

    pub(crate) fn snapshot(
        &self,
        source_kind: OfferSourceKind,
        catalog_id: &str,
    ) -> Option<CatalogSnapshot> {
        self.snapshots
            .get(&(source_kind, catalog_id.to_owned()))
            .cloned()
    }

    pub(crate) fn remove_snapshot(&mut self, source_kind: OfferSourceKind, catalog_id: &str) {
        self.snapshots
            .remove(&(source_kind, catalog_id.to_owned()));
    }

    pub(crate) fn try_acquire_download(&mut self, plugin_id: &str) -> bool {
        self.active_downloads.insert(plugin_id.to_owned())
    }

    pub(crate) fn release_download(&mut self, plugin_id: &str) {
        self.active_downloads.remove(plugin_id);
    }
}

/// Validates a 64-character lowercase hex SHA-256 string.
pub(crate) fn is_valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn external_catalogs_path(root: &Path) -> PathBuf {
    root.join(EXTERNAL_CATALOGS_FILE)
}

/// Lists saved external catalog URLs from disk. Performs zero network I/O.
pub(crate) fn list_external_catalogs(root: &Path) -> io::Result<Vec<ExternalCatalogSource>> {
    let path = external_catalogs_path(root);
    let raw = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let parsed: ExternalCatalogFile = serde_json::from_str(&raw)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    Ok(parsed.catalogs)
}

fn save_external_catalogs(root: &Path, catalogs: &[ExternalCatalogSource]) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let doc = ExternalCatalogFile {
        version: 1,
        catalogs: catalogs.to_vec(),
    };
    let encoded = serde_json::to_vec_pretty(&doc)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let path = external_catalogs_path(root);
    let tmp = root.join(format!(".external_catalogs.{}.tmp", Uuid::new_v4()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&encoded)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e
    })
}

/// Adds and persists an external catalog URL after strict HTTPS + SSRF validation.
/// Performs zero network I/O.
pub(crate) fn add_external_catalog(
    root: &Path,
    name: &str,
    url: &str,
) -> Result<ExternalCatalogSource, PluginCatalogError> {
    let trimmed_url = url.trim();
    let host = validate_public_https_url(trimmed_url).map_err(|_| PluginCatalogError::InvalidUrl)?;
    let mut existing = list_external_catalogs(root).map_err(PluginCatalogError::Io)?;
    if existing.len() >= MAX_EXTERNAL_CATALOGS {
        return Err(PluginCatalogError::InvalidCatalog(format!(
            "cannot save more than {MAX_EXTERNAL_CATALOGS} external catalogs"
        )));
    }
    if existing.iter().any(|c| c.url == trimmed_url) {
        return Err(PluginCatalogError::DuplicateCatalog);
    }
    let clean_name = name.trim();
    let display_name = if clean_name.is_empty() {
        host
    } else {
        clean_name.chars().take(80).collect()
    };
    let source = ExternalCatalogSource {
        id: format!("ext-{}", Uuid::new_v4().simple()),
        name: display_name,
        url: trimmed_url.to_owned(),
    };
    existing.push(source.clone());
    save_external_catalogs(root, &existing).map_err(PluginCatalogError::Io)?;
    Ok(source)
}

/// Removes a saved external catalog by ID. Performs zero network I/O.
pub(crate) fn remove_external_catalog(root: &Path, catalog_id: &str) -> io::Result<bool> {
    let mut existing = list_external_catalogs(root)?;
    let before = existing.len();
    existing.retain(|c| c.id != catalog_id);
    if existing.len() == before {
        return Ok(false);
    }
    save_external_catalogs(root, &existing)?;
    Ok(true)
}

fn canonical_capabilities(entry: &CatalogPluginEntry) -> Vec<String> {
    let mut caps: BTreeSet<String> = if entry.capabilities.is_empty() {
        entry.nodes.iter().map(|n| n.kind.clone()).collect()
    } else {
        entry.capabilities.iter().cloned().collect()
    };
    if caps.is_empty() {
        caps.insert(entry.kind.clone());
    }
    caps.into_iter().collect()
}

fn manifest_capabilities(nodes: &[DeclaredNode], fallback_kind: &str) -> Vec<String> {
    let mut caps: BTreeSet<String> = nodes.iter().map(|n| n.kind.clone()).collect();
    if caps.is_empty() {
        caps.insert(fallback_kind.to_owned());
    }
    caps.into_iter().collect()
}

#[derive(Serialize)]
struct CanonicalOffer<'a> {
    source_kind: OfferSourceKind,
    catalog_id: &'a str,
    catalog_host: &'a str,
    package_host: &'a str,
    plugin_id: &'a str,
    version: &'a str,
    license: &'a str,
    restrictions: &'a [String],
    protocol: u32,
    kind: &'a str,
    capabilities: &'a [String],
    official: bool,
    nodes: &'a [CatalogNodeSpec],
    os: &'a str,
    arch: &'a str,
    url: &'a str,
    archive_sha256: &'a str,
    archive_bytes: u64,
    unpacked_bytes: u64,
    program: &'a str,
    program_sha256: &'a str,
    files: &'a [DeclaredFile],
}

fn compute_offer_digest(offer: &PluginOffer) -> String {
    let canonical = CanonicalOffer {
        source_kind: offer.source_kind,
        catalog_id: &offer.catalog_id,
        catalog_host: &offer.catalog_host,
        package_host: &offer.package_host,
        plugin_id: &offer.plugin_id,
        version: &offer.version,
        license: &offer.license,
        restrictions: &offer.restrictions,
        protocol: offer.protocol,
        kind: &offer.kind,
        capabilities: &offer.capabilities,
        official: offer.official,
        nodes: &offer.nodes,
        os: &offer.os,
        arch: &offer.arch,
        url: &offer.url,
        archive_sha256: &offer.archive_sha256,
        archive_bytes: offer.archive_bytes,
        unpacked_bytes: offer.unpacked_bytes,
        program: &offer.program,
        program_sha256: &offer.program_sha256,
        files: &offer.files,
    };
    let encoded = serde_json::to_vec(&canonical).expect("canonical offer serializes");
    sha256_hex(&encoded)
}

/// Parses and validates a static catalog JSON document and turns it into snapshot-bound
/// [`PluginOffer`] entries targeting `(target_os, target_arch)`.
pub(crate) fn parse_catalog_snapshot(
    source_kind: OfferSourceKind,
    catalog_id: &str,
    catalog_url: &str,
    raw_json: &[u8],
    target_os: &str,
    target_arch: &str,
) -> Result<CatalogSnapshot, PluginCatalogError> {
    if raw_json.len() as u64 > MAX_CATALOG_BYTES {
        return Err(PluginCatalogError::SizeExceeded);
    }
    let catalog_host =
        validate_public_https_url(catalog_url).map_err(|_| PluginCatalogError::InvalidUrl)?;
    let doc: CatalogDocument = serde_json::from_slice(raw_json)
        .map_err(|e| PluginCatalogError::InvalidCatalog(format!("malformed JSON: {e}")))?;
    if doc.schema_version != 1 {
        return Err(PluginCatalogError::InvalidCatalog(format!(
            "unsupported catalog schema_version {}",
            doc.schema_version
        )));
    }
    if doc.catalog_name.trim().is_empty() {
        return Err(PluginCatalogError::InvalidCatalog(
            "catalog_name must not be empty".into(),
        ));
    }
    if doc.plugins.len() > MAX_CATALOG_ENTRIES {
        return Err(PluginCatalogError::InvalidCatalog(format!(
            "catalog exceeds maximum of {MAX_CATALOG_ENTRIES} plugin entries"
        )));
    }

    let mut seen_versions: BTreeSet<(String, String)> = BTreeSet::new();
    let mut offers = Vec::new();
    for entry in doc.plugins {
        if entry.id.trim().is_empty()
            || entry.version.trim().is_empty()
            || entry.license.trim().is_empty()
            || entry.nodes.is_empty()
            || entry.packages.is_empty()
        {
            return Err(PluginCatalogError::InvalidCatalog(format!(
                "incomplete plugin entry '{}'",
                entry.id
            )));
        }
        if !seen_versions.insert((entry.id.clone(), entry.version.clone())) {
            return Err(PluginCatalogError::InvalidCatalog(format!(
                "duplicate plugin version '{}@{}'",
                entry.id, entry.version
            )));
        }
        if !entry.repository.is_empty() && validate_public_https_url(&entry.repository).is_err() {
            return Err(PluginCatalogError::InvalidCatalog(format!(
                "invalid repository URL for '{}'",
                entry.id
            )));
        }
        if !entry.license_url.is_empty() && validate_public_https_url(&entry.license_url).is_err() {
            return Err(PluginCatalogError::InvalidCatalog(format!(
                "invalid license URL for '{}'",
                entry.id
            )));
        }

        // Validate every declared package URL and hash upfront even for other platforms.
        let mut matching_pkg: Option<(CatalogPackageSpec, String)> = None;
        let mut fallback_pkg: Option<(CatalogPackageSpec, String)> = None;
        for pkg in entry.packages.clone() {
            let pkg_host = validate_public_https_url(&pkg.url).map_err(|_| {
                PluginCatalogError::InvalidCatalog(format!(
                    "rejected package URL for '{}@{}'",
                    entry.id, entry.version
                ))
            })?;
            if pkg.archive_bytes == 0 || pkg.archive_bytes > MAX_ARCHIVE_BYTES {
                return Err(PluginCatalogError::InvalidCatalog(format!(
                    "invalid archive_bytes for '{}@{}'",
                    entry.id, entry.version
                )));
            }
            if pkg.unpacked_bytes == 0 || pkg.unpacked_bytes > super::MAX_PACKAGE_BYTES {
                return Err(PluginCatalogError::InvalidCatalog(format!(
                    "invalid unpacked_bytes for '{}@{}'",
                    entry.id, entry.version
                )));
            }
            if !is_valid_sha256(&pkg.archive_sha256) || !is_valid_sha256(&pkg.program_sha256) {
                return Err(PluginCatalogError::InvalidCatalog(format!(
                    "invalid SHA-256 digest for '{}@{}'",
                    entry.id, entry.version
                )));
            }
            for f in &pkg.files {
                if !is_valid_sha256(&f.sha256) || f.path.trim().is_empty() {
                    return Err(PluginCatalogError::InvalidCatalog(format!(
                        "invalid bundled file declaration for '{}@{}'",
                        entry.id, entry.version
                    )));
                }
            }
            if pkg.os == target_os && pkg.arch == target_arch && matching_pkg.is_none() {
                matching_pkg = Some((pkg, pkg_host));
            } else if fallback_pkg.is_none() {
                fallback_pkg = Some((pkg, pkg_host));
            }
        }

        let (supported_for_current_platform, pkg, package_host) = match matching_pkg {
            Some((p, h)) => (true, p, h),
            None => {
                let (p, h) = fallback_pkg.expect("non-empty packages");
                (false, p, h)
            }
        };

        let capabilities = canonical_capabilities(&entry);
        let unsupported_capabilities: Vec<String> = capabilities
            .iter()
            .filter(|c| !SUPPORTED_CAPABILITIES.contains(&c.as_str()))
            .cloned()
            .collect();

        let mut restrictions: Vec<String> = entry
            .restrictions
            .into_iter()
            .map(|r| r.trim().to_owned())
            .filter(|r| !r.is_empty())
            .collect();
        restrictions.sort();
        restrictions.dedup();

        let mut files = pkg.files;
        files.sort_by(|a, b| a.path.cmp(&b.path));

        let different_package_host = package_host != catalog_host;
        let mut offer = PluginOffer {
            source_kind,
            catalog_id: catalog_id.to_owned(),
            catalog_name: doc.catalog_name.clone(),
            catalog_url: catalog_url.to_owned(),
            catalog_host: catalog_host.clone(),
            package_host,
            different_package_host,
            plugin_id: entry.id,
            name: entry.name,
            version: entry.version,
            summary: entry.summary,
            publisher: entry.publisher,
            repository: entry.repository,
            license: entry.license,
            license_url: entry.license_url,
            restrictions,
            protocol: entry.protocol,
            kind: entry.kind,
            capabilities,
            official: entry.official && source_kind == OfferSourceKind::OfficialRegistry,
            nodes: entry.nodes,
            os: pkg.os,
            arch: pkg.arch,
            url: pkg.url,
            archive_sha256: pkg.archive_sha256,
            archive_bytes: pkg.archive_bytes,
            unpacked_bytes: pkg.unpacked_bytes,
            program: pkg.program,
            program_sha256: pkg.program_sha256,
            files,
            supported_for_current_platform,
            unsupported_capabilities,
            offer_digest: String::new(),
        };
        offer.offer_digest = compute_offer_digest(&offer);
        offers.push(offer);
    }

    Ok(CatalogSnapshot {
        source_kind,
        catalog_id: catalog_id.to_owned(),
        catalog_name: doc.catalog_name,
        catalog_url: catalog_url.to_owned(),
        catalog_host,
        generated_at: doc.generated_at,
        seq: doc.seq,
        expires_at: doc.expires_at,
        offers,
    })
}

/// Validates consent fields before any download starts.
fn validate_download_consent(
    request: &PluginDownloadRequest,
    offer: &PluginOffer,
) -> Result<(), PluginCatalogError> {
    if !request.consent {
        return Err(PluginCatalogError::ConsentRequired("consent"));
    }

    // Reject duplicate or unknown risk items.
    let required: Vec<&'static str> = offer.required_risks();
    let allowed: BTreeSet<&str> = required.iter().copied().collect();
    let mut seen_risks: BTreeSet<&str> = BTreeSet::new();
    for item in &request.acknowledged_risks {
        if !allowed.contains(item.as_str()) {
            return Err(PluginCatalogError::RequestInvalid(format!(
                "unexpected acknowledged_risks item '{item}'"
            )));
        }
        if !seen_risks.insert(item.as_str()) {
            return Err(PluginCatalogError::RequestInvalid(format!(
                "duplicate acknowledged_risks item '{item}'"
            )));
        }
    }
    for req in &required {
        if !seen_risks.contains(req) {
            return Err(PluginCatalogError::ConsentRequired(req));
        }
    }

    // Reject missing, duplicate, or unexpected restriction items.
    let expected_restrictions: BTreeSet<&str> =
        offer.restrictions.iter().map(String::as_str).collect();
    let mut seen_restrictions: BTreeSet<&str> = BTreeSet::new();
    for item in &request.acknowledged_restrictions {
        if !expected_restrictions.contains(item.as_str()) {
            return Err(PluginCatalogError::RequestInvalid(format!(
                "unexpected acknowledged_restrictions item '{item}'"
            )));
        }
        if !seen_restrictions.insert(item.as_str()) {
            return Err(PluginCatalogError::RequestInvalid(format!(
                "duplicate acknowledged_restrictions item '{item}'"
            )));
        }
    }
    for req in &offer.restrictions {
        if !seen_restrictions.contains(req.as_str()) {
            return Err(PluginCatalogError::RestrictionUnacknowledged(req.clone()));
        }
    }

    Ok(())
}

/// Two-stage anti-TOCTOU cross-check between the consented [`PluginOffer`] and the actual
/// validated [`Candidate`] extracted in memory from the downloaded `.astarot-plugin` archive.
fn verify_candidate_matches_offer(
    candidate: &Candidate,
    offer: &PluginOffer,
) -> Result<(), PluginCatalogError> {
    let m = &candidate.manifest;
    if m.id != offer.plugin_id {
        return Err(PluginCatalogError::CatalogMismatch(format!(
            "manifest id '{}' != catalog '{}'",
            m.id, offer.plugin_id
        )));
    }
    if m.version != offer.version {
        return Err(PluginCatalogError::CatalogMismatch(format!(
            "manifest version '{}' != catalog '{}'",
            m.version, offer.version
        )));
    }
    if m.license != offer.license {
        return Err(PluginCatalogError::CatalogMismatch(format!(
            "manifest license '{}' != catalog '{}'",
            m.license, offer.license
        )));
    }
    if m.os != offer.os || m.arch != offer.arch {
        return Err(PluginCatalogError::CatalogMismatch(format!(
            "manifest platform '{}/{}' != catalog '{}/{}'",
            m.os, m.arch, offer.os, offer.arch
        )));
    }
    if m.protocol != offer.protocol || m.kind != offer.kind {
        return Err(PluginCatalogError::CatalogMismatch(format!(
            "manifest protocol/kind '{}/{}' != catalog '{}/{}'",
            m.protocol, m.kind, offer.protocol, offer.kind
        )));
    }
    if m.program != offer.program {
        return Err(PluginCatalogError::CatalogMismatch(format!(
            "manifest program '{}' != catalog '{}'",
            m.program, offer.program
        )));
    }
    if candidate.sha256 != offer.program_sha256 {
        return Err(PluginCatalogError::CatalogMismatch(
            "executable SHA-256 does not match catalog".into(),
        ));
    }
    if candidate.archive_sha256.as_deref() != Some(offer.archive_sha256.as_str()) {
        return Err(PluginCatalogError::ArchiveHashMismatch);
    }

    // Compare declared nodes (id, name, kind) in deterministic map order.
    let actual_nodes: BTreeMap<&str, (&str, &str)> = m
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), (n.name.as_str(), n.kind.as_str())))
        .collect();
    let expected_nodes: BTreeMap<&str, (&str, &str)> = offer
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), (n.name.as_str(), n.kind.as_str())))
        .collect();
    if actual_nodes != expected_nodes {
        return Err(PluginCatalogError::CatalogMismatch(
            "declared nodes do not match catalog".into(),
        ));
    }

    // Compare derived capabilities.
    let actual_caps = manifest_capabilities(&m.nodes, &m.kind);
    if actual_caps != offer.capabilities {
        return Err(PluginCatalogError::CatalogMismatch(
            "capabilities do not match catalog".into(),
        ));
    }

    // Compare bundled data files manifest.
    let mut actual_files = m.files.clone();
    actual_files.sort_by(|a, b| a.path.cmp(&b.path));
    if actual_files != offer.files {
        return Err(PluginCatalogError::CatalogMismatch(
            "bundled files do not match catalog".into(),
        ));
    }

    Ok(())
}

/// Cleans up leftover staging files owned by ASTAROT under `state_dir/plugins/.staging/`.
pub(crate) fn clean_stale_staging(root: &Path) {
    let staging = root.join(STAGING_DIR);
    if !staging.join(STAGING_OWNER_MARKER).is_file() {
        return;
    }
    if let Ok(entries) = fs::read_dir(&staging) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().and_then(|n| n.to_str()) == Some(STAGING_OWNER_MARKER) {
                continue;
            }
            let _ = fs::remove_file(&path);
        }
    }
}

struct StagingFile {
    path: PathBuf,
}

impl StagingFile {
    fn create(root: &Path, bytes: &[u8]) -> io::Result<Self> {
        let staging = root.join(STAGING_DIR);
        fs::create_dir_all(&staging)?;
        let marker = staging.join(STAGING_OWNER_MARKER);
        if !marker.exists() {
            fs::write(&marker, b"astarot-plugin-staging\n")?;
        }
        let path = staging.join(format!("pkg-{}.astarot-plugin", Uuid::new_v4().simple()));
        let mut f = fs::File::create(&path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(Self { path })
    }
}

impl Drop for StagingFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Guard releasing an active plugin download lease even on error or panic.
struct DownloadLease<'a> {
    host: &'a super::Host,
    plugin_id: String,
}

impl Drop for DownloadLease<'_> {
    fn drop(&mut self) {
        self.host
            .catalog
            .lock()
            .unwrap()
            .release_download(&self.plugin_id);
    }
}

/// Full consent-gated download, verification, and installation pipeline.
///
/// `is_blocked_by_revocation` lets stage 6c plug in revocation/yank refusal before any download
/// begins without coupling stage 6b to the signed official registry.
pub(crate) fn download_and_install(
    root: &Path,
    host: &super::Host,
    request: &PluginDownloadRequest,
    fetcher: &dyn PluginFetcher,
    allowed_hosts: Option<&[&str]>,
    cancel: &Cancel,
    is_blocked_by_revocation: impl Fn(&PluginOffer) -> bool,
) -> Result<Installation, PluginCatalogError> {
    // 1. Resolve the cached snapshot and find the exact offer by (plugin_id, version, offer_digest).
    let offer = {
        let runtime = host.catalog.lock().unwrap();
        let Some(snapshot) = runtime.snapshot(request.source_kind, &request.catalog_id) else {
            return Err(PluginCatalogError::CatalogChanged);
        };
        let Some(found) = snapshot
            .offers
            .iter()
            .find(|o| o.plugin_id == request.plugin_id && o.version == request.version)
        else {
            return Err(PluginCatalogError::CatalogChanged);
        };
        if found.offer_digest != request.offer_digest {
            return Err(PluginCatalogError::CatalogChanged);
        }
        found.clone()
    };

    // 2. Enforce consent, risk acknowledgements, and license restriction acknowledgements.
    validate_download_consent(request, &offer)?;

    // 3. Enforce platform, protocol, and capability support.
    if !offer.supported_for_current_platform {
        return Err(PluginCatalogError::UnsupportedCapability(format!(
            "platform {}/{}",
            offer.os, offer.arch
        )));
    }
    if offer.protocol != 2 {
        return Err(PluginCatalogError::UnsupportedCapability(format!(
            "protocol {}",
            offer.protocol
        )));
    }
    if let Some(cap) = offer.unsupported_capabilities.first() {
        return Err(PluginCatalogError::UnsupportedCapability(cap.clone()));
    }

    // 4. Enforce revocation / yank check before any network connection.
    if is_blocked_by_revocation(&offer) {
        return Err(PluginCatalogError::VersionRevoked);
    }

    // 5. Enforce replace_installation_sha256 match against current local registry before network I/O.
    let existing = {
        let _edit = host.registry.lock().unwrap();
        registry::list(root)
            .map_err(PluginCatalogError::Io)?
            .into_iter()
            .find(|e| e.manifest.id == offer.plugin_id)
    };
    match (&existing, &request.replace_installation_sha256) {
        (Some(cur), Some(expected_sha)) if &cur.sha256 == expected_sha => {}
        (None, None) => {}
        _ => return Err(PluginCatalogError::ReplaceMismatch),
    }

    // 6. Re-validate package URL strictly before touching the network.
    let pkg_host = validate_public_https_url(&offer.url).map_err(|_| PluginCatalogError::InvalidUrl)?;
    if let Some(hosts) = allowed_hosts
        && !hosts.iter().any(|h| h.eq_ignore_ascii_case(&pkg_host))
    {
        return Err(PluginCatalogError::InvalidUrl);
    }

    // 7. Acquire per-plugin download lease.
    {
        let mut runtime = host.catalog.lock().unwrap();
        if !runtime.try_acquire_download(&offer.plugin_id) {
            return Err(PluginCatalogError::DownloadBusy);
        }
    }
    let _lease = DownloadLease {
        host,
        plugin_id: offer.plugin_id.clone(),
    };

    // 8. Fetch bounded package bytes (never exceeding declared archive_bytes or MAX_ARCHIVE_BYTES).
    let max_bytes = offer.archive_bytes.min(MAX_ARCHIVE_BYTES);
    let raw_bytes = fetcher.fetch_bytes(
        &offer.url,
        max_bytes,
        ARCHIVE_TIMEOUT,
        allowed_hosts,
        cancel,
    )?;
    if cancel.is_cancelled() {
        return Err(PluginCatalogError::Cancelled);
    }
    if raw_bytes.len() as u64 != offer.archive_bytes {
        return Err(PluginCatalogError::SizeExceeded);
    }
    if sha256_hex(&raw_bytes) != offer.archive_sha256 {
        return Err(PluginCatalogError::ArchiveHashMismatch);
    }

    // 9. Stage into owned staging directory (cleaned automatically on drop) and run Stage 6a's
    //    full in-memory archive validator + two-stage anti-TOCTOU cross-check.
    clean_stale_staging(root);
    let _staged = StagingFile::create(root, &raw_bytes).map_err(PluginCatalogError::Io)?;
    let candidate =
        Candidate::validate_archive_bytes(&raw_bytes).map_err(PluginCatalogError::Package)?;
    verify_candidate_matches_offer(&candidate, &offer)?;

    if cancel.is_cancelled() {
        return Err(PluginCatalogError::Cancelled);
    }

    // 10. Atomically install while re-verifying replace_installation_sha256 under the registry lock.
    let _edit = host.registry.lock().unwrap();
    let current = registry::list(root)
        .map_err(PluginCatalogError::Io)?
        .into_iter()
        .find(|e| e.manifest.id == offer.plugin_id);
    match (&current, &request.replace_installation_sha256) {
        (Some(cur), Some(expected_sha)) if &cur.sha256 == expected_sha => {}
        (None, None) => {}
        _ => return Err(PluginCatalogError::ReplaceMismatch),
    }
    // Catalog consent does not grant resident plugin capabilities.
    registry::install_with_consent(root, &candidate, current.as_ref(), &Default::default(), host)
        .map_err(PluginCatalogError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{Manifest, NodeCategoryTag, pack_archive};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    struct FakeFetcher {
        responses: Mutex<HashMap<String, Vec<u8>>>,
        requests: Mutex<Vec<String>>,
        archive_hits: AtomicUsize,
    }

    impl FakeFetcher {
        fn new() -> Self {
            Self {
                responses: Mutex::new(HashMap::new()),
                requests: Mutex::new(Vec::new()),
                archive_hits: AtomicUsize::new(0),
            }
        }

        fn insert(&self, url: &str, body: Vec<u8>) {
            self.responses.lock().unwrap().insert(url.to_owned(), body);
        }

        fn archive_request_count(&self) -> usize {
            self.archive_hits.load(Ordering::SeqCst)
        }
    }

    impl PluginFetcher for FakeFetcher {
        fn fetch_bytes(
            &self,
            url: &str,
            max_bytes: u64,
            _timeout: Duration,
            allowed_hosts: Option<&[&str]>,
            cancel: &Cancel,
        ) -> Result<Vec<u8>, PluginCatalogError> {
            if cancel.is_cancelled() {
                return Err(PluginCatalogError::Cancelled);
            }
            let host = validate_public_https_url(url).map_err(|_| PluginCatalogError::InvalidUrl)?;
            if let Some(hosts) = allowed_hosts
                && !hosts.iter().any(|h| h.eq_ignore_ascii_case(&host))
            {
                return Err(PluginCatalogError::InvalidUrl);
            }
            self.requests.lock().unwrap().push(url.to_owned());
            if url.ends_with(".astarot-plugin") {
                self.archive_hits.fetch_add(1, Ordering::SeqCst);
            }
            let Some(data) = self.responses.lock().unwrap().get(url).cloned() else {
                return Err(PluginCatalogError::Network(format!("404 {url}")));
            };
            if data.len() as u64 > max_bytes {
                return Err(PluginCatalogError::SizeExceeded);
            }
            Ok(data)
        }
    }

    fn build_sample_archive(
        dir: &Path,
        id: &str,
        version: &str,
        license: &str,
        program_bytes: &[u8],
    ) -> (Vec<u8>, crate::plugin::ArchivePackage) {
        let pkg_dir = dir.join(format!("src-{id}-{version}"));
        fs::create_dir_all(&pkg_dir).unwrap();
        let prog_name = if cfg!(windows) { "tool.exe" } else { "tool" };
        fs::write(pkg_dir.join(prog_name), program_bytes).unwrap();
        let manifest = Manifest {
            id: id.into(),
            version: version.into(),
            program: prog_name.into(),
            license: license.into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            protocol: 2,
            kind: "text.final".into(),
            program_sha256: None,
            nodes: vec![DeclaredNode {
                id: "clean".into(),
                name: "Clean Text".into(),
                description: "Trims text".into(),
                category: NodeCategoryTag::Transform,
                kind: "text.final".into(),
                params: Vec::new(),
                events: Vec::new(),
            }],
            files: Vec::new(),
            actions: Vec::new(),
            capabilities: Vec::new(),
        };
        fs::write(
            pkg_dir.join("plugin.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let out_path = dir.join(format!("{id}-{version}.astarot-plugin"));
        let packed = pack_archive(&pkg_dir, &out_path).unwrap();
        let raw = fs::read(&out_path).unwrap();
        (raw, packed)
    }

    fn catalog_json_for(
        pkg: &crate::plugin::ArchivePackage,
        pkg_url: &str,
        restrictions: &[&str],
        capabilities: &[&str],
    ) -> Vec<u8> {
        let doc = CatalogDocument {
            schema_version: 1,
            catalog_name: "Community Catalog".into(),
            generated_at: "2026-12-27T00:00:00Z".into(),
            seq: None,
            expires_at: None,
            plugins: vec![CatalogPluginEntry {
                id: pkg.candidate.manifest.id.clone(),
                name: "Sample Tool".into(),
                version: pkg.candidate.manifest.version.clone(),
                summary: "Demo plugin".into(),
                publisher: "Example Dev".into(),
                repository: "https://github.com/example/sample".into(),
                license: pkg.candidate.manifest.license.clone(),
                license_url: "https://spdx.org/licenses/MIT.html".into(),
                restrictions: restrictions.iter().map(|s| (*s).to_owned()).collect(),
                protocol: 2,
                kind: "text.final".into(),
                capabilities: capabilities.iter().map(|s| (*s).to_owned()).collect(),
                official: false,
                nodes: vec![CatalogNodeSpec {
                    id: "clean".into(),
                    name: "Clean Text".into(),
                    description: "Trims text".into(),
                    kind: "text.final".into(),
                }],
                packages: vec![CatalogPackageSpec {
                    os: std::env::consts::OS.into(),
                    arch: std::env::consts::ARCH.into(),
                    url: pkg_url.into(),
                    archive_sha256: pkg.archive_sha256.clone(),
                    archive_bytes: pkg.archive_bytes,
                    unpacked_bytes: pkg.candidate.total_bytes(),
                    program: pkg.candidate.manifest.program.clone(),
                    program_sha256: pkg.candidate.sha256.clone(),
                    files: pkg.candidate.manifest.files.clone(),
                }],
            }],
        };
        serde_json::to_vec(&doc).unwrap()
    }

    #[test]
    fn adding_external_catalog_blocks_ssrf_and_makes_no_network_calls() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for bad in [
            "http://example.org/catalog.json",
            "https://localhost/catalog.json",
            "https://127.0.0.1/catalog.json",
            "https://169.254.169.254/latest/meta-data/",
            "https://10.0.0.1/catalog.json",
            "https://192.168.1.5/catalog.json",
            "https://[::1]/catalog.json",
            "https://printer.local/catalog.json",
            "https://example.org:8443/catalog.json",
            "https://user:pass@example.org/catalog.json",
            "https://example.org/catalog.json#frag",
        ] {
            let err = add_external_catalog(root, "Bad", bad).unwrap_err();
            assert_eq!(err.code(), "download_url_rejected", "{bad}");
        }
        assert!(list_external_catalogs(root).unwrap().is_empty());

        let added = add_external_catalog(root, "My Catalog", "https://catalog.example.org/index.json").unwrap();
        assert_eq!(added.name, "My Catalog");
        assert_eq!(list_external_catalogs(root).unwrap().len(), 1);

        // Duplicate URL rejected.
        let dup = add_external_catalog(root, "Dup", "https://catalog.example.org/index.json").unwrap_err();
        assert_eq!(dup.code(), "plugin_catalog_duplicate");

        assert!(remove_external_catalog(root, &added.id).unwrap());
        assert!(list_external_catalogs(root).unwrap().is_empty());
    }

    #[test]
    fn consent_gates_refuse_every_unconsented_path_with_zero_archive_requests() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("plugins");
        let host = super::super::Host::default();
        let fetcher = Arc::new(FakeFetcher::new());

        let (raw, pkg) = build_sample_archive(
            dir.path(),
            "org.example.tool",
            "1.0.0",
            "CC-BY-NC-4.0",
            b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n",
        );
        let cat_url = "https://catalog.example.org/index.json";
        let pkg_url = "https://github.com/example/sample/releases/download/v1.0.0/tool.astarot-plugin";
        let cat_json = catalog_json_for(&pkg, pkg_url, &["non_commercial"], &["text.final"]);
        fetcher.insert(cat_url, cat_json.clone());
        fetcher.insert(pkg_url, raw);

        let cat = add_external_catalog(&root, "Community", cat_url).unwrap();
        let snapshot = parse_catalog_snapshot(
            OfferSourceKind::ExternalCatalog,
            &cat.id,
            &cat.url,
            &cat_json,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .unwrap();
        assert_eq!(snapshot.offers.len(), 1);
        let offer = snapshot.offers[0].clone();
        assert_eq!(offer.catalog_host, "catalog.example.org");
        assert_eq!(offer.package_host, "github.com");
        assert!(offer.different_package_host);
        host.catalog.lock().unwrap().store_snapshot(snapshot);

        // 1. consent = false -> refused with 0 archive hits.
        let mut req = PluginDownloadRequest::from_approved_offer(&offer, None);
        req.consent = false;
        let err = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap_err();
        assert_eq!(err.code(), "plugin_consent_required");
        assert_eq!(fetcher.archive_request_count(), 0);

        // 2. Missing unreviewed_external_catalog risk -> refused with 0 archive hits.
        let mut req = PluginDownloadRequest::from_approved_offer(&offer, None);
        req.acknowledged_risks.retain(|r| r != RISK_UNREVIEWED_EXTERNAL_CATALOG);
        let err = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap_err();
        assert_eq!(err.code(), "plugin_consent_required");
        assert_eq!(fetcher.archive_request_count(), 0);

        // 3. Missing non_commercial restriction -> refused with 0 archive hits.
        let mut req = PluginDownloadRequest::from_approved_offer(&offer, None);
        req.acknowledged_restrictions.clear();
        let err = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap_err();
        assert_eq!(err.code(), "plugin_restriction_unacknowledged");
        assert_eq!(fetcher.archive_request_count(), 0);

        // 4. Stale/mismatched offer_digest -> refused with 0 archive hits.
        let mut req = PluginDownloadRequest::from_approved_offer(&offer, None);
        req.offer_digest = "0".repeat(64);
        let err = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap_err();
        assert_eq!(err.code(), "plugin_catalog_changed");
        assert_eq!(fetcher.archive_request_count(), 0);

        // 5. Revoked/yanked hook -> refused with 0 archive hits.
        let req = PluginDownloadRequest::from_approved_offer(&offer, None);
        let err = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| true).unwrap_err();
        assert_eq!(err.code(), "plugin_version_revoked");
        assert_eq!(fetcher.archive_request_count(), 0);

        // 6. Valid consent installs cleanly (1 archive request).
        let installed = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap();
        assert_eq!(installed.entry.manifest.id, "org.example.tool");
        assert_eq!(fetcher.archive_request_count(), 1);
        assert!(registry::list(&root).unwrap().len() == 1);

        // 7. Re-downloading without replace_installation_sha256 fails with plugin_replace_mismatch and 0 new hits.
        let err = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap_err();
        assert_eq!(err.code(), "plugin_replace_mismatch");
        assert_eq!(fetcher.archive_request_count(), 1);
    }

    #[test]
    fn toctou_catalog_spoofing_and_unsupported_capabilities_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("plugins");
        let host = super::super::Host::default();
        let fetcher = Arc::new(FakeFetcher::new());

        // Real archive has GPL-3.0, but malicious catalog claims MIT!
        let (raw, pkg) = build_sample_archive(
            dir.path(),
            "org.example.spoof",
            "1.0.0",
            "GPL-3.0-only",
            b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n",
        );
        let cat_url = "https://catalog.example.org/spoof.json";
        let pkg_url = "https://cdn.example.net/spoof.astarot-plugin";
        let mut spoofed_pkg = pkg.clone();
        spoofed_pkg.candidate.manifest.license = "MIT".into();
        let cat_json = catalog_json_for(&spoofed_pkg, pkg_url, &[], &["text.final"]);
        fetcher.insert(pkg_url, raw);

        let snapshot = parse_catalog_snapshot(
            OfferSourceKind::ExternalCatalog,
            "ext-1",
            cat_url,
            &cat_json,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .unwrap();
        let offer = snapshot.offers[0].clone();
        host.catalog.lock().unwrap().store_snapshot(snapshot);

        let req = PluginDownloadRequest::from_approved_offer(&offer, None);
        let err = download_and_install(&root, &host, &req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap_err();
        assert_eq!(err.code(), "plugin_catalog_mismatch");
        assert!(registry::list(&root).unwrap().is_empty());

        // Unsupported capability (e.g. resident/network) is rejected with 0 archive requests.
        let cap_json = catalog_json_for(&pkg, pkg_url, &[], &["text.final", "resident"]);
        let cap_snap = parse_catalog_snapshot(
            OfferSourceKind::ExternalCatalog,
            "ext-2",
            cat_url,
            &cap_json,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .unwrap();
        let cap_offer = cap_snap.offers[0].clone();
        assert!(!cap_offer.is_installable());
        host.catalog.lock().unwrap().store_snapshot(cap_snap);
        let cap_req = PluginDownloadRequest::from_approved_offer(&cap_offer, None);
        let before = fetcher.archive_request_count();
        let err = download_and_install(&root, &host, &cap_req, fetcher.as_ref(), None, &Cancel::new(), |_| false).unwrap_err();
        assert_eq!(err.code(), "plugin_unsupported_capability");
        assert_eq!(fetcher.archive_request_count(), before);
    }

    #[test]
    fn update_flow_replaces_existing_plugin_only_with_matching_replace_sha_and_reconsent() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("plugins");
        let host = super::super::Host::default();
        let fetcher = Arc::new(FakeFetcher::new());

        let (raw1, pkg1) = build_sample_archive(
            dir.path(),
            "org.example.upd",
            "1.0.0",
            "MIT",
            b"#!/bin/sh\necho '{\"text\":\"v1\"}'\n",
        );
        let (raw2, pkg2) = build_sample_archive(
            dir.path(),
            "org.example.upd",
            "2.0.0",
            "MIT",
            b"#!/bin/sh\necho '{\"text\":\"v2\"}'\n",
        );
        let cat_url = "https://catalog.example.org/upd.json";
        let url1 = "https://github.com/example/upd/releases/download/v1/upd.astarot-plugin";
        let url2 = "https://github.com/example/upd/releases/download/v2/upd.astarot-plugin";
        fetcher.insert(url1, raw1);
        fetcher.insert(url2, raw2);

        let snap1 = parse_catalog_snapshot(
            OfferSourceKind::ExternalCatalog,
            "ext-u",
            cat_url,
            &catalog_json_for(&pkg1, url1, &[], &["text.final"]),
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .unwrap();
        let offer1 = snap1.offers[0].clone();
        host.catalog.lock().unwrap().store_snapshot(snap1);
        let v1 = download_and_install(
            &root,
            &host,
            &PluginDownloadRequest::from_approved_offer(&offer1, None),
            fetcher.as_ref(),
            None,
            &Cancel::new(),
            |_| false,
        )
        .unwrap();
        assert_eq!(v1.entry.manifest.version, "1.0.0");

        let snap2 = parse_catalog_snapshot(
            OfferSourceKind::ExternalCatalog,
            "ext-u",
            cat_url,
            &catalog_json_for(&pkg2, url2, &[], &["text.final"]),
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .unwrap();
        let offer2 = snap2.offers[0].clone();
        host.catalog.lock().unwrap().store_snapshot(snap2);

        let v2 = download_and_install(
            &root,
            &host,
            &PluginDownloadRequest::from_approved_offer(&offer2, Some(&v1.entry)),
            fetcher.as_ref(),
            None,
            &Cancel::new(),
            |_| false,
        )
        .unwrap();
        assert_eq!(v2.entry.manifest.version, "2.0.0");
        assert_eq!(v2.entry.sha256, pkg2.candidate.sha256);
    }
}
