//! Official signed static plugin registry, opt-in update notifications, and signed revocation
//! list enforcement (stage 6c).
//!
//! Safety invariants:
//! - Uses a dedicated minisign public key (`registry.pub`) completely separate from the ASTAROT
//!   app updater signing key (`native/app/updater.pub`).
//! - Verifies minisign signatures, trusted comment metadata (`file`, `seq`, `expires_at`),
//!   monotonic anti-replay `seq` persistence, and `expires_at` expiry (fail-closed for new
//!   downloads; fail-open with warning for already-installed plugins when offline).
//! - Automatic startup checks follow `CHECK_SOFTWARE_UPDATES` (opt-in); when off, performs zero
//!   network requests. Startup checks fetch signed metadata only and never download plugin binaries.
//! - Receiving a signed `revoked` entry matching an installed copy's SHA-256 automatically
//!   invalidates local permission, terminates active plugin processes, and turns off every
//!   workflow node referencing that plugin without silently deleting files on disk.

use super::{
    CatalogSnapshot, Entry, MAX_CATALOG_BYTES, METADATA_TIMEOUT, OfferSourceKind, PluginCancel,
    PluginCatalogError, PluginFetcher, PluginOffer, catalog, registry,
};
use crate::config::keys;
use crate::controller::Core;
use jiff::Timestamp;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// Catalog identifier used for the official signed static plugin registry.
pub const OFFICIAL_REGISTRY_ID: &str = "official";
/// Official static registry `index.json` URL.
pub const OFFICIAL_REGISTRY_INDEX_URL: &str =
    "https://kein5.github.io/astarot-plugin-registry/index.json";
/// Official static registry `index.json.minisig` URL.
pub const OFFICIAL_REGISTRY_INDEX_SIG_URL: &str =
    "https://kein5.github.io/astarot-plugin-registry/index.json.minisig";
/// Official static registry `revocations.json` URL.
pub const OFFICIAL_REGISTRY_REVOCATIONS_URL: &str =
    "https://kein5.github.io/astarot-plugin-registry/revocations.json";
/// Official static registry `revocations.json.minisig` URL.
pub const OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL: &str =
    "https://kein5.github.io/astarot-plugin-registry/revocations.json.minisig";
/// Fixed allowlisted host(s) for official signed metadata fetches.
pub const OFFICIAL_METADATA_HOSTS: [&str; 1] = ["kein5.github.io"];
/// Fixed allowlisted hosts for official registry package downloads.
pub const OFFICIAL_PACKAGE_HOSTS: [&str; 2] = [
    "github.com",
    "release-assets.githubusercontent.com",
];
/// Dedicated minisign public key bundled for verifying official plugin registry metadata.
/// Separate from `native/app/updater.pub`.
pub const OFFICIAL_REGISTRY_PUBLIC_KEY: &str = include_str!("registry.pub");

const MAX_SIGNATURE_BYTES: u64 = 4096;
const STATE_FILE: &str = "official_registry_state.json";

/// Three-tier severity in signed `revocations.json`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum RevocationSeverity {
    Deprecated,
    Yanked,
    Revoked,
}

/// One entry in signed `revocations.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RevocationEntry {
    pub plugin_id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    pub severity: RevocationSeverity,
    pub reason: String,
    pub issued_at: String,
    #[serde(default)]
    pub replacement_id: Option<String>,
}

/// Signed `revocations.json` document published by `kein5/astarot-plugin-registry`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RevocationDocument {
    pub schema_version: u32,
    pub generated_at: String,
    pub seq: u64,
    pub expires_at: String,
    pub entries: Vec<RevocationEntry>,
}

/// Persisted anti-replay sequence state and cached verified revocation entries.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OfficialRegistryState {
    #[serde(default)]
    pub last_verified_seq: u64,
    #[serde(default)]
    pub last_expires_at: Option<String>,
    #[serde(default)]
    pub revocations: Vec<RevocationEntry>,
}

/// Advisory matched against a locally installed plugin copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPluginAdvisory {
    pub plugin_id: String,
    pub severity: RevocationSeverity,
    pub reason: String,
    pub issued_at: String,
    pub replacement_id: Option<String>,
}

/// Update notification computed from verified official registry metadata (never auto-downloaded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginUpdateAvailable {
    pub plugin_id: String,
    pub name: String,
    pub current_version: String,
    pub available_version: String,
    pub offer: PluginOffer,
}

/// Outcome of enforcing signed `revoked` entries against locally installed copies and workflows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevocationEnforcementReport {
    pub revoked_plugins: Vec<String>,
    pub disabled_workflow_nodes: Vec<(u64, String)>,
    pub advisories: Vec<InstalledPluginAdvisory>,
}

/// Complete outcome of checking the official signed plugin registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficialRegistryCheckResult {
    pub snapshot: CatalogSnapshot,
    pub seq: u64,
    pub expires_at: String,
    pub updates: Vec<PluginUpdateAvailable>,
    pub enforcement: RevocationEnforcementReport,
}

/// Errors returned while fetching or verifying official registry signed metadata.
#[derive(Debug)]
pub enum OfficialRegistryError {
    Network(String),
    SignatureInvalid(String),
    TrustedCommentMismatch(String),
    InvalidDocument(String),
    SequenceRollback { received: u64, last_verified: u64 },
    Expired { expires_at: String },
    Cancelled,
    Io(io::Error),
}

impl OfficialRegistryError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Network(_) => "official_registry_network_error",
            Self::SignatureInvalid(_) => "official_registry_signature_invalid",
            Self::TrustedCommentMismatch(_) => "official_registry_trusted_comment_mismatch",
            Self::InvalidDocument(_) => "official_registry_invalid_document",
            Self::SequenceRollback { .. } => "official_registry_sequence_rollback",
            Self::Expired { .. } => "official_registry_expired",
            Self::Cancelled => "download_cancelled",
            Self::Io(_) => "plugin_io_error",
        }
    }
}

impl fmt::Display for OfficialRegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(msg) => write!(f, "official registry network error: {msg}"),
            Self::SignatureInvalid(msg) => write!(f, "minisign verification failed: {msg}"),
            Self::TrustedCommentMismatch(msg) => write!(f, "trusted comment mismatch: {msg}"),
            Self::InvalidDocument(msg) => write!(f, "invalid registry document: {msg}"),
            Self::SequenceRollback {
                received,
                last_verified,
            } => write!(
                f,
                "registry sequence rollback rejected (received {received} < last verified {last_verified})"
            ),
            Self::Expired { expires_at } => {
                write!(f, "official registry metadata expired at {expires_at}")
            }
            Self::Cancelled => f.write_str("official registry check cancelled"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for OfficialRegistryError {}

fn state_path(root: &Path) -> PathBuf {
    root.join(STATE_FILE)
}

pub(crate) fn load_state(root: &Path) -> io::Result<OfficialRegistryState> {
    let path = state_path(root);
    let raw = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(OfficialRegistryState::default()),
        Err(e) => return Err(e),
    };
    serde_json::from_str(&raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}

fn save_state(root: &Path, state: &OfficialRegistryState) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let encoded = serde_json::to_vec_pretty(state)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let path = state_path(root);
    let tmp = root.join(format!(".official_registry_state.{}.tmp", Uuid::new_v4()));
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

fn parse_trusted_comment(comment: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for field in comment.split('\t') {
        if let Some((k, v)) = field.split_once(':') {
            map.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    map
}

/// Verifies a minisign signature over `payload` against `public_key_text` and ensures the signed
/// trusted comment binds `expected_file`, `expected_seq`, and `expected_expires_at`.
pub fn verify_signed_payload(
    public_key_text: &str,
    payload: &[u8],
    signature_text: &str,
    expected_file: &str,
    expected_seq: u64,
    expected_expires_at: &str,
) -> Result<(), OfficialRegistryError> {
    let pk = PublicKey::decode(public_key_text.trim())
        .map_err(|e| OfficialRegistryError::SignatureInvalid(format!("invalid public key: {e}")))?;
    let sig = Signature::decode(signature_text.trim())
        .map_err(|e| OfficialRegistryError::SignatureInvalid(format!("invalid signature: {e}")))?;
    pk.verify(payload, &sig, false)
        .map_err(|e| OfficialRegistryError::SignatureInvalid(format!("{e}")))?;

    let tc = parse_trusted_comment(sig.trusted_comment());
    if tc.get("file").map(String::as_str) != Some(expected_file) {
        return Err(OfficialRegistryError::TrustedCommentMismatch(format!(
            "expected file '{expected_file}', got {:?}",
            tc.get("file")
        )));
    }
    if tc.get("seq").and_then(|s| s.parse::<u64>().ok()) != Some(expected_seq) {
        return Err(OfficialRegistryError::TrustedCommentMismatch(format!(
            "expected seq {expected_seq}, got {:?}",
            tc.get("seq")
        )));
    }
    if tc.get("expires_at").map(String::as_str) != Some(expected_expires_at) {
        return Err(OfficialRegistryError::TrustedCommentMismatch(format!(
            "expected expires_at '{expected_expires_at}', got {:?}",
            tc.get("expires_at")
        )));
    }
    Ok(())
}

fn parse_timestamp(iso: &str) -> Result<Timestamp, OfficialRegistryError> {
    iso.parse::<Timestamp>().map_err(|e| {
        OfficialRegistryError::InvalidDocument(format!("invalid timestamp '{iso}': {e}"))
    })
}

/// Returns whether an offer is blocked from download by a `yanked` or `revoked` entry.
pub(crate) fn is_offer_blocked(offer: &PluginOffer, revocations: &[RevocationEntry]) -> bool {
    revocations.iter().any(|rev| {
        if !matches!(
            rev.severity,
            RevocationSeverity::Yanked | RevocationSeverity::Revoked
        ) {
            return false;
        }
        let sha_match = rev.sha256.as_deref().is_some_and(|sha| {
            sha == offer.archive_sha256 || sha == offer.program_sha256
        });
        let id_ver_match = rev.plugin_id == offer.plugin_id
            && rev
                .version
                .as_deref()
                .is_none_or(|v| v == offer.version);
        sha_match || id_ver_match
    })
}

fn matches_installed_entry(entry: &Entry, rev: &RevocationEntry) -> bool {
    if let Some(sha) = rev.sha256.as_deref()
        && sha == entry.sha256
    {
        return true;
    }
    if rev.plugin_id != entry.manifest.id {
        return false;
    }
    match (&rev.sha256, &rev.version) {
        (Some(sha), _) => sha == &entry.sha256,
        (None, Some(ver)) => ver == &entry.manifest.version,
        (None, None) => true,
    }
}

/// Matches locally installed plugins against cached verified revocation advisories without network I/O.
pub(crate) fn compute_installed_advisories(
    installed: &[Entry],
    revocations: &[RevocationEntry],
) -> Vec<InstalledPluginAdvisory> {
    let mut advisories = Vec::new();
    for entry in installed {
        // Keep the highest severity advisory matching this installed copy.
        let best = revocations
            .iter()
            .filter(|rev| matches_installed_entry(entry, rev))
            .max_by_key(|rev| rev.severity);
        if let Some(rev) = best {
            advisories.push(InstalledPluginAdvisory {
                plugin_id: entry.manifest.id.clone(),
                severity: rev.severity,
                reason: rev.reason.clone(),
                issued_at: rev.issued_at.clone(),
                replacement_id: rev.replacement_id.clone(),
            });
        }
    }
    advisories
}

/// Checks whether the persisted official metadata has expired (used for offline warning banners
/// without blocking already-installed plugins).
pub(crate) fn is_cached_metadata_expired(state: &OfficialRegistryState, now: Timestamp) -> bool {
    let Some(exp) = state.last_expires_at.as_deref() else {
        return false;
    };
    exp.parse::<Timestamp>().is_ok_and(|ts| now > ts)
}

impl Core {
    /// Returns cached verified advisories (`deprecated`, `yanked`, `revoked`) for locally installed
    /// plugins without any network I/O.
    pub fn installed_plugin_advisories(&self) -> Vec<InstalledPluginAdvisory> {
        let root = self.plugin_root();
        let Ok(state) = load_state(&root) else {
            return Vec::new();
        };
        let Ok(entries) = self.plugins() else {
            return Vec::new();
        };
        compute_installed_advisories(&entries, &state.revocations)
    }

    /// Returns whether cached official registry metadata is expired (or has never been checked)
    /// for offline warning UI.
    pub fn official_registry_metadata_expired(&self) -> bool {
        let root = self.plugin_root();
        load_state(&root)
            .map(|s| is_cached_metadata_expired(&s, Timestamp::now()))
            .unwrap_or(false)
    }

    /// Returns whether an offer is currently blocked by cached signed `yanked` / `revoked` entries.
    pub(crate) fn is_plugin_offer_revoked_or_yanked(&self, offer: &PluginOffer) -> bool {
        let root = self.plugin_root();
        let Ok(state) = load_state(&root) else {
            return false;
        };
        if is_offer_blocked(offer, &state.revocations) {
            return true;
        }
        // Fail closed for new official registry downloads if signed metadata is expired.
        if offer.source_kind == OfferSourceKind::OfficialRegistry
            && is_cached_metadata_expired(&state, Timestamp::now())
        {
            return true;
        }
        false
    }

    /// Opt-in startup check for the official plugin registry and revocation list.
    ///
    /// Follows `CHECK_SOFTWARE_UPDATES`: when off, returns `Ok(None)` with zero network traffic.
    /// When on, fetches only signed metadata (`index.json` + `revocations.json` + `.minisig`),
    /// enforces emergency revocations, and reports available updates without downloading any plugin.
    pub fn startup_check_official_plugin_registry(
        &self,
        cancel: &PluginCancel,
    ) -> Result<Option<OfficialRegistryCheckResult>, OfficialRegistryError> {
        self.startup_check_official_plugin_registry_with(
            &super::PublicSsrfSafeFetcher,
            OFFICIAL_REGISTRY_PUBLIC_KEY,
            Timestamp::now(),
            cancel,
        )
    }

    /// Testable variant of [`Self::startup_check_official_plugin_registry`].
    pub fn startup_check_official_plugin_registry_with(
        &self,
        fetcher: &dyn PluginFetcher,
        public_key_text: &str,
        now: Timestamp,
        cancel: &PluginCancel,
    ) -> Result<Option<OfficialRegistryCheckResult>, OfficialRegistryError> {
        if !self.config().read(keys::CHECK_SOFTWARE_UPDATES) {
            return Ok(None);
        }
        self.check_official_plugin_registry_with(fetcher, public_key_text, now, cancel)
            .map(Some)
    }

    /// Explicitly checks the official signed plugin registry and revocation list using the
    /// production SSRF-safe fetcher and bundled dedicated public key.
    pub fn check_official_plugin_registry(
        &self,
        cancel: &PluginCancel,
    ) -> Result<OfficialRegistryCheckResult, OfficialRegistryError> {
        self.check_official_plugin_registry_now_with(
            &super::PublicSsrfSafeFetcher,
            OFFICIAL_REGISTRY_PUBLIC_KEY,
            cancel,
        )
    }

    /// Checks the official signed plugin registry using the current wall-clock timestamp with
    /// an injected fetcher and public key (used by UI and tests without depending on `jiff`).
    pub fn check_official_plugin_registry_now_with(
        &self,
        fetcher: &dyn PluginFetcher,
        public_key_text: &str,
        cancel: &PluginCancel,
    ) -> Result<OfficialRegistryCheckResult, OfficialRegistryError> {
        self.check_official_plugin_registry_with(fetcher, public_key_text, Timestamp::now(), cancel)
    }

    /// Fetches, verifies, persists, and enforces signed `index.json` and `revocations.json`.
    /// Never downloads any plugin archive.
    pub fn check_official_plugin_registry_with(
        &self,
        fetcher: &dyn PluginFetcher,
        public_key_text: &str,
        now: Timestamp,
        cancel: &PluginCancel,
    ) -> Result<OfficialRegistryCheckResult, OfficialRegistryError> {
        let map_fetch_err = |e: PluginCatalogError| match e {
            PluginCatalogError::Cancelled => OfficialRegistryError::Cancelled,
            other => OfficialRegistryError::Network(other.to_string()),
        };

        let index_bytes = fetcher
            .fetch_bytes(
                OFFICIAL_REGISTRY_INDEX_URL,
                MAX_CATALOG_BYTES,
                METADATA_TIMEOUT,
                Some(&OFFICIAL_METADATA_HOSTS),
                cancel,
            )
            .map_err(map_fetch_err)?;
        let index_sig_bytes = fetcher
            .fetch_bytes(
                OFFICIAL_REGISTRY_INDEX_SIG_URL,
                MAX_SIGNATURE_BYTES,
                METADATA_TIMEOUT,
                Some(&OFFICIAL_METADATA_HOSTS),
                cancel,
            )
            .map_err(map_fetch_err)?;
        let rev_bytes = fetcher
            .fetch_bytes(
                OFFICIAL_REGISTRY_REVOCATIONS_URL,
                MAX_CATALOG_BYTES,
                METADATA_TIMEOUT,
                Some(&OFFICIAL_METADATA_HOSTS),
                cancel,
            )
            .map_err(map_fetch_err)?;
        let rev_sig_bytes = fetcher
            .fetch_bytes(
                OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL,
                MAX_SIGNATURE_BYTES,
                METADATA_TIMEOUT,
                Some(&OFFICIAL_METADATA_HOSTS),
                cancel,
            )
            .map_err(map_fetch_err)?;

        let index_sig = std::str::from_utf8(&index_sig_bytes)
            .map_err(|_| OfficialRegistryError::SignatureInvalid("non-UTF-8 index signature".into()))?;
        let rev_sig = std::str::from_utf8(&rev_sig_bytes)
            .map_err(|_| OfficialRegistryError::SignatureInvalid("non-UTF-8 revocations signature".into()))?;

        let snapshot = catalog::parse_catalog_snapshot(
            OfferSourceKind::OfficialRegistry,
            OFFICIAL_REGISTRY_ID,
            OFFICIAL_REGISTRY_INDEX_URL,
            &index_bytes,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .map_err(|e| OfficialRegistryError::InvalidDocument(e.to_string()))?;

        let index_seq = snapshot.seq.ok_or_else(|| {
            OfficialRegistryError::InvalidDocument("index.json missing seq".into())
        })?;
        let index_expires = snapshot.expires_at.clone().ok_or_else(|| {
            OfficialRegistryError::InvalidDocument("index.json missing expires_at".into())
        })?;

        let rev_doc: RevocationDocument = serde_json::from_slice(&rev_bytes)
            .map_err(|e| OfficialRegistryError::InvalidDocument(format!("revocations.json: {e}")))?;
        if rev_doc.schema_version != 1 {
            return Err(OfficialRegistryError::InvalidDocument(format!(
                "unsupported revocations schema_version {}",
                rev_doc.schema_version
            )));
        }

        // 1. Verify minisign signatures and trusted comments for BOTH files before trusting content.
        verify_signed_payload(
            public_key_text,
            &index_bytes,
            index_sig,
            "index.json",
            index_seq,
            &index_expires,
        )?;
        verify_signed_payload(
            public_key_text,
            &rev_bytes,
            rev_sig,
            "revocations.json",
            rev_doc.seq,
            &rev_doc.expires_at,
        )?;

        // 2. Enforce monotonic sequence anti-replay against persisted state.
        let root = self.plugin_root();
        let prev_state = load_state(&root).map_err(OfficialRegistryError::Io)?;
        let min_seq = index_seq.min(rev_doc.seq);
        if min_seq < prev_state.last_verified_seq {
            return Err(OfficialRegistryError::SequenceRollback {
                received: min_seq,
                last_verified: prev_state.last_verified_seq,
            });
        }

        // 3. Enforce expiry (fail-closed for new downloads; never deletes installed files).
        let index_exp_ts = parse_timestamp(&index_expires)?;
        let rev_exp_ts = parse_timestamp(&rev_doc.expires_at)?;
        if now > index_exp_ts {
            return Err(OfficialRegistryError::Expired {
                expires_at: index_expires,
            });
        }
        if now > rev_exp_ts {
            return Err(OfficialRegistryError::Expired {
                expires_at: rev_doc.expires_at,
            });
        }

        // 4. Persist updated anti-replay seq and verified revocations, and cache snapshot.
        let new_seq = index_seq.max(rev_doc.seq);
        let new_state = OfficialRegistryState {
            last_verified_seq: new_seq,
            last_expires_at: Some(index_expires.clone()),
            revocations: rev_doc.entries.clone(),
        };
        save_state(&root, &new_state).map_err(OfficialRegistryError::Io)?;
        self.plugins
            .catalog
            .lock()
            .unwrap()
            .store_snapshot(snapshot.clone());

        // 5. Enforce emergency revocations (`revoked`) on installed plugins and workflows.
        let enforcement = self.enforce_revocations(&rev_doc.entries)?;

        // 6. Compute available updates (excluding yanked/revoked offers; never auto-downloading).
        let installed = self.plugins().map_err(OfficialRegistryError::Io)?;
        let mut updates = Vec::new();
        for offer in &snapshot.offers {
            if !offer.is_installable() || is_offer_blocked(offer, &rev_doc.entries) {
                continue;
            }
            if let Some(local) = installed.iter().find(|e| e.manifest.id == offer.plugin_id)
                && local.manifest.version != offer.version
            {
                updates.push(PluginUpdateAvailable {
                    plugin_id: offer.plugin_id.clone(),
                    name: offer.name.clone(),
                    current_version: local.manifest.version.clone(),
                    available_version: offer.version.clone(),
                    offer: offer.clone(),
                });
            }
        }

        Ok(OfficialRegistryCheckResult {
            snapshot,
            seq: new_seq,
            expires_at: index_expires,
            updates,
            enforcement,
        })
    }

    /// Enforces `revoked` entries: invalidates local permission, stops running plugin processes,
    /// and turns off every workflow node referencing a revoked plugin without deleting files on disk.
    fn enforce_revocations(
        &self,
        revocations: &[RevocationEntry],
    ) -> Result<RevocationEnforcementReport, OfficialRegistryError> {
        let root = self.plugin_root();
        let installed = {
            let _edit = self.plugins.registry.lock().unwrap();
            registry::list(&root).map_err(OfficialRegistryError::Io)?
        };

        // Collect which saved workflows currently have enabled nodes referencing any revoked plugin
        // BEFORE revoking local permission (since decode_local auto-disables unpermitted nodes on
        // load, we also want to persist enabled=false onto disk and report the affected nodes).
        let revoked_ids_preview: HashSet<String> = installed
            .iter()
            .filter(|entry| {
                revocations.iter().any(|r| {
                    r.severity == RevocationSeverity::Revoked
                        && matches_installed_entry(entry, r)
                })
            })
            .map(|entry| entry.manifest.id.clone())
            .collect();
        let projects_to_disable: Vec<(crate::controller::messages::plan::Project, Vec<String>)> =
            if revoked_ids_preview.is_empty() {
                Vec::new()
            } else {
                self.saved_projects()
                    .into_iter()
                    .filter_map(|project| {
                        let matching_ids: Vec<String> = project
                            .graph
                            .nodes
                            .iter()
                            .filter(|node| {
                                node.kind == "core.plugin"
                                    && project.graph.node_is_enabled_in_graph(&node.id)
                                    && node
                                        .settings
                                        .get("pluginId")
                                        .and_then(|v| v.as_str())
                                        .is_some_and(|pid| revoked_ids_preview.contains(pid))
                            })
                            .map(|node| node.id.clone())
                            .collect();
                        (!matching_ids.is_empty()).then_some((project, matching_ids))
                    })
                    .collect()
            };

        let mut revoked_ids: HashSet<String> = HashSet::new();
        let mut revoked_plugins = Vec::new();
        {
            let _edit = self.plugins.registry.lock().unwrap();
            for entry in &installed {
                if let Some(rev) = revocations
                    .iter()
                    .find(|r| r.severity == RevocationSeverity::Revoked && matches_installed_entry(entry, r))
                {
                    entry
                        .revoke_permission(&root, &rev.reason, &entry.sha256, &rev.issued_at)
                        .map_err(OfficialRegistryError::Io)?;
                    revoked_ids.insert(entry.manifest.id.clone());
                    revoked_plugins.push(entry.manifest.id.clone());
                }
            }
        }

        let mut disabled_workflow_nodes = Vec::new();
        if !revoked_ids.is_empty() {
            // Stop all active plugin child processes immediately.
            self.stop_plugins();

            // Persist enabled=false on every workflow node referencing a revoked plugin.
            for (mut project, matching_ids) in projects_to_disable {
                for node_id in matching_ids {
                    if project.graph.set_node_enabled(&node_id, false).is_ok() {
                        disabled_workflow_nodes.push((project.id, node_id));
                    }
                }
                let _ = self.save_project(project);
            }
        }

        let advisories = compute_installed_advisories(&installed, revocations);
        Ok(RevocationEnforcementReport {
            revoked_plugins,
            disabled_workflow_nodes,
            advisories,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::test_support;
    use crate::plugin::{
        CatalogDocument, CatalogNodeSpec, CatalogPackageSpec, CatalogPluginEntry, DeclaredNode,
        Manifest, NodeCategoryTag, PluginDownloadRequest, Refusal, pack_archive,
    };
    use std::collections::HashMap;
    use std::process::Command;
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    fn test_core() -> (tempfile::TempDir, std::sync::Arc<Core>) {
        let dir = tempfile::tempdir().unwrap();
        let c = test_support::core(dir.path(), crate::controller::Services::default());
        (dir, c)
    }

    struct MapFetcher {
        responses: Mutex<HashMap<String, Vec<u8>>>,
        total_hits: AtomicUsize,
        archive_hits: AtomicUsize,
    }

    impl MapFetcher {
        fn new() -> Self {
            Self {
                responses: Mutex::new(HashMap::new()),
                total_hits: AtomicUsize::new(0),
                archive_hits: AtomicUsize::new(0),
            }
        }

        fn insert(&self, url: &str, bytes: Vec<u8>) {
            self.responses.lock().unwrap().insert(url.to_owned(), bytes);
        }
    }

    impl PluginFetcher for MapFetcher {
        fn fetch_bytes(
            &self,
            url: &str,
            max_bytes: u64,
            _timeout: std::time::Duration,
            _allowed_hosts: Option<&[&str]>,
            _cancel: &PluginCancel,
        ) -> Result<Vec<u8>, PluginCatalogError> {
            self.total_hits.fetch_add(1, Ordering::SeqCst);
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

    /// Generates an ephemeral minisign Ed25519 keypair and signs bytes via OpenSSL + BLAKE2b
    /// (identical to `kein5/astarot-plugin-registry/tools/minisign_ed25519.py`) for unit tests.
    struct EphemeralSigner {
        dir: tempfile::TempDir,
        pub_text: String,
    }

    impl EphemeralSigner {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let script = r#"
import base64, hashlib, os, subprocess, sys
from pathlib import Path
td = Path(sys.argv[1])
prefix_pkcs8 = bytes.fromhex("302e020100300506032b657004220420")
prefix_spki = bytes.fromhex("302a300506032b6570032100")
seed = os.urandom(32)
key_id = os.urandom(8)
(td / "seed.bin").write_bytes(seed)
(td / "keyid.bin").write_bytes(key_id)
spki = subprocess.run(["openssl", "pkey", "-inform", "DER", "-pubout", "-outform", "DER"], input=prefix_pkcs8 + seed, capture_output=True, check=True).stdout
pub = spki[len(prefix_spki):]
raw_pub = b"Ed" + key_id + pub
pub_txt = f"untrusted comment: minisign public key: {key_id[::-1].hex().upper()}\n{base64.b64encode(raw_pub).decode('ascii')}\n"
(td / "test.pub").write_text(pub_txt, encoding="ascii")
"#;
            let status = Command::new("python3")
                .arg("-c")
                .arg(script)
                .arg(dir.path())
                .status()
                .expect("python3 + openssl available for minisign test fixture");
            assert!(status.success());
            let pub_text = fs::read_to_string(dir.path().join("test.pub")).unwrap();
            Self { dir, pub_text }
        }

        fn sign(&self, payload: &[u8], trusted_comment: &str) -> String {
            let msg_path = self.dir.path().join("payload.bin");
            fs::write(&msg_path, payload).unwrap();
            let script = r#"
import base64, hashlib, subprocess, sys
from pathlib import Path
td = Path(sys.argv[1])
tc = sys.argv[2]
prefix_pkcs8 = bytes.fromhex("302e020100300506032b657004220420")
seed = (td / "seed.bin").read_bytes()
key_id = (td / "keyid.bin").read_bytes()
payload = (td / "payload.bin").read_bytes()
(td / "k.der").write_bytes(prefix_pkcs8 + seed)
def sign_raw(data):
    (td / "m.bin").write_bytes(data)
    subprocess.run(["openssl", "pkeyutl", "-sign", "-inkey", str(td / "k.der"), "-keyform", "DER", "-rawin", "-in", str(td / "m.bin"), "-out", str(td / "s.bin")], check=True, capture_output=True)
    return (td / "s.bin").read_bytes()
pre = hashlib.blake2b(payload, digest_size=64).digest()
sig = sign_raw(pre)
gsig = sign_raw(sig + tc.encode("utf-8"))
sys.stdout.write(
    "untrusted comment: test sig\n"
    + base64.b64encode(b"ED" + key_id + sig).decode("ascii") + "\n"
    + f"trusted comment: {tc}\n"
    + base64.b64encode(gsig).decode("ascii") + "\n"
)
"#;
            let out = Command::new("python3")
                .arg("-c")
                .arg(script)
                .arg(self.dir.path())
                .arg(trusted_comment)
                .output()
                .expect("sign test payload");
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        }
    }

    fn build_archive(dir: &Path, id: &str, version: &str, body: &[u8]) -> (Vec<u8>, crate::plugin::ArchivePackage) {
        let src = dir.join(format!("pkg-{id}-{version}"));
        fs::create_dir_all(&src).unwrap();
        let prog = if cfg!(windows) { "tool.exe" } else { "tool" };
        fs::write(src.join(prog), body).unwrap();
        let manifest = Manifest {
            id: id.into(),
            version: version.into(),
            program: prog.into(),
            license: "MIT".into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            protocol: 2,
            kind: "text.final".into(),
            program_sha256: None,
            nodes: vec![DeclaredNode {
                id: "clean".into(),
                name: "Clean".into(),
                description: "Clean".into(),
                category: NodeCategoryTag::Transform,
                kind: "text.final".into(),
                params: Vec::new(),
                events: Vec::new(),
            }],
            files: Vec::new(),
            actions: Vec::new(),
            capabilities: Vec::new(),
        };
        fs::write(src.join("plugin.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
        let archive_path = dir.join(format!("{id}-{version}.astarot-plugin"));
        let packed = pack_archive(&src, &archive_path).unwrap();
        (fs::read(&archive_path).unwrap(), packed)
    }

    #[test]
    fn bundled_registry_public_key_is_valid_and_distinct_from_app_updater_key() {
        let pk = PublicKey::decode(OFFICIAL_REGISTRY_PUBLIC_KEY.trim())
            .expect("bundled official registry public key must decode");
        let app_updater_b64 = include_str!("../../../app/updater.pub").trim();
        let decoded_bytes = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            app_updater_b64,
        )
        .unwrap();
        let app_updater_text = String::from_utf8(decoded_bytes).unwrap();
        let app_pk = PublicKey::decode(app_updater_text.trim()).unwrap();
        assert_ne!(pk, app_pk, "registry key must be separate from app updater key");
    }

    #[test]
    fn signed_metadata_rejects_bad_sig_tampering_rollback_and_expiry() {
        let (_dir, core) = test_core();
        let signer = EphemeralSigner::new();
        let wrong_signer = EphemeralSigner::new();
        let now: Timestamp = "2026-12-27T12:00:00Z".parse().unwrap();
        let exp = "2027-01-10T12:00:00Z";

        let index_bytes = serde_json::to_vec(&CatalogDocument {
            schema_version: 1,
            catalog_name: "ASTAROT Official Plugin Registry".into(),
            generated_at: "2026-12-27T00:00:00Z".into(),
            seq: Some(10),
            expires_at: Some(exp.into()),
            plugins: Vec::new(),
        })
        .unwrap();
        let rev_bytes = serde_json::to_vec(&RevocationDocument {
            schema_version: 1,
            generated_at: "2026-12-27T00:00:00Z".into(),
            seq: 10,
            expires_at: exp.into(),
            entries: Vec::new(),
        })
        .unwrap();

        let tc_index = format!("timestamp:1798372800\tfile:index.json\tseq:10\texpires_at:{exp}");
        let tc_rev = format!("timestamp:1798372800\tfile:revocations.json\tseq:10\texpires_at:{exp}");

        // 1. Valid signature passes.
        let fetcher = MapFetcher::new();
        fetcher.insert(OFFICIAL_REGISTRY_INDEX_URL, index_bytes.clone());
        fetcher.insert(OFFICIAL_REGISTRY_INDEX_SIG_URL, signer.sign(&index_bytes, &tc_index).into_bytes());
        fetcher.insert(OFFICIAL_REGISTRY_REVOCATIONS_URL, rev_bytes.clone());
        fetcher.insert(OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL, signer.sign(&rev_bytes, &tc_rev).into_bytes());

        let res = core
            .check_official_plugin_registry_with(&fetcher, &signer.pub_text, now, &PluginCancel::new())
            .unwrap();
        assert_eq!(res.seq, 10);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);

        // 2. Wrong signing key fails.
        let err = core
            .check_official_plugin_registry_with(&fetcher, &wrong_signer.pub_text, now, &PluginCancel::new())
            .unwrap_err();
        assert_eq!(err.code(), "official_registry_signature_invalid");

        // 3. Tampered payload fails.
        let mut tampered = index_bytes.clone();
        tampered.push(b' ');
        fetcher.insert(OFFICIAL_REGISTRY_INDEX_URL, tampered);
        let err = core
            .check_official_plugin_registry_with(&fetcher, &signer.pub_text, now, &PluginCancel::new())
            .unwrap_err();
        assert_eq!(err.code(), "official_registry_signature_invalid");

        // 4. Sequence rollback (seq 9 < persisted seq 10) fails.
        let old_index = serde_json::to_vec(&CatalogDocument {
            schema_version: 1,
            catalog_name: "ASTAROT Official Plugin Registry".into(),
            generated_at: "2026-12-26T00:00:00Z".into(),
            seq: Some(9),
            expires_at: Some(exp.into()),
            plugins: Vec::new(),
        })
        .unwrap();
        let old_rev = serde_json::to_vec(&RevocationDocument {
            schema_version: 1,
            generated_at: "2026-12-26T00:00:00Z".into(),
            seq: 9,
            expires_at: exp.into(),
            entries: Vec::new(),
        })
        .unwrap();
        fetcher.insert(OFFICIAL_REGISTRY_INDEX_URL, old_index.clone());
        fetcher.insert(
            OFFICIAL_REGISTRY_INDEX_SIG_URL,
            signer.sign(&old_index, &format!("timestamp:1798300000\tfile:index.json\tseq:9\texpires_at:{exp}")).into_bytes(),
        );
        fetcher.insert(OFFICIAL_REGISTRY_REVOCATIONS_URL, old_rev.clone());
        fetcher.insert(
            OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL,
            signer.sign(&old_rev, &format!("timestamp:1798300000\tfile:revocations.json\tseq:9\texpires_at:{exp}")).into_bytes(),
        );
        let err = core
            .check_official_plugin_registry_with(&fetcher, &signer.pub_text, now, &PluginCancel::new())
            .unwrap_err();
        assert_eq!(err.code(), "official_registry_sequence_rollback");

        // 5. Expired metadata fails closed.
        let expired_now: Timestamp = "2027-01-11T00:00:00Z".parse().unwrap();
        fetcher.insert(OFFICIAL_REGISTRY_INDEX_URL, index_bytes.clone());
        fetcher.insert(OFFICIAL_REGISTRY_INDEX_SIG_URL, signer.sign(&index_bytes, &tc_index).into_bytes());
        fetcher.insert(OFFICIAL_REGISTRY_REVOCATIONS_URL, rev_bytes.clone());
        fetcher.insert(OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL, signer.sign(&rev_bytes, &tc_rev).into_bytes());
        let err = core
            .check_official_plugin_registry_with(&fetcher, &signer.pub_text, expired_now, &PluginCancel::new())
            .unwrap_err();
        assert_eq!(err.code(), "official_registry_expired");
    }

    #[test]
    fn startup_check_respects_opt_in_and_emergency_revocation_disables_permission_and_nodes_keeping_files() {
        let (dir, core) = test_core();
        let signer = EphemeralSigner::new();
        let now: Timestamp = "2026-12-27T12:00:00Z".parse().unwrap();
        let exp = "2027-01-10T12:00:00Z";

        // Install v1 locally and enable a plugin node in a saved workflow.
        let (_raw1, pkg1) = build_archive(
            dir.path(),
            "org.astarot.official.sample",
            "1.0.0",
            b"#!/bin/sh\necho '{\"text\":\"v1\"}'\n",
        );
        let (raw2, pkg2) = build_archive(
            dir.path(),
            "org.astarot.official.sample",
            "2.0.0",
            b"#!/bin/sh\necho '{\"text\":\"v2\"}'\n",
        );
        let installed = core.install_plugin(&pkg1.candidate, None).unwrap();
        assert!(core.check_plugin(&installed.entry).is_ok());

        // Wire a saved workflow with an enabled plugin node referencing v1.
        let mut draft = core.default_project().duplicate("RevokeTest".into());
        let plugin_node_id = draft.graph.add_node("core.plugin", [100, 200]).unwrap();
        let out = draft.graph.add_node("core.file.srt", [400, 200]).unwrap();
        draft.graph.connect_ports("in.chat", "text", &plugin_node_id, "text").unwrap();
        draft.graph.connect_ports(&plugin_node_id, "text", &out, "text").unwrap();
        installed.entry.bind(&mut draft, &plugin_node_id).unwrap();
        core.enable_plugin(&mut draft, &plugin_node_id).unwrap();
        let saved = core.save_project(draft).unwrap();
        assert!(saved.graph.node_is_enabled_in_graph(&plugin_node_id));

        let pkg2_url = "https://github.com/kein5/astarot-plugin-registry/releases/download/v2/sample.astarot-plugin";
        let index_bytes = serde_json::to_vec(&CatalogDocument {
            schema_version: 1,
            catalog_name: "ASTAROT Official Plugin Registry".into(),
            generated_at: "2026-12-27T00:00:00Z".into(),
            seq: Some(2),
            expires_at: Some(exp.into()),
            plugins: vec![CatalogPluginEntry {
                id: "org.astarot.official.sample".into(),
                name: "Official Sample".into(),
                version: "2.0.0".into(),
                summary: "Updated version".into(),
                publisher: "ASTAROT Project".into(),
                repository: "https://github.com/kein5/astarot".into(),
                license: "MIT".into(),
                license_url: "https://spdx.org/licenses/MIT.html".into(),
                restrictions: Vec::new(),
                protocol: 2,
                kind: "text.final".into(),
                capabilities: vec!["text.final".into()],
                official: true,
                nodes: vec![CatalogNodeSpec {
                    id: "clean".into(),
                    name: "Clean".into(),
                    description: "Clean".into(),
                    kind: "text.final".into(),
                }],
                packages: vec![CatalogPackageSpec {
                    os: std::env::consts::OS.into(),
                    arch: std::env::consts::ARCH.into(),
                    url: pkg2_url.into(),
                    archive_sha256: pkg2.archive_sha256.clone(),
                    archive_bytes: pkg2.archive_bytes,
                    unpacked_bytes: pkg2.candidate.total_bytes(),
                    program: pkg2.candidate.manifest.program.clone(),
                    program_sha256: pkg2.candidate.sha256.clone(),
                    files: Vec::new(),
                }],
            }],
        })
        .unwrap();

        // Revocation list marks v1's SHA-256 as `revoked` (emergency revocation) and v2 as `yanked`!
        let rev_bytes = serde_json::to_vec(&RevocationDocument {
            schema_version: 1,
            generated_at: "2026-12-27T00:00:00Z".into(),
            seq: 2,
            expires_at: exp.into(),
            entries: vec![
                RevocationEntry {
                    plugin_id: "org.astarot.official.sample".into(),
                    version: Some("1.0.0".into()),
                    sha256: Some(installed.entry.sha256.clone()),
                    severity: RevocationSeverity::Revoked,
                    reason: "Critical vulnerability in v1.0.0".into(),
                    issued_at: "2026-12-27T01:00:00Z".into(),
                    replacement_id: None,
                },
                RevocationEntry {
                    plugin_id: "org.astarot.official.sample".into(),
                    version: Some("2.0.0".into()),
                    sha256: Some(pkg2.archive_sha256.clone()),
                    severity: RevocationSeverity::Yanked,
                    reason: "Packaging bug in v2.0.0".into(),
                    issued_at: "2026-12-27T02:00:00Z".into(),
                    replacement_id: None,
                },
            ],
        })
        .unwrap();

        let fetcher = MapFetcher::new();
        fetcher.insert(OFFICIAL_REGISTRY_INDEX_URL, index_bytes.clone());
        fetcher.insert(
            OFFICIAL_REGISTRY_INDEX_SIG_URL,
            signer.sign(&index_bytes, &format!("timestamp:1798372800\tfile:index.json\tseq:2\texpires_at:{exp}")).into_bytes(),
        );
        fetcher.insert(OFFICIAL_REGISTRY_REVOCATIONS_URL, rev_bytes.clone());
        fetcher.insert(
            OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL,
            signer.sign(&rev_bytes, &format!("timestamp:1798372800\tfile:revocations.json\tseq:2\texpires_at:{exp}")).into_bytes(),
        );
        fetcher.insert(pkg2_url, raw2);

        // 1. With CHECK_SOFTWARE_UPDATES = false -> startup check does ZERO network calls.
        core.config()
            .set(keys::CHECK_SOFTWARE_UPDATES.name(), serde_json::Value::Bool(false))
            .unwrap();
        let none = core
            .startup_check_official_plugin_registry_with(&fetcher, &signer.pub_text, now, &PluginCancel::new())
            .unwrap();
        assert!(none.is_none());
        assert_eq!(fetcher.total_hits.load(Ordering::SeqCst), 0);

        // 2. Turn CHECK_SOFTWARE_UPDATES = true -> fetches signed metadata only (0 archive downloads)
        //    and enforces emergency revocation automatically!
        core.config()
            .set(keys::CHECK_SOFTWARE_UPDATES.name(), serde_json::Value::Bool(true))
            .unwrap();
        let checked = core
            .startup_check_official_plugin_registry_with(&fetcher, &signer.pub_text, now, &PluginCancel::new())
            .unwrap()
            .expect("opt-in enabled must run check");
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);
        assert_eq!(checked.enforcement.revoked_plugins, vec!["org.astarot.official.sample"]);
        assert_eq!(checked.enforcement.disabled_workflow_nodes, vec![(saved.id, plugin_node_id.clone())]);

        // Local permission is revoked; blind re-allow is refused; files stay on disk!
        assert!(matches!(
            core.check_plugin(&installed.entry),
            Err(Refusal::Revoked(ref r)) if r.contains("Critical vulnerability")
        ));
        assert!(core.allow_plugin(&installed.entry).is_err());
        let copy_exe = core
            .plugin_root()
            .join(&installed.entry.installation)
            .join("plugin.exe");
        assert!(copy_exe.is_file(), "emergency revocation must NOT delete plugin files on disk");

        // Saved workflow node is now turned OFF.
        let reloaded = core.saved_projects().into_iter().find(|p| p.id == saved.id).unwrap();
        assert!(
            !reloaded.graph.node_is_enabled_in_graph(&plugin_node_id),
            "revoked plugin workflow node must be turned off automatically"
        );

        // 3. Attempting to download yanked v2.0.0 fails with plugin_version_revoked and 0 archive hits.
        let offer_v2 = checked.snapshot.offers[0].clone();
        let req = PluginDownloadRequest::from_approved_offer(&offer_v2, Some(&installed.entry));
        let err = core
            .download_and_install_plugin_with(&req, &fetcher, Some(&OFFICIAL_PACKAGE_HOSTS), &PluginCancel::new())
            .unwrap_err();
        assert_eq!(err.code(), "plugin_version_revoked");
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);
    }
}
