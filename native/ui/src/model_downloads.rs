//! Downloading and applying a model: the review that shows what it is and asks for consent,
//! the download it starts, and applying a downloaded model to the settings.
//!
//! A model is downloaded only after its license and size were shown and the user agreed
//! (`AGENTS.md`, "User actions and consent"; `docs/internals/model-downloads.md`). The rules are
//! the shipping app's (`catalogCard.tsx`, `ModelDownloads.tsx`, `modelRestrictions.ts`,
//! `downloadWorkflow.ts`):
//!
//! - The review lists each file with its license and size, what the license restricts, what
//!   the download connects to, and in a fold the provider, the pages, where it is saved and
//!   each file's exact size. Downloading a speech recognition model while no VAD model is set
//!   reviews Silero VAD under the same consent and checks local files or downloads it afterwards.
//! - It starts only once the consent is ticked, and one more box for each restriction of the
//!   license. A restriction this screen has no words for can never be acknowledged, so such a
//!   model cannot be downloaded here.
//! - The consent is for one review: every box is cleared each time the review opens, and it is
//!   recorded nowhere. It is given for the catalog version that was shown; the core refuses a
//!   start with another one.
//! - Nothing here starts a download but the review's Start. Drawing the list only reads the
//!   catalog and the state.
//! - A download can be cancelled while it runs. One that failed says why, and is started
//!   again through a new review.
//! - A model already on this PC is verified (`/run/check_model_download`) and applied
//!   (`/run/apply_model_download`) without asking for consent again or reaching the network.
//!   Applying checks the saved setting against `expected` and refuses while the target runs.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::{Duration, Instant};

pub(crate) mod catalog_view;
pub(crate) mod choices;
mod recommendations;

use astarot_i18n::keys::{model_catalog, model_downloads as text};
use astarot_i18n::keys::cpui::settings::translation::APPLYING;
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::Ui;
use segal_cpui::{FieldWork, ReadoutTone, SegalTheme, dialog, fold, progress};
use serde_json::{Value, json};

use astarot_core::config::{Config, keys};
use astarot_core::controller::speech::usable_gguf;
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{
    ApplyModelDownloadRequest, CancelModelDownloadRequest, FromRequest, HardwareRefreshRequest,
    ModelCatalogRequest, StartModelDownloadRequest,
};

use crate::bundled_asr_proposal::{BundledAsrProposal, is_external_asr_server};
use crate::core_link::{CoreLink, RequestId, RequestSlot};
use crate::feature_switches::Feature;
use crate::model_hardware::{self, Hardware, Needs, Reason, Warning};
use crate::fetch_flow::{self, Fetch, review_buttons, review_in};
pub use crate::fetch_flow::{POLL_EVERY, REQUEST_WAIT};

/// The restrictions the review has words for (`model_downloads.restriction.<kind>`).
pub const RESTRICTIONS: [&str; 7] = [
    "non_commercial",
    "gemma_terms",
    "no_voice_conversion",
    "personal_non_commercial",
    "company_use_needs_permission",
    "commercial_use_needs_permission",
    "no_audio_works",
];
/// The restrictions that come from a VOICEVOX character's terms: their words name the
/// characters.
const CHARACTER_RESTRICTIONS: [&str; 5] = [
    "no_voice_conversion",
    "personal_non_commercial",
    "company_use_needs_permission",
    "commercial_use_needs_permission",
    "no_audio_works",
];

const KIB: f64 = 1024.0;
const MIB: f64 = KIB * 1024.0;
const GIB: f64 = MIB * 1024.0;

/// A part of a size in the unit of the whole, so a download's progress and its total read
/// alike (`sizeOf` of the shipping UI).
pub fn size_of(value: u64, whole: u64) -> String {
    let whole = whole as f64;
    let (unit, name, digits) = if whole < MIB {
        (KIB, "KiB", 1)
    } else if whole < 0.05 * GIB {
        (MIB, "MiB", 1)
    } else {
        (GIB, "GiB", 2)
    };
    format!("{:.*} {name}", digits, value as f64 / unit)
}

/// A file's size.
pub fn file_size(value: u64) -> String {
    size_of(value, value)
}

/// A byte count with its thousands separated, as the review's breakdown shows it.
pub(crate) fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// One character of a VOICEVOX voice pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    pub name: String,
    pub restrictions: Vec<String>,
}

/// One model of the catalog (`/get/data/model_download_catalog`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    recommended_for: Vec<String>,
    stronger: Vec<String>,
    speech_name: String,
    default_file: bool,
    /// Whether a recognition model tells the language itself.
    pub(crate) detects: bool,
    /// The languages a recognition model takes, by their codes; none where they are not known.
    pub(crate) languages: Vec<String>,
    pub talk_ai_languages: Vec<String>,
    pub target: String,
    pub total_bytes: u64,
    pub provider: String,
    pub license: String,
    /// The pages of the license and the terms.
    pub licenses: Vec<String>,
    /// The places the files come from.
    pub sources: Vec<String>,
    pub destination: String,
    pub notice: String,
    /// Each file and its size in bytes.
    pub artifacts: Vec<(String, u64)>,
    /// What the license restricts, by kind.
    pub restrictions: Vec<String>,
    pub voices: Vec<Voice>,
    /// What its card and its measurement say it needs, for the hardware warning.
    pub needs: Needs,
}

fn text_of(value: &Value, name: &str) -> String {
    value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn texts_of(value: &Value, name: &str) -> Vec<String> {
    value
        .get(name)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

impl CatalogModel {
    fn parse(value: &Value) -> Option<Self> {
        let id = value.get("id")?.as_str()?.to_owned();
        let mut sources = texts_of(value, "sources");
        if sources.is_empty() {
            sources.extend(value.get("source").and_then(Value::as_str).map(str::to_owned));
        }
        // Kept once each and in the catalog's order. An unknown kind is kept too, so that it is
        // shown and holds the download back, and is not dropped unseen.
        let mut restrictions: Vec<String> = Vec::new();
        for kind in texts_of(value, "restrictions") {
            if !restrictions.contains(&kind) {
                restrictions.push(kind);
            }
        }
        let artifacts = value
            .get("artifacts")
            .and_then(Value::as_array)
            .map(|files| {
                files
                    .iter()
                    .map(|file| (text_of(file, "filename"), file.get("size").and_then(Value::as_u64).unwrap_or(0)))
                    .collect()
            })
            .unwrap_or_default();
        let voices = value
            .get("voices")
            .and_then(Value::as_array)
            .map(|voices| {
                voices
                    .iter()
                    .filter_map(|voice| {
                        let name = voice.get("name")?.as_str()?.to_owned();
                        Some(Voice { name, restrictions: texts_of(voice, "restrictions") })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            name: text_of(value, "name"),
            recommended_for: texts_of(&value["profile"], "recommended_for"),
            stronger: texts_of(&value["profile"], "stronger"),
            speech_name: value["speech"]["name"].as_str().unwrap_or_else(|| value["profile"]["name"].as_str().unwrap_or_default()).to_owned(),
            default_file: value["speech"]["default"] != false,
            detects: value["speech"]["detects"] == true,
            languages: texts_of(&value["speech"], "languages"),
            talk_ai_languages: if value["speech"]["default"] == false {
                Vec::new()
            } else {
                texts_of(&value["profile"], "talk_ai")
            },
            target: text_of(value, "target"),
            total_bytes: value.get("total_bytes").and_then(Value::as_u64).unwrap_or(0),
            provider: text_of(value, "provider"),
            license: text_of(value, "license"),
            licenses: texts_of(value, "licenses"),
            sources,
            destination: text_of(value, "destination"),
            notice: text_of(value, "notice"),
            artifacts,
            restrictions,
            voices,
            needs: Needs::parse(value),
            id,
        })
    }

    /// One line of the review: the name, the license and the size.
    pub fn summary(&self) -> String {
        [self.name.clone(), self.license.clone(), file_size(self.total_bytes)]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// The characters whose terms carry `kind`, in the pack's order.
    fn characters_with(&self, kind: &str) -> Vec<&str> {
        self.voices
            .iter()
            .filter(|voice| voice.restrictions.iter().any(|carried| carried == kind))
            .map(|voice| voice.name.as_str())
            .collect()
    }

    /// The words of a restriction's sentence `part` (`title`, `note` or `acknowledge`), with the
    /// license and, for a character's terms, the characters it names. None for a kind this
    /// screen has no words for.
    fn restriction_words(&self, kind: &str, part: &str) -> Option<String> {
        let key = Key::find(&format!("model_downloads.restriction.{kind}.{part}"))?;
        let mut message = key.message();
        for variable in key.variables() {
            let value = match *variable {
                "license" => self.license.clone(),
                "names" if CHARACTER_RESTRICTIONS.contains(&kind) => {
                    self.characters_with(kind).join(&tr!(astarot_i18n::keys::companion::LIST_SEPARATOR).to_string())
                }
                _ => String::new(),
            };
            message = message.arg(*variable, value);
        }
        Some(message.to_string())
    }
}

/// Whether the review may start: the consent, and every restriction ticked. A kind this screen
/// has no words for cannot be acknowledged.
pub fn can_start(model: &CatalogModel, consent: bool, acknowledged: &BTreeSet<String>) -> bool {
    consent && model.restrictions.iter().all(|kind| RESTRICTIONS.contains(&kind.as_str()) && acknowledged.contains(kind))
}

/// The body of `/run/start_model_download` for the model shown in the review: the catalog
/// version the user saw and the restrictions the user ticked. A model without restrictions
/// sends no `acknowledged`.
pub fn start_request(model: &CatalogModel, catalog_version: &str, acknowledged: &BTreeSet<String>) -> Value {
    let mut request = json!({ "id": model.id, "consent": true, "catalog_version": catalog_version });
    if !model.restrictions.is_empty() {
        let ticked: Vec<&String> = model.restrictions.iter().filter(|kind| acknowledged.contains(*kind)).collect();
        request["acknowledged"] = json!(ticked);
    }
    request
}

/// A download, a check or a verification that runs or ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub job_id: String,
    pub action: String,
    pub phase: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub paths: HashMap<String, String>,
    pub error_code: Option<String>,
}

impl Job {
    fn parse(value: &Value) -> Option<Self> {
        let paths = value
            .get("paths")
            .and_then(Value::as_object)
            .map(|map| map.iter().filter_map(|(role, path)| Some((role.clone(), path.as_str()?.to_owned()))).collect())
            .unwrap_or_default();
        Some(Self {
            job_id: value.get("job_id")?.as_str()?.to_owned(),
            action: text_of(value, "action"),
            phase: text_of(value, "phase"),
            received_bytes: value.get("received_bytes").and_then(Value::as_u64).unwrap_or(0),
            total_bytes: value.get("total_bytes").and_then(Value::as_u64).unwrap_or(0),
            paths,
            error_code: value.get("error_code").and_then(Value::as_str).filter(|code| !code.is_empty()).map(str::to_owned),
        })
    }

    /// Whether it still runs, so it can be cancelled and its state is read again.
    pub fn is_active(&self) -> bool {
        matches!(self.phase.as_str(), "queued" | "downloading" | "verifying" | "cancelling")
    }

    /// Whether it is a download whose files are still coming.
    fn brings_files(&self) -> bool {
        self.action == "download" && matches!(self.phase.as_str(), "queued" | "downloading")
    }

    /// The phase in words, with how much has come while it runs.
    pub fn words(&self) -> String {
        let verify = (self.action == "verify").then(|| Key::find(&format!("model_downloads.verify.phase_{}", self.phase))).flatten();
        let phase = verify
            .or_else(|| Key::find(&format!("model_downloads.phase_{}", self.phase)))
            .filter(|key| key.variables().is_empty())
            .map_or_else(|| self.phase.clone(), |key| key.to_string());
        if self.is_active() {
            let (received, total) = (size_of(self.received_bytes, self.total_bytes), file_size(self.total_bytes));
            if self.total_bytes == 0 {
                return format!("{phase} · {}", file_size(self.received_bytes));
            }
            let percent = (100. * self.received_bytes as f64 / self.total_bytes as f64).min(100.);
            let amount = received.split_whitespace().next().unwrap_or_default();
            format!("{phase} · {percent:.0}% · {amount} / {total}")
        } else {
            phase
        }
    }

    /// Why it failed, in the words of its code.
    pub fn error_words(&self) -> Option<String> {
        self.error_code.as_deref().map(error_words)
    }

    fn tone(&self) -> ReadoutTone {
        match self.phase.as_str() {
            "ready" | "verified" | "applied" => ReadoutTone::Active,
            "failed" => ReadoutTone::Failed,
            _ => ReadoutTone::Info,
        }
    }
}

/// A refusal or a failure in words: the code's own (`model_downloads.errors.<code>`), or the
/// code itself for one this screen does not know.
pub fn error_words(code: &str) -> String {
    Key::find(&format!("model_downloads.errors.{code}"))
        .filter(|key| key.variables().is_empty())
        .map_or_else(|| code.to_owned(), |key| key.to_string())
}

/// What a catalog model's row shows: running, unreadable, verified but not applied, in use,
/// downloaded, or not downloaded yet (`modelCatalog.ts` `downloadStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelStatus {
    Working,
    Unreadable,
    Ready,
    InUse,
    InUseMic,
    InUseSpeaker,
    InUseBoth,
    Downloaded,
    NotDownloaded,
}

impl ModelStatus {
    pub fn is_in_use(self) -> bool {
        matches!(self, Self::InUse | Self::InUseMic | Self::InUseSpeaker | Self::InUseBoth)
    }

    pub fn is_obtained(self) -> bool {
        matches!(self, Self::Ready | Self::InUse | Self::InUseMic | Self::InUseSpeaker | Self::InUseBoth | Self::Downloaded)
    }

    fn key(self) -> Option<Key> {
        use model_catalog::status;
        match self {
            Self::Working => Some(status::WORKING),
            Self::Unreadable => Some(status::UNREADABLE),
            Self::Ready => Some(status::DOWNLOADED),
            Self::InUse => Some(status::IN_USE),
            Self::InUseMic => Some(status::IN_USE_MIC),
            Self::InUseSpeaker => Some(status::IN_USE_SPEAKER),
            Self::InUseBoth => Some(status::IN_USE_BOTH),
            Self::Downloaded => Some(status::DOWNLOADED),
            Self::NotDownloaded => None,
        }
    }

    fn tone(self) -> ReadoutTone {
        match self {
            Self::InUse | Self::InUseMic | Self::InUseSpeaker | Self::InUseBoth => ReadoutTone::Active,
            Self::Unreadable => ReadoutTone::Warning,
            _ => ReadoutTone::Info,
        }
    }
}

/// What the settings currently hold for a target, sent as `expected` in `/run/apply_model_download`.
/// `speaker` is true when applying an `asr` model for Listening (`listening_model`).
/// Returns `None` for targets that have no apply step (`ocr`, `voicevox`, unknown targets).
pub fn expected_of(config: &Config, target: &str, speaker: bool) -> Option<Value> {
    if speaker {
        let saved = config.get("SPEECH_SERVER_SETTINGS");
        let path = saved["profiles"]["asr"]["listening_model"].as_str()?;
        return (target == "asr").then(|| json!({ "model": path }));
    }
    crate::user_models::expected_of(config, target)
}

/// Whether `SPEECH_SERVER_SETTINGS.profiles.asr.<field>` is currently empty.
fn asr_field_empty(config: &Config, field: &str) -> bool {
    config
        .get("SPEECH_SERVER_SETTINGS")
        .get("profiles")
        .and_then(|profiles| profiles.get("asr"))
        .and_then(|asr| asr.get(field))
        .and_then(Value::as_str)
        .is_none_or(|path| path.trim().is_empty())
}

/// What the rows of a catalog asked for in this frame.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RowAction {
    pub review: Option<String>,
    pub cancel: Option<String>,
    /// `(model_id, speaker)`: apply a downloaded or verified model (`speaker == true` sets
    /// Listening's own recognition model).
    pub apply: Option<(String, bool)>,
}

impl RowAction {
    pub fn merge(&mut self, other: Self) {
        self.review = self.review.take().or(other.review);
        self.cancel = self.cancel.take().or(other.cancel);
        self.apply = self.apply.take().or(other.apply);
    }
}

/// A check or download whose ready job will be applied automatically once verified.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingApply {
    /// The user chose an installed model, possibly requiring a local check.
    explicit: bool,
    id: String,
    target: String,
    speaker: bool,
    retry_if_busy: bool,
    /// The job id bound once the core accepts the check/download; None while the request is in flight.
    job_id: Option<String>,
    expected: Value,
}

impl PendingApply {
    fn automatic_vad(&self) -> bool {
        !self.explicit && self.target == "vad"
    }

    fn destination(&self) -> &str {
        if self.speaker { "asr_listening" } else { &self.target }
    }
}

/// A Silero VAD model reviewed alongside an ASR model to be checked or downloaded and applied once
/// the ASR model's download finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CompanionVad {
    after_model: String,
    asr_settled: bool,
    vad_id: String,
    // A review that offered only a local check cannot authorize a later download.
    check_only: bool,
    attempts: u8,
    catalog_version: String,
    job_id: Option<String>,
}

// A progress timeout releases the controls, but does not revoke an accepted selection.
struct PausedSelection {
    replacements: BTreeSet<RequestId>,
    refreshed: bool,
    pending: Option<PendingApply>,
    companion: Option<CompanionVad>,
}

// A reviewed download or a local VAD check covered by the same ASR consent.
struct LateStart {
    request: RequestId,
    slot: RequestSlot,
    model: String,
    pending: Option<PendingApply>,
    companion: Option<CompanionVad>,
}

#[derive(Clone)]
struct ApplyRetry {
    expected: Value,
    id: String,
    job_id: String,
    target: String,
    companion: Option<CompanionVad>,
}

struct Followup {
    companion: Option<CompanionVad>,
    pending: Option<PendingApply>,
}

struct ApplyResult {
    request: RequestId,
    failure: Option<(String, String)>,
}

enum Refusal {
    Progress,
    Code(String),
    // The same model and job can be retried before an earlier reply arrives.
    Unconfirmed(RequestId),
}

// An apply may finish after the UI has released its controls. Keep its own
// reply and the VAD consent tied to that request, independent of later jobs.
struct ApplyRequest {
    expected: Value,
    destination: String,
    request_id: RequestId,
    id: String,
    job_id: String,
    slot: RequestSlot,
    sent: Instant,
    expired: bool,
    retry_if_busy: bool,
    companion: Option<CompanionVad>,
}

impl ApplyRequest {
    fn expire(&mut self, now: Instant) -> bool {
        if self.expired || now.saturating_duration_since(self.sent) < REQUEST_WAIT {
            return false;
        }
        self.expired = true;
        true
    }
}

/// The review that is open: the model, the catalog version it was opened with, and what is
/// ticked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Review {
    model: String,
    catalog_version: String,
    consent: bool,
    acknowledged: BTreeSet<String>,
    /// Whether this download should auto-apply once verified.
    auto_apply: Option<Value>,
    /// A Silero VAD model reviewed under the same consent when downloading an ASR model with no VAD set.
    companion_vad: Option<CompanionVad>,
    /// A link that could not be opened, shown to be copied.
    link_error: Option<String>,
}

/// What the list asks its host to do this frame; nothing is done by the list itself.
pub(crate) const REVIEW_DIALOG: &str = "model-download-review";
/// The question before a download is stopped.
pub(crate) const CANCEL_DIALOG: &str = "cancel-model-download";
/// A gap between two looks this long means the list was not shown in between.
const SHOWN_AGAIN: Duration = Duration::from_secs(1);

/// The model downloads over a [`CoreLink`]: the catalog, the state, the review, its start, and
/// applying downloaded models.
#[derive(Default)]
pub struct ModelDownloads {
    catalog_visible: bool,
    more_pages: usize,
    catalog_version: String,
    models: Vec<CatalogModel>,
    jobs: HashMap<String, Job>,
    // Resolve aliases once per state snapshot, not on every frame.
    resolved: std::cell::RefCell<HashMap<String, Option<std::path::PathBuf>>>,
    /// Verified models on this PC: `id -> { role: path }`.
    downloaded: Option<HashMap<String, HashMap<String, String>>>,
    /// Files the server could not read or the core found damaged during apply.
    unreadable: BTreeSet<String>,
    /// The reads, and the start, check, apply or cancel on its way.
    fetch: Fetch,
    // Cancellation must not discard the apply reply while the core rechecks a file.
    cancellation: Fetch,
    cancelling_job: Option<(String, String)>,
    // Retry the newest checked model first. Earlier choices remain until an apply succeeds.
    paused: Vec<PausedSelection>,
    released_job: Option<(String, String)>,
    // Per settings field, keep only the newest completed request's outcome.
    apply_results: HashMap<String, ApplyResult>,
    superseded_starts: BTreeSet<String>,
    start_error: Option<String>,
    interrupted: bool,
    review: Option<Review>,
    cancel_target: Option<(String, String)>,
    breakdown_open: bool,
    /// What the core refused of the last start, check, apply or cancel, by its code.
    refusal: Option<Refusal>,
    /// A check or download waiting to be applied once its job reaches `ready`.
    pending_apply: Option<PendingApply>,
    applying: Vec<ApplyRequest>,
    // A same-size file can fail verification even when the catalog still lists it.
    damaged: HashMap<String, String>,
    /// A companion Silero VAD waiting to start after an ASR download settles.
    companion_vad: Option<CompanionVad>,
    // A late ASR reply owns its reviewed VAD independently of the current start.
    followups: VecDeque<Followup>,
    // A refused automatic apply can retry only its own verified job.
    apply_retries: VecDeque<ApplyRetry>,
    apply_read: Option<ApplyRetry>,
    /// A companion VAD whose start or check request is currently in flight.
    starting_companion: Option<CompanionVad>,
    /// After a busy refusal, only a fresh read can allow another attempt.
    retry_read: RequestSlot,
    retry_sent: Option<Instant>,
    late_starts: Vec<LateStart>,
    engine_selection_failed: bool,
    /// Why a companion VAD could not be started: `(after_model, error_code)`.
    companion_error: Option<(String, String)>,
    /// What the hardware probe measured, and its reads.
    hardware: Hardware,
    hardware_read: RequestSlot,
    hardware_refresh: RequestSlot,
    hardware_asked: Option<Instant>,
    /// Whether a probe was asked for because none had run: once a list.
    hardware_started: bool,
    /// Whether the read under way was sent before the probe was asked to measure again.
    hardware_read_stale: bool,
    /// When the list last looked: a gap means it is shown anew.
    hardware_polled_at: Option<Instant>,
    /// Where each target's engine runs (`auto`, `cpu`, `gpu` or a device's name), and the local
    /// translation's own device setting ([`Self::use_devices`]).
    device_modes: HashMap<String, String>,
    translation_device: Value,
    /// The uses that take a model of one's own, from the catalog's kinds.
    uses: Vec<crate::user_models::Use>,
    /// Proposal to switch to the bundled ASR server after applying an ASR model while external.
    bundled_proposal: BundledAsrProposal,
    /// The model card most recently reviewed, downloaded or applied, preferred as a scroll anchor
    /// while it stays visible in the viewport.
    anchor_model: Option<String>,
    /// Card container responses recorded during the current pass's `show_rows` calls.
    scroll_anchors: Vec<(cpui::Response, bool)>,
    /// Filter, search, infinite-scroll, and list-expansion state of the redesigned catalog.
    catalog_view: catalog_view::CatalogViewState,
}

impl ModelDownloads {
    pub fn new() -> Self {
        Self::default()
    }

    /// The catalog's models, in its order.
    pub fn models(&self) -> &[CatalogModel] {
        &self.models
    }

    pub fn job(&self, id: &str) -> Option<&Job> {
        self.jobs.get(id)
    }

    // A ready job can outlive its files. Use job paths only until the core sends an inventory.
    fn downloaded_paths(&self, id: &str) -> Option<&HashMap<String, String>> {
        match &self.downloaded {
            Some(files) => files.get(id),
            None => self.jobs.get(id).filter(|job| job.phase == "ready").map(|job| &job.paths),
        }
    }

    /// Whether the model's files are on this PC.
    pub fn is_downloaded(&self, id: &str) -> bool {
        self.downloaded_paths(id).is_some()
    }

    /// The path of a downloaded file by role.
    pub fn downloaded_path(&self, id: &str, role: &str) -> Option<&str> {
        self.downloaded_paths(id)?.get(role).map(String::as_str)
    }

    fn unusable(&self, id: &str) -> bool {
        self.unreadable.contains(id) || self.damaged.get(id).is_some_and(|bad| {
            self.jobs.get(id).is_none_or(|job| job.job_id == *bad || !matches!(job.phase.as_str(), "ready" | "applied"))
        })
    }

    /// The catalog models of `target` whose files are on this PC and not marked unreadable.
    pub fn downloaded_models(&self, target: &str) -> Vec<&CatalogModel> {
        self.models
            .iter()
            .filter(|model| model.target == target && self.downloaded_path(&model.id, "model").is_some() && !self.unusable(&model.id))
            .collect()
    }

    // Display only. The core must still compare the exact reviewed setting.
    fn same_file(&self, saved: &str, downloaded: &str) -> bool {
        if saved == downloaded { return true; }
        if saved.is_empty() || downloaded.is_empty() { return false; }
        let mut paths = self.resolved.borrow_mut();
        for path in [saved, downloaded] {
            if !paths.contains_key(path) {
                let expanded = astarot_core::controller::speech::expand_model_path(path);
                paths.insert(path.to_owned(), std::fs::canonicalize(expanded).ok());
            }
        }
        paths[saved].is_some() && paths[saved] == paths[downloaded]
    }

    /// Finds the catalog model of `target` whose downloaded model file matches `path`.
    pub fn find_by_path(&self, target: &str, path: &str) -> Option<&CatalogModel> {
        if path.is_empty() {
            return None;
        }
        self.downloaded_models(target).into_iter().find(|model| self.downloaded_path(&model.id, "model").is_some_and(|file| self.same_file(path, file)))
    }

    fn released_job_active(&self) -> bool {
        self.released_job.as_ref().is_some_and(|(id, key)| {
            self.jobs.get(id).is_some_and(|job| job.job_id == *key && job.is_active())
        })
    }

    fn queued_followup(&self) -> bool {
        !self.followups.is_empty() || !self.apply_retries.is_empty()
    }

    /// Whether a start, check, apply or cancel waits for its answer, or a download/check runs.
    pub fn is_busy(&self) -> bool {
        self.fetch.is_pending() || self.cancellation.is_pending() || self.pending_apply.is_some()
            || self.applying.iter().any(|apply| !apply.expired)
            || self.starting_companion.is_some() || self.companion_vad.is_some() || self.apply_read.is_some()
            || (self.queued_followup() && !self.released_job_active())
            || self.jobs.iter().any(|(id, job)| {
                job.is_active()
                    && !self.released_job.as_ref().is_some_and(|(model, key)| model == id && *key == job.job_id)
                    && !self.applying.iter().any(|apply| apply.expired && apply.id == *id && apply.job_id == job.job_id)
            })
    }

    /// A job whose progress stalled can still be writing its partial file.
    pub(crate) fn busy_on_exit(&self) -> bool {
        self.is_busy() || self.jobs.values().any(Job::is_active)
    }

    /// Whether a download, check, apply or companion VAD step is still in progress and should keep
    /// being polled even while the user views another page.
    pub fn has_workflow(&self) -> bool {
        self.is_busy() || !self.paused.is_empty() || self.queued_followup() || !self.applying.is_empty()
            || !self.late_starts.is_empty() || self.fetch.awaiting_late_reply() || self.cancellation.awaiting_late_reply()
            || self.bundled_proposal.is_switching()
    }

    /// Assigns a distinct dialog key for this owner's bundled-server proposal dialog.
    pub fn with_proposal_key(mut self, key: &'static str) -> Self {
        self.bundled_proposal = BundledAsrProposal::with_key(key);
        self
    }

    /// Proposal to switch to the bundled ASR server after applying an ASR model while external.
    pub fn bundled_proposal(&self) -> &BundledAsrProposal {
        &self.bundled_proposal
    }

    /// Mutable access to the bundled ASR server proposal state.
    pub fn bundled_proposal_mut(&mut self) -> &mut BundledAsrProposal {
        &mut self.bundled_proposal
    }

    /// What the user waits for while [`Self::is_busy`]. A model is applied by itself after its
    /// download, which can take many minutes.
    pub(crate) fn waits_for(&self) -> Key {
        if self.jobs.values().any(Job::brings_files) { text::PHASE_DOWNLOADING } else { APPLYING }
    }

    /// Whether the files that `pending` applies are still coming. Their check, and the apply after
    /// it, wait until they are here.
    fn awaits_files(&self, pending: &PendingApply) -> bool {
        match &pending.job_id {
            Some(job_id) => self.jobs.get(&pending.id).is_some_and(|job| job.job_id == *job_id && job.brings_files()),
            // The answer to the request names its job. What is here already was sent to be checked.
            None => !pending.explicit && !self.is_downloaded(&pending.id),
        }
    }

    /// What the field that `destination` fills shows while [`Self::is_busy`]: a model of its own on
    /// its way, with how much of it has come, or that it waits for another one.
    pub(crate) fn field_work(&self, destination: &str) -> Option<FieldWork> {
        if !self.is_busy() {
            return None;
        }
        let kind = if destination == "asr_listening" { "asr" } else { destination };
        // Where an apply waits for a download, it knows better which field that one is for.
        let fills = |id: &str| match self.pending_apply.as_ref().filter(|pending| pending.id == id) {
            Some(pending) => pending.destination() == destination,
            None => destination == kind && self.models.iter().any(|model| model.id == id && model.target == kind),
        };
        let coming = self.jobs.iter().find(|(id, job)| {
            job.action == "download" && matches!(job.phase.as_str(), "queued" | "downloading") && fills(id)
        });
        let work = |words: Key, own| FieldWork { words: words.to_string(), fraction: None, with_amount: None, own };
        let Some((_, job)) = coming else {
            return Some(if self.coming(destination) { work(APPLYING, true) } else { work(self.waits_for(), false) });
        };
        let mut work = work(text::PHASE_DOWNLOADING, true);
        if job.total_bytes > 0 {
            let part = (job.received_bytes as f64 / job.total_bytes as f64).clamp(0.0, 1.0);
            work.fraction = Some(part as f32);
            // Down to the whole percent: 100% is a download that is done.
            work.with_amount = Some(tr!(text::PHASE_PERCENT, words = &work.words, percent = (part * 100.0) as u32).to_string());
        }
        Some(work)
    }

    /// Whether the apply was sent and its reply has yet to be consumed.
    pub fn is_applying(&self, id: &str) -> bool {
        self.applying.iter().any(|apply| apply.id == id)
    }

    /// Whether a model of Mic input is being checked or applied, which its start waits for. Both
    /// are asynchronous. Until the reply arrives the server would still read the previous model's
    /// path. The download before them can take many minutes and changes nothing yet, so the start
    /// does not wait for it (decided on 2026-12-24).
    pub(crate) fn mic_model_changing(&self) -> bool {
        let affects_mic = |target: &str| matches!(target, "asr" | "vad");
        self.pending_apply.as_ref().is_some_and(|p| affects_mic(p.destination()) && !self.awaits_files(p))
            || self.applying.iter().any(|a| !a.expired && affects_mic(&a.destination))
    }

    /// Whether a step the user already agreed to fills the settings field of `target`. Silero VAD's
    /// also comes with a recognizer, until its own download starts.
    pub(crate) fn coming(&self, target: &str) -> bool {
        // Another list can cancel the job. The step that waits for it here goes once the job has ended.
        let kept = |id: &str| self.jobs.get(id).is_none_or(|job| job.phase != "cancelling");
        let applies = self.applying.iter().filter(|apply| !apply.expired).map(|apply| (apply.destination.as_str(), &apply.companion));
        let retries = self.apply_retries.iter().chain(&self.apply_read).map(|retry| (retry.target.as_str(), &retry.companion));
        let vad_alone = self.companion_vad.as_ref().is_some_and(|cv| kept(&cv.after_model) && kept(&cv.vad_id))
            || self.starting_companion.is_some()
            || self.followups.iter().any(|step| step.companion.is_some());
        self.pending_apply.as_ref().is_some_and(|pending| pending.destination() == target && kept(&pending.id))
            || (target == "vad" && vad_alone)
            || applies.chain(retries).any(|(field, companion)| field == target || (target == "vad" && companion.is_some()))
    }

    /// Whether what the user already agreed to brings all that local speech recognition lacks for
    /// `feature`, Mic input or Listening. Both of its models are applied once they are here, and the
    /// engine is chosen with them. A server of the user's own takes neither.
    pub(crate) fn complete_recognition(&self, config: &Config, feature: Feature) -> bool {
        let (recognizer, vad) = (self.coming("asr"), self.coming("vad"));
        if !(recognizer || vad) || is_external_asr_server(Some(config)) {
            return false;
        }
        let settings = config.get("SPEECH_SERVER_SETTINGS");
        let saved = |field: &str| settings["profiles"]["asr"][field].as_str().unwrap_or_default();
        let (model, own, speakers) = (saved("model"), saved("listening_model"), saved("diarization_model"));
        // Listening's own model has a server of its own, which also takes the model that tells
        // speakers apart. No download brings these two by itself.
        let apart = !own.is_empty() && own != model;
        let listening = feature == Feature::Listening;
        (vad || usable_gguf(saved("vad_model")))
            && if apart && listening { usable_gguf(own) } else { recognizer || usable_gguf(model) }
            && (speakers.is_empty() || (apart && !listening) || usable_gguf(speakers))
    }

    /// The model whose review is open.
    pub fn reviewed(&self) -> Option<&str> {
        self.review.as_ref().map(|review| review.model.as_str())
    }

    /// What the core refused of the last start, check, apply or cancel, in words.
    pub fn refusal(&self) -> Option<String> {
        let mut messages = Vec::new();
        if self.engine_selection_failed {
            messages.push(error_words("engine_selection_failed"));
        }
        match &self.refusal {
            Some(Refusal::Code(code)) => messages.push(error_words(code)),
            Some(Refusal::Progress) => messages.push(error_words("model_progress_waiting")),
            Some(Refusal::Unconfirmed(id)) if self.applying.iter().any(|apply| apply.request_id == *id) => {
                messages.push(error_words("model_apply_unconfirmed"));
            }
            Some(Refusal::Unconfirmed(id)) if !self.late_starts.iter().any(|late| late.request == *id) => {
                messages.push(error_words(fetch_flow::UNCONFIRMED));
            }
            _ => {}
        }
        let model_name = |id: &str| self.models.iter().find(|model| model.id == id).map(|model| model.name.as_str());
        for late in &self.late_starts {
            let name = model_name(&late.model).unwrap_or(&late.model);
            let checking = late.companion.as_ref().is_some_and(|cv| cv.check_only && cv.vad_id == late.model);
            messages.push(if checking {
                tr!(text::WAITING_FOR_CHECK, name = name).to_string()
            } else {
                tr!(text::WAITING_FOR_START, name = name).to_string()
            });
        }
        for id in &self.superseded_starts {
            let name = model_name(id).unwrap_or(id);
            messages.push(tr!(text::SUPERSEDED_START, name = name).to_string());
        }
        (!messages.is_empty()).then(|| messages.join("\n"))
    }

    /// Why a companion Silero VAD could not be started, in words.
    pub fn companion_error(&self) -> Option<String> {
        let (_, code) = self.companion_error.as_ref()?;
        Some(tr!(text::WITH_VAD_FAILED, reason = error_words(code), section = model_catalog::group::VAD.to_string()).to_string())
    }

    /// What a model's row shows now, comparing downloaded files against `config`.
    pub fn status_of(&self, model: &CatalogModel, config: Option<&Config>) -> ModelStatus {
        let job = self.jobs.get(&model.id);
        if job.is_some_and(Job::is_active) {
            return ModelStatus::Working;
        }
        if self.unusable(&model.id) {
            return ModelStatus::Unreadable;
        }
        let ready = job.is_some_and(|job| job.phase == "ready")
            && matches!(model.target.as_str(), "asr" | "vad" | "diarization" | "japanese" | "multilingual");
        if !self.is_downloaded(&model.id) {
            return ModelStatus::NotDownloaded;
        }
        if let Some(config) = config {
            if model.target == "asr" {
                let model_path = self.downloaded_path(&model.id, "model").unwrap_or_default();
                if !model_path.is_empty() {
                    let asr = &config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"];
                    let mic = asr.get("model").and_then(Value::as_str).unwrap_or_default();
                    let listening = asr.get("listening_model").and_then(Value::as_str).unwrap_or_default();
                    let effective_listening = if listening.is_empty() { mic } else { listening };
                    let used_mic = self.same_file(mic, model_path);
                    let used_speaker = self.same_file(effective_listening, model_path);
                    return match (used_mic, used_speaker) {
                        (true, true) => ModelStatus::InUseBoth,
                        (true, false) => ModelStatus::InUseMic,
                        (false, true) => ModelStatus::InUseSpeaker,
                        (false, false) if ready => ModelStatus::Ready,
                        (false, false) => ModelStatus::Downloaded,
                    };
                }
            } else if let Some(expected) = expected_of(config, &model.target, false) {
                let saved_model = expected.get("model").and_then(Value::as_str).unwrap_or_default();
                let downloaded_model = self.downloaded_path(&model.id, "model").unwrap_or_default();
                let index_matches = expected
                    .get("index")
                    .and_then(Value::as_str)
                    .is_none_or(|saved_index| self.same_file(saved_index, self.downloaded_path(&model.id, "index").unwrap_or_default()));
                if !saved_model.is_empty() && self.same_file(saved_model, downloaded_model) && index_matches {
                    return ModelStatus::InUse;
                }
            }
        }
        if ready { ModelStatus::Ready } else { ModelStatus::Downloaded }
    }

    pub(crate) fn reset_for_link(&mut self) {
        let interrupted = self.interrupted || self.has_workflow() || self.review.is_some();
        let proposal_key = self.bundled_proposal.dialog_key();
        *self = Self {
            interrupted,
            catalog_visible: self.catalog_visible,
            bundled_proposal: BundledAsrProposal::with_key(proposal_key),
            ..Self::default()
        };
    }

    /// Once a frame while the list is shown: reads what is due and takes the answers
    /// ([`fetch_flow::poll`]). Starts nothing by itself.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        self.poll_with(link, None, now)
    }

    /// Polls catalog/state/hardware and advances any user-initiated apply or companion VAD step.
    pub fn poll_with(&mut self, link: &CoreLink, config: Option<&Config>, now: Instant) -> Option<Duration> {
        if let Some(id) = self.fetch.expire_model_command(now, |id| link.is_pending(id)) {
            // Even when the mic already has a path, the review may still
            // authorize a companion VAD after this specific ASR job.
            let model = self.pending_apply.as_ref().map(|pa| pa.id.clone())
                .or_else(|| self.companion_vad.as_ref().map(|cv| cv.after_model.clone()));
            if let Some(model) = model && let Some(slot) = self.fetch.take_expired_start() {
                let companion = self.starting_companion.take().or_else(|| self.companion_vad.take());
                self.late_starts.push(LateStart { request: id, slot, model, pending: self.pending_apply.take(), companion });
            } else {
                self.start_error = Some(fetch_flow::UNCONFIRMED.into());
            }
            // Only a standalone check can still have an apply waiting here.
            // Its late reply updates the list but cannot authorize a save.
            self.refusal = Some(if self.pending_apply.is_some() {
                Refusal::Code("model_check_timeout".into())
            } else {
                Refusal::Unconfirmed(id)
            });
        }
        let cancel_expired = self.cancellation.expire_model_command(now, |id| link.is_pending(id));
        let wait = fetch_flow::poll_while(self, link, now, |list| {
            if list.fetch.progress_unavailable() {
                list.abandon_stalled_progress();
            }
            list.busy_on_exit()
        }, Self::reset_for_link, Self::finish_late_command);
        if !link.is_ready() {
            fetch_flow::sync_ready(self, false, Self::reset_for_link);
            return wait;
        }
        if self.interrupted {
            self.interrupted = false;
            self.refusal = Some(Refusal::Code("model_selection_interrupted".into()));
        }
        let cancel = self.cancellation.take(link, now);
        for state in cancel.states {
            if self.fetch.is_newer(&state) {
                self.apply_state(&state);
            }
        }
        if let Some(id) = cancel_expired {
            self.released_job = self.cancelling_job.take();
            self.refusal = Some(Refusal::Unconfirmed(id));
            self.fetch.read_state_again();
        } else if let Some(code) = cancel.refused {
            self.refusal = Some(Refusal::Code(code.unwrap_or_else(|| "download_failed".into())));
        }
        for (id, error) in cancel.late_results {
            self.finish_late_command(id, error);
        }
        let workflow_wait = self.advance_workflow(link, config, now);
        if self.companion_error.is_some() && config.is_some_and(|c| !asr_field_empty(c, "vad_model")) {
            self.companion_error = None;
        }
        if self.engine_selection_failed && config.is_some_and(|c| c.transcription().engine.is_some()) {
            self.engine_selection_failed = false;
        }
        let probing = self.poll_hardware(link, now);
        let retry_wait = self.retry_sent.map(|sent| REQUEST_WAIT.saturating_sub(now.saturating_duration_since(sent)));
        [wait, workflow_wait, probing, retry_wait, self.fetch.remaining(now), self.cancellation.remaining(now)].into_iter().flatten().min()
    }

    fn track_replacement(&mut self, id: RequestId, destination: &str) {
        for paused in &mut self.paused {
            // A configured mic may leave only the reviewed VAD step.
            if paused.pending.as_ref().map_or("vad", PendingApply::destination) == destination {
                paused.replacements.insert(id);
            }
        }
    }

    fn accept_replacement(&mut self, id: RequestId) {
        self.paused.retain(|p| !p.replacements.contains(&id));
    }

    fn finish_late_command(&mut self, id: RequestId, error: Option<String>) {
        if error.is_none() {
            self.accept_replacement(id);
        } else if error.as_deref() == Some("model_not_downloaded") {
            self.fetch.read_state_again();
        }
        if matches!(self.refusal, Some(Refusal::Unconfirmed(request)) if request == id) {
            self.refusal = error.map(Refusal::Code);
        }
    }

    fn abandon_stalled_progress(&mut self) {
        // The core runs one job at a time. Keep its identity and the cancel
        // action even when progress can no longer hold up other controls.
        let active = self.jobs.iter().find(|(_, job)| job.is_active())
            .map(|(id, job)| (id.clone(), job.job_id.clone()));
        if active.is_some() {
            self.released_job.clone_from(&active);
        }
        let pending = self.pending_apply.take_if(|pa| pa.job_id.is_some());
        let mut companion = self.companion_vad.take_if(|cv| cv.job_id.is_some());
        if let Some(cv) = companion.take_if(|cv| cv.asr_settled) {
            self.followups.push_front(Followup { companion: Some(cv), pending: None });
        }
        if pending.is_some() || companion.is_some() {
            self.paused.push(PausedSelection { replacements: BTreeSet::new(), refreshed: false, pending, companion });
        }
        if self.refusal.is_none() {
            self.refusal = Some(match active {
                Some(_) if !self.paused.is_empty() || self.queued_followup() => Refusal::Progress,
                _ => Refusal::Code("model_progress_refresh".into()),
            });
        }
    }

    fn vad_waits_for_reply(&self) -> bool {
        !self.applying.is_empty() || self.cancellation.awaiting_late_reply()
            || self.fetch.awaiting_late_reply() || !self.late_starts.is_empty()
    }

    fn resumable_selection(&self) -> Option<usize> {
        // A late start blocks only choices it could replace, except that
        // automatic VAD selection waits for all model commands to settle.
        if self.released_job.is_some() || !self.applying.is_empty() {
            return None;
        }
        self.paused.iter().rposition(|p| {
            p.refreshed && p.replacements.is_empty()
                && !(p.pending.as_ref().is_some_and(PendingApply::automatic_vad) && self.vad_waits_for_reply())
        })
    }

    fn resume_selection(&mut self) {
        for paused in &mut self.paused {
            // Progress alone cannot tell whether a newer download or apply was accepted.
            paused.replacements.retain(|id| {
                self.applying.iter().any(|apply| apply.request_id == *id)
                    || self.late_starts.iter().any(|start| start.request == *id)
                    || self.fetch.tracks_request(*id)
            });
        }
        if self.fetch.is_pending() || self.cancellation.is_pending()
            || self.pending_apply.is_some() || self.companion_vad.is_some() || self.starting_companion.is_some()
        {
            return;
        }
        while let Some(index) = self.resumable_selection() {
            let paused = self.paused.remove(index);
            let shared_asr = paused.pending.as_ref().is_none_or(|pa| pa.target == "asr");
            let mut current = |id: &str, key: Option<&str>| self.bound_job(id, key).is_some_and(|job| {
                matches!(job.phase.as_str(), "queued" | "downloading" | "verifying" | "ready")
                    || (job.phase == "applied" && shared_asr)
            });
            let pending = paused.pending.filter(|pa| current(&pa.id, pa.job_id.as_deref()));
            self.companion_vad = paused.companion.filter(|cv| current(&cv.after_model, cv.job_id.as_deref()));
            self.pending_apply = pending;
            if self.pending_apply.is_some() || self.companion_vad.is_some() {
                return;
            }
        }
    }

    fn expire_retry(&mut self, now: Instant) {
        if self.retry_sent.is_some_and(|sent| now.saturating_duration_since(sent) >= REQUEST_WAIT) {
            self.retry_read.cancel();
            self.retry_sent = None;
            self.fail_apply_read();
            if let Some(cv) = self.starting_companion.take() {
                self.companion_error = Some((cv.after_model, fetch_flow::UNCONFIRMED.into()));
            }
        }
    }

    // A late start or companion check may resume only the job identified by its
    // own reply. Never bind consent to the latest job from a state read.
    fn poll_late_start(&mut self, link: &CoreLink) {
        if self.apply_read.is_some() || self.pending_apply.is_some() || self.starting_companion.is_some() || self.companion_vad.is_some()
            || self.fetch.is_pending() || self.applying.iter().any(|a| !a.expired)
        {
            return;
        }
        for mut late in std::mem::take(&mut self.late_starts) {
            if self.pending_apply.is_some() || self.companion_vad.is_some() || self.starting_companion.is_some() {
                self.late_starts.push(late);
            } else if let Some(reply) = late.slot.poll(link) {
                self.finish_late_start(late, reply.outcome.map_err(|e| e.error_code().unwrap_or("download_failed").to_owned()));
            } else if late.slot.is_pending() {
                self.late_starts.push(late);
            }
        }
    }

    fn finish_late_start(&mut self, late: LateStart, outcome: Result<Value, String>) {
        let own_notice = matches!(self.refusal, Some(Refusal::Unconfirmed(request)) if request == late.request);
        if own_notice {
            self.refusal = None;
        }
        let state = match outcome {
            Ok(state) => state,
            Err(code) => {
                if let Some(cv) = late.companion.filter(|cv| cv.vad_id == late.model) {
                    // Reuse the same fresh-state read, deadline and attempt count.
                    self.starting_companion = Some(cv);
                    self.start_error = Some(code);
                } else if own_notice {
                    self.refusal = Some(Refusal::Code(code));
                }
                return;
            }
        };
        self.accept_replacement(late.request);
        let job_id = state["jobs"][&late.model]["job_id"].as_str().map(str::to_owned);
        if self.fetch.is_newer(&state) {
            self.apply_state(&state);
        }
        let Some(job_id) = job_id.filter(|id| self.jobs.get(&late.model).is_some_and(|job| job.job_id == *id)) else {
            // Keep the interruption visible alongside notices for newer requests.
            // The replacement job never inherits this start's consent.
            self.superseded_starts.insert(late.model);
            return;
        };
        if let Some(mut cv) = late.companion.filter(|cv| cv.after_model == late.model) {
            cv.job_id = Some(job_id.clone());
            self.companion_vad = Some(cv);
        }
        if let Some(mut pending) = late.pending {
            pending.job_id = Some(job_id);
            self.pending_apply = Some(pending);
        }
    }

    /// Both timely and delayed VAD refusals use the same attempt budget.
    fn needs_retry_read(&mut self, now: Instant) -> bool {
        if !self.fetch.is_pending() && !self.retry_read.is_pending()
            && let Some(cv) = self.starting_companion.take()
            && let Some(code) = self.start_error.take()
        {
            self.pending_apply = None;
            if code == "download_busy" && cv.attempts < 3 {
                self.retry_sent = Some(now);
                self.starting_companion = Some(cv);
                return true;
            }
            self.companion_error = Some((cv.after_model, code));
        }
        false
    }

    fn fail_apply_read(&mut self) {
        let Some(retry) = self.apply_read.take() else { return };
        let code = "model_progress_unavailable";
        self.refusal = Some(Refusal::Code(code.into()));
        if let Some(cv) = retry.companion {
            self.companion_error = Some((cv.after_model, code.into()));
        }
    }

    fn resume_auto_apply(&mut self, retry: ApplyRetry) {
        let ApplyRetry { id, job_id, target, companion, expected } = retry;
        if self.jobs.get(&id).is_some_and(|job| job.job_id == job_id && job.phase == "ready") {
            // Core checks the original empty field again under the settings lock.
            self.pending_apply = Some(PendingApply {
                explicit: false,
                id, target, speaker: false, retry_if_busy: false,
                job_id: Some(job_id), expected,
            });
            self.companion_vad = companion;
        } else {
            self.superseded_starts.insert(id);
        }
    }

    fn bound_job(&mut self, id: &str, bound: Option<&str>) -> Option<Job> {
        let key = bound?;
        let job = self.jobs.get(id).filter(|job| job.job_id == key);
        if job.is_none() {
            self.superseded_starts.insert(id.to_owned());
        }
        job.cloned()
    }

    fn can_advance(&self) -> bool {
        !self.fetch.is_pending() && !self.cancellation.is_pending() && !self.jobs.values().any(Job::is_active)
    }

    fn take_bound_apply(&mut self) -> Option<(PendingApply, Job)> {
        let mut pending = self.pending_apply.take()?;
        if pending.job_id.is_none() {
            if self.fetch.is_pending() {
                self.pending_apply = Some(pending);
                return None;
            }
            pending.job_id = self.fetch.accepted_job().map(str::to_owned);
        }
        let job = self.bound_job(&pending.id, pending.job_id.as_deref())?;
        if pending.automatic_vad() && self.vad_waits_for_reply() && (job.is_active() || job.phase == "ready") {
            // Retain the original job without occupying the manual controls or
            // preventing poll_late_start from consuming the other replies.
            self.paused.push(PausedSelection {
                pending: Some(pending), companion: None, refreshed: true, replacements: BTreeSet::new(),
            });
            return None;
        }
        Some((pending, job))
    }

    /// Advances check-then-apply, download-then-apply and companion Silero VAD steps.
    fn advance_workflow(&mut self, link: &CoreLink, config: Option<&Config>, now: Instant) -> Option<Duration> {
        let effective_config = config.or_else(|| Some(link.backend().core().config()));
        let switching = self.bundled_proposal.poll(link, effective_config);
        self.poll_applies(link, effective_config, now);
        self.poll_late_start(link);

        // Track an in-flight companion VAD start/check request.
        if let Some(reply) = self.retry_read.poll(link) {
            self.retry_sent = None;
            if let Ok(state) = reply.outcome {
                if self.fetch.is_newer(&state) {
                    self.apply_state(&state);
                }
                if let Some(retry) = self.apply_read.take() {
                    self.resume_auto_apply(retry);
                } else if let Some(cv) = self.starting_companion.take() {
                    self.companion_vad = Some(cv);
                }
            } else if self.apply_read.is_some() {
                self.fail_apply_read();
            } else if let Some(cv) = self.starting_companion.take() {
                self.companion_error = Some((cv.after_model, "download_busy".into()));
            }
        }
        self.expire_retry(now);
        if self.restore_followup(now) || self.needs_retry_read(now) {
            self.retry_read.send_command(link, CoreCommand::GetModelDownloadState);
        }

        // Advance a pending check or download waiting to apply once its job reaches `ready`.
        if let Some((pa, job)) = self.take_bound_apply() {
            let recheck = job.phase == "applied" && pa.target == "asr";
            if job.is_active() || ((job.phase == "ready" || recheck) && !self.can_advance()) {
                self.pending_apply = Some(pa);
                return Some(POLL_EVERY);
            }
            if recheck {
                // The other input consumed this job. Only a fresh local check
                // can authorize another apply with the original expectation.
                self.check_before_apply(link, pa, now);
                return Some(POLL_EVERY);
            }
            // The user may have selected a VAD while the check or another job ran.
            if job.phase == "ready" && (!pa.automatic_vad() || asr_field_empty(config.unwrap_or_else(|| link.backend().core().config()), "vad_model")) {
                self.send_apply(link, pa, &job.job_id, now);
                return Some(POLL_EVERY);
            }
        }

        // After an ASR download finishes (and its apply, if any, settles), fetch and apply the
        // companion Silero VAD reviewed under the same consent.
        if self.pending_apply.is_none()
            && self.applying.iter().all(|apply| apply.expired)
            && self.starting_companion.is_none()
            && self.can_advance()
            && let Some(mut cv) = self.companion_vad.clone()
        {
            let job = if cv.asr_settled { None } else { self.bound_job(&cv.after_model, cv.job_id.as_deref()) };
            match job.as_ref() {
                job if cv.asr_settled || job.is_some_and(|job| matches!(job.phase.as_str(), "ready" | "applied")) => {
                    self.companion_vad = None;
                    // Test and compare the same saved value, including any whitespace.
                    let expected = config.and_then(|c| expected_of(c, "vad", false)).unwrap_or_else(|| json!({"model": ""}));
                    if expected["model"].as_str().is_some_and(|path| path.trim().is_empty()) {
                        cv.check_only |= self.is_downloaded(&cv.vad_id) && !self.unusable(&cv.vad_id);
                        if cv.check_only {
                            let req = json!({ "id": cv.vad_id, "catalog_version": cv.catalog_version });
                            self.fetch.check_companion_vad(link, &req, now);
                        } else {
                            let req = json!({ "id": cv.vad_id, "consent": true, "catalog_version": cv.catalog_version });
                            let parsed = Result::<StartModelDownloadRequest, &'static str>::from_request(&req);
                            self.fetch.send_command(
                                link,
                                CoreCommand::StartModelDownload(parsed),
                                Some(cv.vad_id.clone()),
                                now,
                            );
                        }
                        self.pending_apply = Some(PendingApply {
                            explicit: false,
                            id: cv.vad_id.clone(),
                            target: "vad".to_owned(),
                            retry_if_busy: true,
                            speaker: false,
                            job_id: None,
                            expected,
                        });
                        cv.attempts += 1;
                        self.starting_companion = Some(cv);
                        return Some(POLL_EVERY);
                    }
                }
                Some(job) if job.phase == "failed" || job.phase == "cancelled" => {
                    self.companion_vad = None;
                }
                None => {
                    self.companion_vad = None;
                }
                _ => return Some(POLL_EVERY),
            }
        }

        // A late reply wakes the app through CoreLink. It needs no timer once
        // the controls are released and the core has finished verifying.
        let deadline = self.applying.iter().filter(|apply| !apply.expired)
            .map(|apply| REQUEST_WAIT.saturating_sub(now.saturating_duration_since(apply.sent)))
            .min().unwrap_or(POLL_EVERY);
        let queued = self.late_starts.iter().any(|late| !link.is_pending(late.request));
        let tracking = self.fetch.should_read_progress(self.jobs.values().any(Job::is_active));
        let resume = self.resumable_selection().is_some();
        (queued || resume || self.is_busy() || tracking || switching).then_some(deadline.min(POLL_EVERY))
    }

    fn poll_applies(&mut self, link: &CoreLink, config: Option<&Config>, now: Instant) {
        for mut apply in std::mem::take(&mut self.applying) {
            if let Some(reply) = apply.slot.poll(link) {
                match reply.outcome {
                    Ok(state) => self.finish_apply_with_config(apply, &state, config),
                    Err(error) => self.reject_apply(apply, error.error_code().unwrap_or("download_apply_failed")),
                }
            } else if apply.slot.is_pending() {
                if apply.expire(now) {
                    self.refusal = Some(Refusal::Unconfirmed(apply.request_id));
                    self.fetch.read_state_again();
                }
                self.applying.push(apply);
            }
        }
    }

    fn reject_apply(&mut self, mut apply: ApplyRequest, code: &str) {
        if matches!(code, "hash_mismatch" | "size_mismatch" | "model_files_changed" | "model_not_downloaded") {
            self.damaged.insert(apply.id.clone(), apply.job_id.clone());
        }
        if matches!(self.refusal, Some(Refusal::Unconfirmed(id)) if id == apply.request_id) {
            self.refusal = None;
        }
        if code == "download_busy" && apply.retry_if_busy {
            self.apply_retries.push_back(ApplyRetry {
                id: apply.id, job_id: apply.job_id, target: apply.destination, companion: apply.companion, expected: apply.expected,
            });
            return;
        }
        if code == "settings_changed" {
            self.resume_companion(apply.companion.take());
        } else if let Some(cv) = apply.companion.take() {
            self.companion_error = Some((cv.after_model, code.to_owned()));
        }
        self.record_apply_result(&apply, apply.expired.then_some(code));
        if !apply.expired {
            self.refusal = Some(Refusal::Code(code.to_owned()));
        }
        self.fetch.read_state_again();
    }

    fn resume_companion(&mut self, companion: Option<CompanionVad>) {
        if let Some(mut cv) = companion {
            cv.asr_settled = true;
            self.followups.push_back(Followup { companion: Some(cv), pending: None });
        }
    }

    /// Bind the current start before restoring an earlier one. Return true
    /// when a refused automatic apply needs a fresh state read before its retry.
    fn restore_followup(&mut self, now: Instant) -> bool {
        self.resume_selection();
        if let Some(cv) = &mut self.companion_vad
            && cv.job_id.is_none() && !self.fetch.is_pending()
        {
            cv.job_id = self.fetch.accepted_job().map(str::to_owned);
            if cv.job_id.is_none() {
                self.companion_vad = None;
            }
        }

        if self.released_job_active() || self.apply_read.is_some()
            || self.companion_vad.is_some() || self.starting_companion.is_some() || self.pending_apply.is_some()
            || self.fetch.is_pending() || self.cancellation.is_pending() || self.applying.iter().any(|apply| !apply.expired)
        {
            return false;
        }
        if let Some(job) = self.apply_retries.pop_front() {
            self.apply_read = Some(job);
            self.retry_sent = Some(now);
            return true;
        }
        if let Some(Followup { companion, pending }) = self.followups.pop_front() {
            self.companion_vad = companion;
            self.pending_apply = pending;
        }
        false
    }

    fn record_apply_result(&mut self, apply: &ApplyRequest, error: Option<&str>) {
        if self.apply_results.get(&apply.destination).is_none_or(|last| last.request < apply.request_id) {
            let failure = error.map(|code| (apply.id.clone(), code.to_owned()));
            self.apply_results.insert(apply.destination.clone(), ApplyResult { request: apply.request_id, failure });
        }
    }

    #[cfg(test)]
    fn finish_apply(&mut self, apply: ApplyRequest, state: &Value) {
        self.finish_apply_with_config(apply, state, None);
    }

    fn finish_apply_with_config(&mut self, apply: ApplyRequest, state: &Value, config: Option<&Config>) {
        // A later state read can supersede the job, but cannot undo this commit.
        let job = &state["jobs"][&apply.id];
        if job["job_id"] == apply.job_id && job["phase"] == "applied" {
            self.accept_replacement(apply.request_id);
            self.record_apply_result(&apply, None);
            self.superseded_starts.remove(&apply.id);
            if state["engine_selection_failed"] == true {
                self.engine_selection_failed = true;
            }
            if matches!(apply.destination.as_str(), "asr" | "asr_listening") && is_external_asr_server(config) {
                self.bundled_proposal.propose();
            }
            self.resume_companion(apply.companion);
            if matches!(self.refusal, Some(Refusal::Unconfirmed(id)) if id == apply.request_id) {
                self.refusal = None;
            }
        }
        if self.fetch.is_newer(state) {
            self.apply_state(state);
        }
    }

    fn send_apply(&mut self, link: &CoreLink, pending: PendingApply, job_id: &str, now: Instant) {
        let destination = pending.destination().to_owned();
        let PendingApply { explicit, id, target, expected, speaker, retry_if_busy, .. } = pending;
        let (id, target) = (id.as_str(), target.as_str());
        self.superseded_starts.remove(id);
        let req = (!id.is_empty() && !job_id.is_empty()).then(|| ApplyModelDownloadRequest {
            id: id.to_owned(),
            job_id: job_id.to_owned(),
            expected: expected.clone(),
            listening: speaker,
            select_if_empty: matches!(target, "asr" | "vad"),
        });
        let mut slot = RequestSlot::default();
        let request_id = slot.send_command(link, CoreCommand::ApplyModelDownload(req));
        let companion = self.companion_vad.take_if(|cv| cv.after_model == id && cv.job_id.as_deref() == Some(job_id));
        self.track_apply(explicit, ApplyRequest {
            id: id.to_owned(), job_id: job_id.to_owned(),
            destination,
            request_id, slot, sent: now, expired: false, retry_if_busy, companion, expected,
        });
    }

    fn track_apply(&mut self, explicit: bool, apply: ApplyRequest) {
        if explicit {
            self.track_replacement(apply.request_id, &apply.destination);
        }
        self.applying.push(apply);
    }

    /// Uses a downloaded or verified model: applies it directly if its job is already `ready`, or
    /// checks its files first (`/run/check_model_download`) and applies once verified. Never
    /// downloads from the network or asks for consent again.
    pub fn use_model(&mut self, link: &CoreLink, id: &str, speaker: bool, config: &Config, now: Instant) -> bool {
        if self.is_busy() || !link.is_ready() || self.unusable(id) || !self.is_downloaded(id) {
            return false;
        }
        let Some(model) = self.models.iter().find(|model| model.id == id).cloned() else { return false };
        let Some(expected) = expected_of(config, &model.target, speaker) else { return false };
        self.anchor_model = Some(id.to_owned());
        let pa = PendingApply { explicit: true, id: id.to_owned(), target: model.target, speaker, retry_if_busy: false, job_id: None, expected };
        if let Some(job) = self.jobs.get(id).filter(|job| job.phase == "ready").cloned() {
            self.refusal = None;
            self.send_apply(link, pa, &job.job_id, now);
            return true;
        }
        self.refusal = None;
        self.check_before_apply(link, pa, now);
        true
    }

    fn check_before_apply(&mut self, link: &CoreLink, mut pa: PendingApply, now: Instant) {
        let req = json!({ "id": pa.id, "catalog_version": self.catalog_version });
        self.superseded_starts.remove(&pa.id);
        let parsed = Option::<ModelCatalogRequest>::from_request(&req);
        self.fetch.send_command(link, CoreCommand::CheckModelDownload(parsed), Some(pa.id.clone()), now);
        // The other input already committed the reviewed ASR job. Its VAD
        // does not depend on the new check being accepted or answered in time.
        if pa.job_id.is_some() {
            let companion = self.companion_vad.take_if(|cv| cv.after_model == pa.id && cv.job_id == pa.job_id);
            self.resume_companion(companion);
        }
        pa.job_id = None;
        self.pending_apply = Some(pa);
    }

    /// Reads what the hardware probe measured: once, and again while it probes. A probe that
    /// never ran is asked for once, as the shipping list does when it is shown: it starts
    /// speech.cpp to list the devices, without a model and without the network.
    fn poll_hardware(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        // A list shown anew reads what was measured again: another page may have asked the
        // probe to measure again meanwhile. The read starts no probe.
        if self.hardware_polled_at.is_some_and(|polled| now.saturating_duration_since(polled) >= SHOWN_AGAIN) {
            self.hardware_asked = None;
        }
        self.hardware_polled_at = Some(now);
        // A read sent before the probe was asked to measure again tells the state from before
        // it: taken, it would turn "probing" back into "unknown".
        if let Some(reply) = self.hardware_read.poll(link)
            && !std::mem::take(&mut self.hardware_read_stale)
            && let Ok(state) = reply.outcome
        {
            self.hardware = Hardware::parse(&state);
        }
        if let Some(reply) = self.hardware_refresh.poll(link)
            && let Ok(state) = reply.outcome
        {
            self.hardware = Hardware::parse(&state);
        }
        if self.hardware.phase == "unknown" && self.hardware_asked.is_some() && !self.hardware_started && !self.hardware_read.is_pending() {
            self.refresh_hardware(link);
        }
        let probing = self.hardware.phase == "probing" || self.hardware_refresh.is_pending();
        let due = self.hardware_asked.is_none_or(|asked| probing && now.saturating_duration_since(asked) >= POLL_EVERY);
        if due && !self.hardware_read.is_pending() && !self.hardware_refresh.is_pending() {
            self.hardware_asked = Some(now);
            self.hardware_read.send_command(link, CoreCommand::GetModelDownloadHardware);
        }
        probing.then_some(POLL_EVERY)
    }

    /// Asks the probe to measure the PC again: the press of its button, or the first look.
    pub fn refresh_hardware(&mut self, link: &CoreLink) {
        if self.hardware_refresh.is_pending() || self.hardware.phase == "probing" {
            return;
        }
        self.hardware_started = true;
        self.hardware_read_stale = self.hardware_read.is_pending();
        self.hardware_refresh.send_command(
            link,
            CoreCommand::RefreshModelDownloadHardware(Some(HardwareRefreshRequest)),
        );
    }

    /// The uses that take a model of one's own, as the catalog lists them.
    pub fn uses(&self) -> &[crate::user_models::Use] {
        &self.uses
    }

    /// What the probe measured.
    pub fn hardware(&self) -> &Hardware {
        &self.hardware
    }

    /// Takes where each engine runs from the settings: the speech engine's device of each
    /// target, and the local translation's own. The hardware warning compares a model with that
    /// device. Once a frame, before the rows are drawn.
    pub fn use_devices(&mut self, config: &Config) {
        let profiles = config.get("SPEECH_SERVER_SETTINGS");
        for (target, profile) in [("japanese", "japanese"), ("multilingual", "multilingual"), ("asr", "asr"), ("vad", "asr"), ("diarization", "asr")] {
            let device = profiles["profiles"][profile]["device"].as_str().filter(|device| !device.is_empty()).unwrap_or("auto");
            if self.device_modes.get(target).map(String::as_str) != Some(device) {
                self.device_modes.insert(target.to_owned(), device.to_owned());
            }
        }
        self.translation_device = config.get("SELECTED_TRANSLATION_COMPUTE_DEVICE");
    }

    /// Whether a model of the catalog may be too heavy for this PC ([`model_hardware`]).
    pub fn warning_of(&self, model: &CatalogModel) -> Option<Warning> {
        let mode = if model.target == "translation" {
            model_hardware::translation_device_mode(&self.translation_device, &self.hardware)?
        } else {
            self.device_modes.get(&model.target).cloned().unwrap_or_else(|| "auto".to_owned())
        };
        model_hardware::warning(&model.needs, &self.hardware, &mode)
    }

    /// Whether hardware has been measured and confirms `model` fits this PC with headroom.
    pub fn fits_pc(&self, model: &CatalogModel) -> bool {
        let Some(mode) = (if model.target == "translation" {
            model_hardware::translation_device_mode(&self.translation_device, &self.hardware)
        } else {
            Some(self.device_modes.get(&model.target).cloned().unwrap_or_else(|| "auto".to_owned()))
        }) else {
            return false;
        };
        model_hardware::fits(&model.needs, &self.hardware, &mode)
    }

    /// Takes a probe's answer as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_hardware_for_test(&mut self, hardware: &Value) {
        self.hardware = Hardware::parse(hardware);
    }

    /// Reopening Advanced gives a paused selection a fresh progress read.
    /// Background polls and repeated frames must not restart exhausted retries.
    pub(crate) fn set_catalog_visible(&mut self, visible: bool) {
        if visible && !self.catalog_visible {
            self.read_state_again();
        }
        self.catalog_visible = visible;
    }

    /// The list is shown again: what is on this PC is read again at the next look, as another
    /// screen may have downloaded a model meanwhile.
    pub fn read_state_again(&mut self) {
        self.fetch.read_state_again();
    }

    /// The start, check, apply or cancel was refused, or is unconfirmed.
    fn refused(&mut self, code: String) {
        if code == "model_not_downloaded" {
            self.fetch.read_state_again();
        }
        // The companion workflow retries busy starts and reports the final
        // failure on the model row. Do not overwrite another request's notice.
        if code != "download_busy" || self.starting_companion.is_none() {
            self.refusal = Some(Refusal::Code(code.clone()));
        }
        self.start_error = Some(code);
    }

    /// Starting a request already cleared its previous error. Keep unrelated notices.
    fn accepted(&mut self, request: RequestId) {
        // Only a reviewed download replaces the selection at acceptance.
        // A local check still has to pass and its apply must succeed.
        self.accept_replacement(request);
        self.start_error = None;
    }

    fn take_catalog(&mut self, catalog: &Value) {
        self.uses = crate::user_models::uses_of(catalog);
        self.catalog_version = text_of(catalog, "catalog_version");
        self.models = catalog
            .get("models")
            .and_then(Value::as_array)
            .map(|models| models.iter().filter_map(CatalogModel::parse).collect())
            .unwrap_or_default();
    }

    fn apply_state(&mut self, state: &Value) {
        self.resolved.get_mut().clear();
        if let Some(jobs) = state.get("jobs").and_then(Value::as_object) {
            for paused in &mut self.paused {
                paused.refreshed = true;
            }
            // Only an accepted observation with a job snapshot restores the busy state.
            self.released_job = None;
            if matches!(self.refusal, Some(Refusal::Progress))
                || matches!(&self.refusal, Some(Refusal::Code(code)) if code == "model_progress_refresh")
            {
                self.refusal = None;
            }
            if self.companion_error.is_some() && self.models.iter().any(|model| {
                model.target == "vad" && jobs.get(&model.id).and_then(|job| job["job_id"].as_str())
                    .is_some_and(|id| self.jobs.get(&model.id).is_none_or(|old| old.job_id != id))
            }) {
                self.companion_error = None;
            }
            self.jobs = jobs.iter().filter_map(|(id, job)| Some((id.clone(), Job::parse(job)?))).collect();
            if let Some((active_id, _)) = self.jobs.iter().find(|(_, job)| job.is_active()) {
                self.anchor_model = Some(active_id.clone());
            }
        }
        for (id, job) in &self.jobs {
            if job.phase == "failed" && matches!(job.error_code.as_deref(), Some("model_files_changed" | "model_not_downloaded")) {
                self.damaged.insert(id.clone(), job.job_id.clone());
            } else if matches!(job.phase.as_str(), "applied" | "verified")
                || (job.phase == "ready" && self.damaged.get(id).is_some_and(|bad| bad != &job.job_id))
            {
                self.damaged.remove(id);
            }
        }
        if let Some(downloaded) = state.get("downloaded").and_then(Value::as_object) {
            self.downloaded = Some(downloaded
                .iter()
                .filter_map(|(id, roles)| {
                    let map: HashMap<String, String> = roles
                        .as_object()?
                        .iter()
                        .filter_map(|(role, path)| Some((role.clone(), path.as_str()?.to_owned())))
                        .collect();
                    Some((id.clone(), map))
                })
                .collect());
        }
        if let Some(unreadable) = state.get("unreadable").and_then(Value::as_array) {
            self.unreadable = unreadable.iter().filter_map(Value::as_str).map(str::to_owned).collect();
        }
    }

    /// Opens the review of a model, with nothing ticked.
    pub fn open_review(&mut self, ui: &mut Ui<'_>, id: &str) {
        self.open_review_for(ui, id, None);
    }

    /// Opens the review of a model, with nothing ticked, noting whether the download should
    /// auto-apply once verified and whether Silero VAD comes with an ASR model under the same consent.
    pub fn open_review_for(&mut self, ui: &mut Ui<'_>, id: &str, config: Option<&Config>) {
        if self.prepare_review(id, config) {
            ui.open_dialog(REVIEW_DIALOG);
        }
    }

    /// Prepares the same review for the screen and the running-core tests.
    pub fn prepare_review(&mut self, id: &str, config: Option<&Config>) -> bool {
        let Some(model) = self.models.iter().find(|model| model.id == id) else { return false };
        // Fill empty ASR slots. For voices the core checks the reviewed path and server state.
        let auto_apply = config.and_then(|config| {
            let expected = expected_of(config, &model.target, false)?;
            let auto = match model.target.as_str() {
                "asr" | "vad" => expected["model"].as_str().is_some_and(|path| path.trim().is_empty()),
                "diarization" | "japanese" | "multilingual" => true,
                _ => false,
            };
            auto.then_some(expected)
        });
        let companion_vad = if model.target == "asr" && config.is_some_and(|config| asr_field_empty(config, "vad_model")) {
            self.models.iter()
                .find(|entry| entry.target == "vad" && entry.notice == "silero" && entry.restrictions.is_empty())
                .map(|entry| CompanionVad {
                    after_model: id.to_owned(),
                    asr_settled: false,
                    vad_id: entry.id.clone(),
                    attempts: 0,
                    check_only: self.is_downloaded(&entry.id) && !self.unusable(&entry.id),
                    catalog_version: self.catalog_version.clone(),
                    job_id: None,
                })
        } else {
            None
        };
        self.review = Some(Review {
            model: id.to_owned(),
            catalog_version: self.catalog_version.clone(),
            consent: false,
            acknowledged: BTreeSet::new(),
            auto_apply,
            companion_vad,
            link_error: None,
        });
        self.anchor_model = Some(id.to_owned());
        self.breakdown_open = false;
        self.refusal = None;
        true
    }

    /// The review's Start: sends the download's start with the consent given in the review.
    /// True when it was sent, which is only with the consent and every restriction ticked.
    pub fn start_reviewed(&mut self, link: &CoreLink, now: Instant) -> bool {
        let Some(review) = self.review.as_ref() else { return false };
        let Some(model) = self.models.iter().find(|model| model.id == review.model).cloned() else { return false };
        if self.is_busy() || !link.is_ready() || !can_start(&model, review.consent, &review.acknowledged) {
            return false;
        }
        let request = start_request(&model, &review.catalog_version, &review.acknowledged);
        let auto_apply = review.auto_apply.clone();
        let companion_vad = review.companion_vad.clone();
        self.refusal = None;
        self.anchor_model = Some(model.id.clone());
        self.superseded_starts.remove(&model.id);
        let parsed = Result::<StartModelDownloadRequest, &'static str>::from_request(&request);
        let request_id = self.fetch.send_command(
            link,
            CoreCommand::StartModelDownload(parsed),
            Some(model.id.clone()),
            now,
        );
        if auto_apply.is_some() {
            self.track_replacement(request_id, &model.target);
        } else if companion_vad.is_some() {
            self.track_replacement(request_id, "vad");
        }
        self.review = None;
        if let Some(expected) = auto_apply {
            self.pending_apply = Some(PendingApply {
                explicit: false,
                id: model.id.clone(),
                target: model.target.clone(),
                retry_if_busy: matches!(model.target.as_str(), "asr" | "vad"),
                speaker: false,
                job_id: None,
                expected,
            });
        }
        self.companion_vad = companion_vad;
        true
    }

    fn cancellable_job(&self, id: &str) -> Option<&Job> {
        self.jobs.get(id).filter(|job| job.is_active() && job.phase != "cancelling")
    }

    /// Cancels the download of a model that runs.
    pub fn cancel(&mut self, link: &CoreLink, id: &str, now: Instant) -> bool {
        let Some(job_id) = self.cancellable_job(id).map(|job| job.job_id.clone()) else { return false };
        if self.cancellation.is_pending() { return false; }
        self.paused.retain(|selection| {
            selection.pending.as_ref().is_none_or(|pa| pa.id != id)
                && selection.companion.as_ref().is_none_or(|cv| cv.after_model != id && cv.vad_id != id)
        });
        self.late_starts.retain(|late| late.model != id);
        self.followups.retain(|step| {
            step.pending.as_ref().is_none_or(|pa| pa.id != id)
                && step.companion.as_ref().is_none_or(|cv| cv.vad_id != id && (cv.asr_settled || cv.after_model != id))
        });
        self.apply_retries.retain(|retry| retry.id != id);
        if self.pending_apply.as_ref().is_some_and(|pa| pa.id == id) {
            self.pending_apply = None;
        }
        if self.companion_vad.as_ref().is_some_and(|cv| cv.after_model == id || cv.vad_id == id) {
            self.companion_vad = None;
        }
        // The core can have committed before the cancellation arrived. Only
        // the apply reply tells whether its reviewed VAD may proceed.
        self.cancelling_job = Some((id.to_owned(), job_id.clone()));
        let cancel = (!id.is_empty() && !job_id.is_empty()).then(|| CancelModelDownloadRequest {
            id: id.to_owned(),
            job_id: job_id.clone(),
        });
        self.cancellation.cancel_command(link, CoreCommand::CancelModelDownload(cancel), Some(id.to_owned()), now);
        true
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, catalog: &Value, state: &Value) {
        fetch_flow::given(self, catalog, state);
    }

    /// Ticks the open review's boxes, for a test of the start without drawing.
    #[doc(hidden)]
    pub fn tick_for_test(&mut self, consent: bool, acknowledged: &[&str]) {
        if let Some(review) = self.review.as_mut() {
            review.consent = consent;
            review.acknowledged = acknowledged.iter().map(|kind| (*kind).to_owned()).collect();
        }
    }

    /// Opens a review without a window, for a test of the start without drawing. `catalog_version`
    /// stands for the version the review was opened with; none means the one read last.
    #[doc(hidden)]
    pub fn review_for_test(&mut self, id: &str, catalog_version: Option<&str>) {
        self.review = Some(Review {
            model: id.to_owned(),
            catalog_version: catalog_version.map_or_else(|| self.catalog_version.clone(), str::to_owned),
            consent: false,
            acknowledged: BTreeSet::new(),
            auto_apply: None,
            companion_vad: None,
            link_error: None,
        });
    }

    /// One saved choice for the whole catalog, above the groups that share it.
    pub fn layout_switch(ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, stops: &mut dyn FnMut(&cpui::Response)) {
        use model_catalog::layout;
        let saved = config.read(keys::CATALOG_LAYOUT);
        let mut selected = Some(saved.as_str());
        let label = layout::LABEL.to_string();
        ui.key("catalog-layout-switch", |ui| {
            ui.flow().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description text-secondary">{&label}</text>
                });
                ui.toggle_group(&mut selected).small().outline().aria_label(&label).children(|group| {
                    let grid = group.item("grid", layout::GRID.to_string()).response();
                    let list = group.item("list", layout::LIST.to_string()).response();
                    // Arrow keys move inside the group. Tab enters once, on the current choice.
                    stops(if list.focused() || (!grid.focused() && saved == "list") { &list } else { &grid });
                });
            });
        });
        // Pressing the selected toggle must not leave the catalog with no layout.
        if let Some(next) = selected.filter(|next| *next != saved)
            && config.write(keys::CATALOG_LAYOUT, next.to_owned()).is_ok()
        {
            ui.request_repaint();
        }
    }

    pub(crate) fn reveal_catalog(&self, ui: &mut Ui<'_>, page: &mut crate::settings_frame::PageUi<'_>) {
        page.reveal_item(ui, "models.catalog", self.scroll_anchors.first().map(|(card, _)| card), !self.fetch.catalog_answered());
    }

    /// Keeps a result that leads to the section with the list waiting until the core has said what
    /// is in it: the head alone would come into view at the end of the page, with the models under
    /// it. Without a core there is nothing to wait for.
    pub(crate) fn wait_for_list(&self, ui: &mut Ui<'_>, page: &mut crate::settings_frame::PageUi<'_>, setting: &str, ready: bool) {
        page.reveal_item(ui, setting, None, ready && !self.fetch.catalog_answered());
    }

    /// Hands the card containers drawn in this pass to a settings page's scroll anchor so banners
    /// or notices changing height above the catalog do not shift the viewed card.
    pub fn register_scroll_anchors(&mut self, page: &mut crate::settings_frame::PageUi<'_>) {
        for (card, active) in self.scroll_anchors.drain(..) {
            page.scroll_anchor(&card, active);
        }
    }

    /// Draws the list of models: each with its license and size, what its download is doing,
    /// its downloaded/in-use status, and the buttons to review, cancel or apply it.
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        stops: &mut dyn FnMut(&cpui::Response),
    ) {
        self.show_with_config(ui, theme, None, link, urls, now, stops);
    }

    /// Draws the list of models with `config` so rows distinguish "Downloaded" from "In use" and
    /// offer direct apply actions.
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_config(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        stops: &mut dyn FnMut(&cpui::Response),
    ) {
        self.show_with_config_and_navigation(ui, theme, config, link, urls, now, stops, None);
    }

    /// Whether the catalog search field currently has text (for staged Escape handling).
    pub fn has_active_search_query(&self) -> bool {
        self.catalog_view.has_query()
    }

    /// Clears the catalog search field and resets scroll/pagination.
    pub(crate) fn clear_search_query(&mut self) {
        self.catalog_view.clear_query();
    }

    /// Whether a catalog popover (tags, quantizations, or voices) was open in the previous pass.
    pub(crate) fn popover_open(&self) -> bool {
        self.catalog_view.popover_open
    }

    /// Draws the compact top-bar controls (help info, family count, GPU refresh, Grid/List toggle)
    /// inside a modal title bar.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_modal_header_controls(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        stops: &mut dyn FnMut(&cpui::Response),
        narrow: bool,
    ) {
        catalog_view::show_header_controls(self, ui, theme, config, link, stops, narrow, true);
    }

    /// Draws the full catalog inside the sidebar Models modal with fixed top chrome and a dedicated
    /// infinite-scroll container.
    #[allow(clippy::too_many_arguments)]
    pub fn show_in_modal(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        stops: &mut dyn FnMut(&cpui::Response),
        on_open_transcription: Option<&mut dyn FnMut()>,
    ) {
        catalog_view::show_catalog(
            self,
            ui,
            theme,
            config,
            link,
            urls,
            now,
            stops,
            on_open_transcription,
            true,
            true,
        );
    }

    /// Same as [`Self::show_with_config`], with an optional callback to open the Speech
    /// recognition (ASR) Settings page when switching to the bundled server fails.
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_config_and_navigation(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        stops: &mut dyn FnMut(&cpui::Response),
        on_open_transcription: Option<&mut dyn FnMut()>,
    ) {
        catalog_view::show_catalog(
            self,
            ui,
            theme,
            config,
            link,
            urls,
            now,
            stops,
            on_open_transcription,
            false,
            false,
        );
    }

    /// The button that has the probe the warnings read measure the PC again, on the user's press,
    /// and what it is doing meanwhile.
    pub fn show_hardware_refresh(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, stops: &mut dyn FnMut(&cpui::Response)) {
        segal_cpui::view!(ui, theme, {
            <row class="w-full gap-sm items-center">
                {
                    let probing = self.hardware.phase == "probing" || self.hardware_refresh.is_pending();
                    let off = probing || link.is_none_or(|link| !link.is_ready());
                    let refresh = ui.button(tr!(text::HARDWARE_REFRESH)).small().outline().disabled(off).response();
                    if !off {
                        stops(&refresh);
                    }
                    if refresh.clicked()
                        && let Some(link) = link
                    {
                        self.refresh_hardware(link);
                    }
                    if probing {
                        segal_cpui::loading_readout(ui, theme, &tr!(text::HARDWARE_PROBING).to_string(), 0);
                    }
                }
            </row>
        });
    }

    /// Whether a model for `target` has something to say in its row: it is downloaded or checked
    /// right now, or that failed.
    pub(crate) fn has_news_of(&self, target: &str) -> bool {
        let told = |id: &str| self.jobs.get(id).is_some_and(|job| job.is_active() || job.phase == "failed");
        self.models.iter().any(|model| model.target == target && told(&model.id))
    }

    /// Draws one target's models inside a fold headed by the target's group name and its
    /// total/downloaded counts (`model_catalog.group.<target>`).
    #[allow(clippy::too_many_arguments)]
    pub fn show_group(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        stops: &mut dyn FnMut(&cpui::Response),
        target: &str,
        open: &mut bool,
    ) -> RowAction {
        let ids: Vec<String> = self.models.iter().filter(|model| model.target == target).map(|model| model.id.clone()).collect();
        if ids.is_empty() {
            return RowAction::default();
        }
        let obtained = self
            .models
            .iter()
            .filter(|model| model.target == target && self.status_of(model, config).is_obtained())
            .count();
        let group = Key::find(&format!("model_catalog.group.{target}")).map_or_else(|| target.to_owned(), |key| key.to_string());
        let readout = tr!(model_catalog::GROUP_READOUT, count = ids.len(), obtained = obtained).to_string();
        let in_use = target == "vad" && self.models.iter().any(|m| m.target == target && self.status_of(m, config).is_in_use());
        let heading = if in_use {
            format!("✓ {group} · {} ({readout})", model_catalog::status::IN_USE)
        } else {
            format!("{group} ({readout})")
        };
        let help = Key::find(&format!("model_catalog.group_help.{target}")).map(|key| key.to_string());
        let mut action = RowAction::default();
        ui.key(("model-group", target), |ui| {
            ui.row().items_start().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                ui.column().w_fill().children(|ui| {
                    fold(ui, theme, &heading, open, |ui| {
                        action = self.show_rows(ui, theme, config, link, stops, Some(&ids));
                    });
                });
                if let Some(help) = &help {
                    stops(&crate::resources_page::info(ui, theme, &group, help));
                }
            });
        });
        action
    }

    /// Compares a selection in rows. Only the full, paged catalog uses the saved layout.
    /// The page draws the review by calling
    /// [`Self::after_rows`] once a frame with what its rows answered, after all of them.
    pub fn show_rows(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        stops: &mut dyn FnMut(&cpui::Response),
        only: Option<&[String]>,
    ) -> RowAction {
        if self.models.is_empty() {
            if self.fetch.catalog_answered() {
                self.fetch.show_missing(ui, theme, link.is_some_and(CoreLink::is_ready), stops, [text::LOADING, text::CATALOG_ERROR, text::CATALOG_EMPTY]);
                return Default::default();
            }
            segal_cpui::view!(ui, theme, {
                <text class="text-description text-secondary">{tr!(text::LOADING)}</text>
            });
            return RowAction::default();
        }
        let busy = self.is_busy();
        let mut action = RowAction::default();
        let mut warned = false;
        // The core downloads one model at a time: a download of a model not listed here keeps
        // these waiting, and that is said, as its own row is not shown.
        if let Some(ids) = only
            && self.jobs.iter().any(|(id, job)| job.is_active() && !ids.contains(id))
        {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&tr!(text::errors::DOWNLOAD_BUSY).to_string()} />
            });
        }
        // Limit the full Advanced list. Always keep an active job and its Cancel button visible.
        const PAGE: usize = 12;
        let limit = if only.is_none() { PAGE * (1 + self.more_pages) } else { self.models.len() };
        let picks = self.recommendations(config);
        let mut ordered: Vec<_> = self.models.iter().filter(|model| only.is_none_or(|ids| ids.contains(&model.id))).collect();
        ordered.sort_by_cached_key(|model| {
            if picks.for_model(model).is_some() { return 0; }
            if !matches!(model.target.as_str(), "asr" | "japanese" | "multilingual") { return 3; }
            let status = self.status_of(model, config);
            if status.is_in_use() { 1 } else if status.is_obtained() { 2 } else { 3 }
        });
        let visible = ordered.iter().copied().take(limit);
        let active = self.jobs.iter().filter(|(_, job)| job.is_active())
            .filter_map(|(id, _)| ordered.iter().copied().skip(limit).find(|model| &model.id == id));
        // Keep every loaded control in the page's TabStops, including those below the viewport.
        // CPUI reflows the same keyed children when the available width changes.
        let compare = only.is_some();
        let multiple = ordered.len() > 1;
        let max_bytes = ordered.iter().map(|m| m.total_bytes).max().unwrap_or_default().max(1);
        let scale = theme.ui_scaling_percent as f32 / 100.;
        let wide = compare && ui.available_width() >= 440. * scale;
        let list = compare || config.is_some_and(|config| config.read(keys::CATALOG_LAYOUT) == "list");
        if wide && multiple {
            segal_cpui::view!(ui, theme, {
                <row class="w-full gap-sm">
                    {
                        for (key, width) in [(model_catalog::COMPARE_NAME, 0.), (model_catalog::COMPARE_LICENSE, 134.),
                            (model_catalog::COMPARE_SIZE, 92.), (model_catalog::COMPARE_ACTION, 66.)] {
                            let label = ui.text(key.to_string()).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                            if width == 0. { label.w_fill(); } else { label.w(width * scale); }
                        }
                    }
                </row>
            });
        }
        let show_activity = only.is_none() && ordered.iter().any(|model| self.jobs.get(&model.id).is_some_and(|job| job.is_active() || job.phase == "failed"));
        let min_width = if show_activity { ui.available_width() } else { 300.0 * scale };
        let mut focused = None;
        let mut cancel = None;
        let mut card_anchors: Vec<(cpui::Response, bool)> = Vec::new();
        // The More button moves or disappears. Continue at the first enabled new action.
        let mut first_new = None;
        let focus_from = only.is_none().then(|| ui.local_mut("catalog-more", || None::<usize>, Option::take)).flatten();
        let anchor_model = self.anchor_model.as_deref();
        let mut card = |ui: &mut Ui<'_>, model: &CatalogModel, index: usize| {
            let mut stops = |button: &cpui::Response| {
                if button.focused() {
                    focused = Some(*button);
                }
                if first_new.is_none() && focus_from.is_some_and(|start| index >= start) {
                    first_new = Some(*button);
                }
                stops(button);
            };
            let job = self.jobs.get(&model.id);
            let status = self.status_of(model, config);
            let warning = self.warning_of(model);
            warned |= warning.is_some();
            let files_changed = job.is_some_and(|job| {
                job.phase == "failed" && matches!(job.error_code.as_deref(), Some("model_files_changed" | "model_not_downloaded"))
            });
            let style = segal_cpui::style!(theme, "w-full gap-xs");
            let style = if list {
                style.py(theme.spacing.small)
            } else {
                style.p(theme.spacing.medium).border(1.0, theme.palette.border).rounded(theme.radii.group).bg(theme.palette.surface)
            };
            let target_has_downloaded = self.models.iter().any(|other| other.target == model.target && self.is_downloaded(&other.id));
            let (_, card_resp) = ui.container(style).children_with_response(|ui| {
                let pick = picks.for_model(model).filter(|_| !target_has_downloaded);
                if model.id == "irodori-v5-pdd2-q8" {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full text-description">{text::summary::IRODORI_V5_PDD2.to_string()}</text>
                    });
                }
                let reviewable = matches!(status, ModelStatus::NotDownloaded | ModelStatus::Unreadable) || files_changed;
                let header = if wide {
                    ui.row().items_start()
                } else if show_activity && ui.available_width() >= 450. * scale {
                    ui.row().items_center()
                } else {
                    ui.column()
                };
                header.w_fill().gap(theme.spacing.small).children(|ui| {
                    let title = pick.filter(|_| warning.is_none()).map_or_else(|| model.name.clone(), |pick| pick.label());
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full font-semibold">{&title}</text>
                    });
                    if compare {
                        let p = theme.palette;
                        let size = theme.typography.description;
                        let fraction = model.total_bytes as f32 / max_bytes as f32;
                        let nc = model.license.starts_with("CC-BY-NC-");
                        let ink = if nc { p.state_warning } else if model.license == "MIT" { p.state_active } else { p.secondary_text };
                        let mut license = model.license.clone();
                        if nc { license.push_str(&format!(" {}", model_catalog::COMPARE_NC)); }
                        let badge = ui.column();
                        let badge = if wide { badge.w(134. * scale) } else { badge.w_fill() };
                        badge.children(|ui| {
                            ui.row().bg(ink.alpha(0.12)).rounded(theme.radii.group).px(5).children(|ui| {
                                ui.text(&license).w_fill().text_size(size).text_color(ink);
                            });
                        });
                        ui.column().w(92. * scale).gap(3).children(|ui| {
                            ui.text(file_size(model.total_bytes)).text_size(size);
                            if !multiple { return; }
                            ui.canvas(cpui::Sizing::FILL, 4.).pointer_events_none().paint(|draw| {
                                let (w,h) = draw.size();
                                let color = if fraction < 0.4 { p.state_active } else if fraction < 0.95 { p.primary } else { p.state_warning };
                                draw.rounded(cpui::Rect::new(0.,0.,w,h),2.,p.track);
                                draw.rounded(cpui::Rect::new(0.,0.,fraction*w,h),2.,color);
                            });
                        });
                    } else {
                        ui.flow().gap(theme.spacing.small).items_center().children(|ui| {
                            if !model.license.is_empty() {
                                let color = if model.restrictions.is_empty() { theme.palette.secondary_text } else { theme.palette.state_warning };
                                let bg = if model.restrictions.is_empty() { theme.palette.canvas } else { segal_cpui::tint_over(theme.palette.warning_tint, theme.palette.surface) };
                                ui.row().bg(bg).rounded(theme.radii.group).px(theme.spacing.small).children(|ui| {
                                    ui.text(&model.license).text_size(theme.typography.description).text_color(color);
                                });
                            }
                            segal_cpui::view!(ui, theme, {
                                <text class="text-description text-secondary">{file_size(model.total_bytes)}</text>
                            });
                        });
                    }
                    if status == ModelStatus::Working {
                        let cancelling = job.is_some_and(|job| job.phase == "cancelling");
                        let off = link.is_none() || cancelling || self.cancellation.is_pending();
                        let label = tr!(text::CANCEL_NAMED, name = &model.name).to_string();
                        // Disabled buttons have no reveal target in CPUI. Keep an anchor even
                        // while cancellation is pending or the core is disconnected.
                        let (stop, anchor) = ui.key("card-cancel", |ui| {
                            ui.row().children_with_response(|ui| {
                                ui.button(tr!(text::CANCEL)).small().outline().disabled(off).aria_label(&label).response()
                            })
                        });
                        cancel = Some(anchor);
                        if !off {
                            stops(&stop);
                        }
                        if stop.clicked() {
                            action.cancel = Some(model.id.clone());
                        }
                    } else if reviewable {
                        // Opens the review only: nothing is downloaded before its Start.
                        let label = tr!(model_catalog::REVIEW_NAMED, name = &model.name).to_string();
                        let open = ui.key("card-review", |ui| {
                            let review = if job.is_some_and(|job| job.phase == "failed") { text::RETRY_REVIEW } else { text::REVIEW };
                            let button = if compare {
                                ui.button("").icon(cpui::IconName::Download).icon_only().tooltip(&label)
                            } else {
                                ui.button(review.to_string())
                            };
                            button.small().outline().disabled(busy).aria_label(&label).response()
                        });
                        if !busy {
                            stops(&open);
                        }
                        if open.clicked() {
                            action.review = Some(model.id.clone());
                        }
                    } else if wide {
                        ui.column().w(66. * scale).children(|_| {});
                    }
                });
                if let Some(warning) = &warning {
                    show_warning(ui, theme, warning);
                }
                if let Some(pick) = pick {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full text-description text-secondary">{picks.card_reason(pick)}</text>
                    });
                }
                if self.companion_error.as_ref().is_some_and(|(id, _)| id == &model.id)
                    && let Some(error) = self.companion_error()
                {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Warning} message={&error} />
                    });
                }
                for (id, code) in self.apply_results.values().filter_map(|result| result.failure.as_ref()) {
                    if id != &model.id { continue; }
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Failed} message={&error_words(code)} />
                    });
                }
                if !model.voices.is_empty() {
                    let sep = tr!(astarot_i18n::keys::companion::LIST_SEPARATOR).to_string();
                    let names: Vec<&str> = model.voices.iter().map(|voice| voice.name.as_str()).collect();
                    ui.text(tr!(model_catalog::VOICEVOX_CHARACTERS, names = names.join(&sep)).to_string())
                        .w_fill()
                        .text_size(theme.typography.description);
                    let limited: Vec<&str> = model
                        .voices
                        .iter()
                        .filter(|voice| voice.restrictions.iter().any(|kind| matches!(kind.as_str(), "personal_non_commercial" | "company_use_needs_permission" | "commercial_use_needs_permission" | "no_audio_works")))
                        .map(|voice| voice.name.as_str())
                        .collect();
                    if !limited.is_empty() {
                        ui.text(tr!(model_catalog::VOICEVOX_LIMITED, names = limited.join(&sep)).to_string())
                            .w_fill()
                            .text_size(theme.typography.description)
                            .text_color(theme.palette.secondary_text);
                    }
                }
                match status {
                    ModelStatus::Working => {
                        if let Some(job) = job {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={job.tone()} message={&job.words()} />
                            });
                            if job.is_active() && job.phase != "cancelling" {
                                let fraction = (job.total_bytes > 0).then(|| job.received_bytes as f64 / job.total_bytes as f64);
                                progress(ui, theme, ReadoutTone::Info, &tr!(text::PROGRESS).to_string(), fraction);
                            }
                        }
                    }
                    ModelStatus::Unreadable => {
                        if let Some(error) = job.filter(|job| job.phase == "failed").and_then(Job::error_words) {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={&error} />
                            });
                        }
                        if let Some(key) = status.key() {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={status.tone()} message={&key.to_string()} />
                            });
                        }
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description text-secondary">{tr!(model_catalog::UNREADABLE)}</text>
                        });
                    }
                    ModelStatus::NotDownloaded => {
                        if let Some(job) = job {
                            if job.phase == "failed" {
                                ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(segal_cpui::tint_over(theme.palette.failed_tint, theme.palette.surface)).rounded(theme.radii.control).children(|ui| {
                                    let error = job.error_words().map_or_else(|| job.words(), |cause| format!("{} {cause}", job.words()));
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Failed} message={&error} />
                                    });
                                    if job.action == "download" && job.error_code.is_none() {
                                        segal_cpui::view!(ui, theme, {
                                            <text class="w-full text-description">{text::SETTINGS_UNCHANGED.to_string()}</text>
                                        });
                                    }
                                });
                            } else {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={job.tone()} message={&job.words()} />
                                });
                            }
                        }
                    }
                    _ => {
                        if let Some(key) = status.key() {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={status.tone()} message={&key.to_string()} />
                            });
                        }
                        if let Some(job) = job.filter(|job| job.phase == "failed") {
                            if let Some(error) = job.error_words() {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&error} />
                                });
                            }
                        }
                    }
                }
                if status != ModelStatus::Working && !reviewable && config.is_some() {
                    let target_busy = link.is_some_and(|link| link.backend().core().model_target_busy(&model.target));
                    let can_apply = link.is_some_and(CoreLink::is_ready) && !busy && !target_busy;
                    if model.target == "asr" {
                        let need_mic = !matches!(status, ModelStatus::InUseMic | ModelStatus::InUseBoth);
                        let need_speaker = !matches!(status, ModelStatus::InUseSpeaker | ModelStatus::InUseBoth);
                        if need_mic || need_speaker {
                            if target_busy {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Info} message={&error_words("model_target_busy")} />
                                });
                            }
                            // The button of what this model is recommended for stands out.
                            let for_speaker = !need_mic || picks.only_for_listening(model);
                            ui.key("card-use-asr", |ui| {
                                ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                                    if need_mic {
                                        let label = tr!(model_catalog::use_for::MIC_NAMED, name = &model.name).to_string();
                                        let button = ui.button(tr!(model_catalog::use_for::MIC)).small();
                                        let button = if for_speaker { button.outline() } else { button.primary() };
                                        let button = button.disabled(!can_apply).aria_label(&label).response();
                                        if can_apply {
                                            stops(&button);
                                        }
                                        if button.clicked() && can_apply {
                                            action.apply = Some((model.id.clone(), false));
                                        }
                                    }
                                    if need_speaker {
                                        let label = tr!(model_catalog::use_for::SPEAKER_NAMED, name = &model.name).to_string();
                                        let button = ui.button(tr!(model_catalog::use_for::SPEAKER)).small();
                                        let button = if for_speaker { button.primary() } else { button.outline() };
                                        let button = button.disabled(!can_apply).aria_label(&label).response();
                                        if can_apply {
                                            stops(&button);
                                        }
                                        if button.clicked() && can_apply {
                                            action.apply = Some((model.id.clone(), true));
                                        }
                                    }
                                });
                            });
                        }
                    } else if !status.is_in_use()
                        && matches!(model.target.as_str(), "vad" | "diarization" | "japanese" | "multilingual")
                    {
                        if target_busy {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Info} message={&error_words("model_target_busy")} />
                            });
                        }
                        let label = tr!(model_catalog::USE_NAMED, name = &model.name).to_string();
                        let button = ui.key("card-use", |ui| {
                            ui.button(tr!(model_catalog::USE)).small().primary().disabled(!can_apply).aria_label(&label).response()
                        });
                        if can_apply {
                            stops(&button);
                        }
                        if button.clicked() && can_apply {
                            action.apply = Some((model.id.clone(), false));
                        }
                    }
                }
            });
            card_anchors.push((card_resp, status == ModelStatus::Working || anchor_model == Some(model.id.as_str())));
        };
        let (_, area) = ui.key("catalog-cards", |ui| {
            let catalog = if list {
                ui.column().w_fill()
            } else {
                ui.grid(min_width).items_stretch().gap(theme.spacing.small)
            };
            catalog.children_with_response(|ui| {
                for (index, model) in visible.chain(active).enumerate() {
                    ui.key(("model-card", &model.id), |ui| {
                        card(ui, model, index);
                        if list {
                            segal_cpui::view!(ui, theme, {
                                <separator />
                            });
                        }
                    });
                }
            })
        });
        let fresh_pass = only.is_none()
            || card_anchors
                .first()
                .is_some_and(|(first, _)| self.scroll_anchors.iter().any(|(existing, _)| existing.id() == first.id()));
        if fresh_pass {
            self.scroll_anchors = card_anchors;
        } else {
            self.scroll_anchors.extend(card_anchors);
        }
        // Restore the reading position after reflow (resize, grid/list switch or Show more),
        // without pulling the user on download start, progress or completion.
        let layout = (area.rect().w, list, min_width, limit);
        let changed = ui.local_mut(("catalog-layout", area.id()), || layout, |last| std::mem::replace(last, layout) != layout);
        if let Some(button) = first_new {
            ui.focus(&button);
        } else if changed && let Some(button) = focused.or(cancel) {
            ui.scroll_into_view(&button);
        }
        if limit < self.models.len() {
            let more = ui.button(astarot_i18n::keys::cpui::MORE_MODELS.to_string()).outline().response();
            stops(&more);
            if more.clicked() {
                if more.focused() {
                    ui.local_mut("catalog-more", || None, |start| *start = Some(limit));
                }
                self.more_pages += 1;
                ui.request_repaint();
            }
        }
        // A page's own list that warns has the way to measure again too: one who changed the
        // GPU need not go to the advanced page for it.
        if only.is_some() && warned {
            self.show_hardware_refresh(ui, theme, link, stops);
        }
        action
    }

    /// What follows the rows of a frame: opens the review, sends a cancel or apply a row asked
    /// for, and draws the review and any bundled-server proposal while open. Once a frame, after every row.
    #[allow(clippy::too_many_arguments)]
    pub fn after_rows(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        pressed: RowAction,
    ) {
        self.after_rows_with_navigation(ui, theme, config, link, urls, now, pressed, None);
    }

    /// Same as [`Self::after_rows`], with an optional callback to open the Speech recognition
    /// (ASR) Settings page when switching to the bundled server fails.
    #[allow(clippy::too_many_arguments)]
    pub fn after_rows_with_navigation(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: Option<&Config>,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        pressed: RowAction,
        on_open_transcription: Option<&mut dyn FnMut()>,
    ) {
        if let Some(id) = pressed.review {
            self.open_review_for(ui, &id, config);
        }
        use astarot_i18n::keys::cpui::safeguard;
        if let Some(id) = pressed.cancel
            && let Some(job) = self.cancellable_job(&id)
        {
            // Verifying an existing file has no partial download to lose.
            if job.action == "verify" {
                if let Some(link) = link {
                    self.cancel(link, &id, now);
                }
            } else {
                self.cancel_target = Some((id, job.job_id.clone()));
                ui.open_dialog(CANCEL_DIALOG);
            }
        }
        if let Some((id, job_id)) = self.cancel_target.take()
            && ui.is_dialog_open(CANCEL_DIALOG)
        {
            // A replacement job for the same model needs its own confirmation.
            if let Some(link) = link
                && self.cancellable_job(&id).is_some_and(|job| job.job_id == job_id)
                && let Some(model) = self.models.iter().find(|model| model.id == id)
            {
                let title = tr!(safeguard::CANCEL_DOWNLOAD, name = &model.name).to_string();
                if crate::confirm::ask(ui, theme, CANCEL_DIALOG, &title, Some(&safeguard::CANCEL_SCOPE.to_string()), &safeguard::STOP_DOWNLOAD.to_string()) {
                    self.cancel(link, &id, now);
                } else if ui.is_dialog_open(CANCEL_DIALOG) {
                    self.cancel_target = Some((id, job_id));
                }
            } else {
                ui.close_dialog(CANCEL_DIALOG);
            }
        }
        if let (Some((id, speaker)), Some(link), Some(config)) = (pressed.apply, link, config) {
            self.use_model(link, &id, speaker, config, now);
        }
        // Keep CANCEL_DIALOG, REVIEW_DIALOG, and the bundled-ASR proposal mutually exclusive.
        if !ui.is_dialog_open(CANCEL_DIALOG) {
            self.show_review(ui, theme, link, urls, now);
            if !ui.is_dialog_open(REVIEW_DIALOG) {
                self.show_bundled_proposal(ui, theme, link, config, on_open_transcription);
            }
        }
    }

    /// Draws the post-ASR-apply bundled-server proposal dialog when active.
    pub fn show_bundled_proposal(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        config: Option<&Config>,
        on_open_transcription: Option<&mut dyn FnMut()>,
    ) {
        self.bundled_proposal.show(ui, theme, link, config, on_open_transcription);
    }

    /// The review of the model being reviewed, while its dialog is open.
    fn show_review(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        let Some(mut review) = review_in(ui, REVIEW_DIALOG, &mut self.review) else { return };
        let Some(model) = self.models.iter().find(|model| model.id == review.model).cloned() else {
            ui.close_dialog(REVIEW_DIALOG);
            return;
        };
        let companion = review
            .companion_vad
            .as_ref()
            .and_then(|cv| self.models.iter().find(|entry| entry.id == cv.vad_id).cloned());
        let busy = self.is_busy();
        let warning = self.warning_of(&model);
        let mut breakdown_open = self.breakdown_open;
        let (mut back, mut start) = (false, false);
        let title = tr!(text::WARNING_TITLE).to_string();
        dialog(ui, theme, REVIEW_DIALOG, &title, |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-sm">
                    {
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full font-semibold">{&model.name}</text>
                        });
                        let mut hosts = Vec::new();
                        for source in &model.sources {
                            let host = source.split_once("://").map_or(source.as_str(), |(_, rest)| rest.split('/').next().unwrap_or_default());
                            if !hosts.contains(&host) {
                                hosts.push(host);
                            }
                        }
                        let mut metrics = [(text::REVIEW_SIZE, file_size(model.total_bytes)), (text::REVIEW_LICENSE, model.license.clone()), (text::REVIEW_HOST, hosts.join(" · "))];
                        if let Some(w) = &warning && let (Some(need), Some(have)) = (w.required, w.available) {
                            segal_cpui::view!(ui, theme, {
                                <text class="w-full text-description">{format!("{} · {}", model.license, hosts.join(" · "))}</text>
                            });
                            metrics[1] = (text::MEMORY_NEED, model_hardware::gib(need));
                            let mut amount = model_hardware::gib(have);
                            if let Some(bytes) = w.reserve {
                                amount.push_str(&format!("\n{}", tr!(text::RESERVE_AMOUNT, size = model_hardware::gib(bytes))));
                            }
                            metrics[2] = (text::MEMORY_HAVE, amount);
                        }
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full gap-sm">
                                {
                                    for (label, value) in metrics {
                                        segal_cpui::view!(ui, theme, {
                                            <col class="w-full p-sm gap-xs bg-surface rounded-control">
                                                <text class="text-description text-secondary">{label.to_string()}</text>
                                                <text class="w-full font-semibold">{if value.is_empty() { "—" } else { &value }}</text>
                                            </col>
                                        });
                                    }
                                }
                            </row>
                        });
                        if review.auto_apply.is_some() {
                            segal_cpui::view!(ui, theme, {
                                <text class="text-description">{tr!(text::APPLY_AFTER_DOWNLOAD)}</text>
                            });
                        }
                        if let Some(companion) = &companion {
                            segal_cpui::view!(ui, theme, {
                                <text>{companion.summary()}</text>
                            });
                            let note = if review.companion_vad.as_ref().is_some_and(|cv| cv.check_only) {
                                text::CHECK_VAD
                            } else {
                                text::WITH_VAD
                            };
                            segal_cpui::view!(ui, theme, {
                                <text class="text-description">{note.to_string()}</text>
                            });
                        }
                        if warning.is_some() || !model.restrictions.is_empty() {
                            segal_cpui::components::status_banner(ui, theme, ReadoutTone::Warning, |ui| {
                                // Only a guide: the download can still be agreed to and started.
                                if let Some(warning) = &warning {
                                    show_warning(ui, theme, warning);
                                }
                                for kind in &model.restrictions {
                                    let known = if RESTRICTIONS.contains(&kind.as_str()) { kind.as_str() } else { "other" };
                                    let title = model.restriction_words(known, "title").unwrap_or_default();
                                    let note = model.restriction_words(known, "note").unwrap_or_default();
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Warning} message={&title} />
                                        <text class="w-full text-description">{note}</text>
                                    });
                                }
                            });
                        }
                        let notice_key = Key::find(&format!("model_downloads.notice_{}", model.notice)).filter(|key| key.variables().is_empty());
                        let connection =
                            if model.target == "voicevox" { text::CONNECTION_NOTICE_VOICEVOX } else { text::CONNECTION_NOTICE };
                        // Layer 2: required legal/usage constraints and network notice in a
                        // bordered surface card (no left bar) so key terms stay scannable.
                        ui.column()
                            .w_fill()
                            .p(theme.spacing.small)
                            .gap(theme.spacing.xsmall)
                            .bg(theme.palette.surface)
                            .rounded(theme.radii.control)
                            .border(1.0, theme.palette.border)
                            .children(|ui| {
                                if let Some(notice) = notice_key {
                                    segal_cpui::view!(ui, theme, {
                                        <text class="w-full text-description">{notice.to_string()}</text>
                                    });
                                }
                                segal_cpui::view!(ui, theme, {
                                    <text class="w-full text-description text-secondary">{connection.to_string()}</text>
                                });
                            });

                        let breakdown = tr!(text::BREAKDOWN).to_string();
                        let listed: Vec<&CatalogModel> = std::iter::once(&model).chain(companion.as_ref()).collect();
                        fold(ui, theme, &breakdown, &mut breakdown_open, |ui| {
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-xs">
                                    {
                                        for entry in &listed {
                                            if companion.is_some() {
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="font-semibold text-description">{&entry.name}</text>
                                                });
                                            }
                                            if let Some(tech) = Key::find(&format!("model_downloads.tech_{}", entry.notice)).filter(|key| key.variables().is_empty()) {
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="font-semibold text-description">{tr!(text::TECH_DETAILS)}</text>
                                                    <text class="w-full text-description">{tech.to_string()}</text>
                                                });
                                            }
                                            if !entry.provider.is_empty() {
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="text-description">{tr!(text::PROVIDER, provider = &entry.provider)}</text>
                                                });
                                            }
                                            segal_cpui::view!(ui, theme, {
                                                <text class="text-description">{tr!(text::SOURCE)}</text>
                                            });
                                            links(ui, theme, urls, &entry.sources, &mut review.link_error);
                                            segal_cpui::view!(ui, theme, {
                                                <text class="text-description">{tr!(text::LICENSE_LINKS)}</text>
                                            });
                                            links(ui, theme, urls, &entry.licenses, &mut review.link_error);
                                            segal_cpui::view!(ui, theme, {
                                                <text class="text-description">{tr!(text::DESTINATION)}</text>
                                                <text class="font-mono text-description select-text">{&entry.destination}</text>
                                            });
                                            for (filename, size) in &entry.artifacts {
                                                let exact = tr!(text::EXACT_BYTES, bytes = grouped(*size)).to_string();
                                                let line = format!("{filename} · {exact} ({})", file_size(*size));
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="font-mono text-description">{line}</text>
                                                });
                                            }
                                        }
                                        segal_cpui::view!(ui, theme, {
                                            <text class="text-description">{tr!(text::NO_START)}</text>
                                        });
                                    }
                                </col>
                            });
                        });
                        if let Some(url) = &review.link_error {
                            segal_cpui::components::status_banner(ui, theme, ReadoutTone::Failed, |ui| {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&tr!(text::LINK_ERROR).to_string()} />
                                    <row class="w-full items-center gap-sm">
                                        {
                                            segal_cpui::view!(ui, theme, {
                                                <text class="w-full font-mono text-description select-text">{url}</text>
                                            });
                                            if ui.button(text::COPY_ADDRESS.to_string()).small().outline().clicked() {
                                                ui.copy_text(url);
                                            }
                                        }
                                    </row>
                                });
                            });
                        }

                        crate::first_run::wrapped_checkbox(ui, theme, &mut review.consent, &text::CONSENT.to_string(), false);
                        // One more box per restriction, each ticked on its own. A kind without words
                        // has no box, so it can never be acknowledged.
                        for kind in model.restrictions.iter().filter(|kind| RESTRICTIONS.contains(&kind.as_str())) {
                            let Some(words) = model.restriction_words(kind, "acknowledge") else { continue };
                            let mut ticked = review.acknowledged.contains(kind);
                            if crate::first_run::wrapped_checkbox(ui, theme, &mut ticked, &words, false).changed() {
                                if ticked {
                                    review.acknowledged.insert(kind.clone());
                                } else {
                                    review.acknowledged.remove(kind);
                                }
                            }
                        }
                        let agreed = can_start(&model, review.consent, &review.acknowledged);
                        let (back_words, start_words) = (text::BACK.to_string(), text::START.to_string());
                        (back, start) = review_buttons(ui, theme.spacing.small, &back_words, &start_words, agreed, busy);
                    }
                </col>
            });
        });
        self.breakdown_open = breakdown_open;
        fetch_flow::end_review(self, ui, review, (back, start), link, now);
    }
}

/// Why a model may be too heavy for this PC, in words: the shipping card's note, with the figures
/// of the device compared.
pub fn warning_words(warning: &Warning) -> String {
    use astarot_i18n::keys::model_catalog::hardware_warning as words;
    let figure = |bytes: Option<u64>| model_hardware::gib(bytes.unwrap_or(0));
    let (required, available, reserve) = (figure(warning.required), figure(warning.available), figure(warning.reserve));
    let reason = match warning.reason {
        Reason::LowMemory if warning.on_cpu => tr!(words::LOW_MEMORY_CPU, required = required, available = available, reserve = reserve).to_string(),
        Reason::LowMemory => tr!(words::LOW_MEMORY_GPU, required = required, available = available, reserve = reserve).to_string(),
        Reason::NoGpu => tr!(words::NO_GPU).to_string(),
        Reason::CpuSetting => tr!(words::CPU_SETTING).to_string(),
    };
    tr!(words::NOTE, reason = reason).to_string()
}

/// The warning of a model that may be too heavy: its mark, and why.
fn show_warning(ui: &mut Ui<'_>, theme: &SegalTheme, warning: &Warning) {
    use astarot_i18n::keys::model_catalog::hardware_warning as words;
    segal_cpui::view!(ui, theme, {
        <status_readout tone={ReadoutTone::Warning} message={&tr!(words::BADGE).to_string()} />
        <text class="text-description">{warning_words(warning)}</text>
    });
}

/// The links of a list, a paragraph each: a long address goes on in the next line. A link that
/// cannot be opened is kept to be shown, so that it can be copied.
pub(crate) fn links(ui: &mut Ui<'_>, theme: &SegalTheme, urls: &dyn UrlOpener, list: &[String], failed: &mut Option<String>) {
    for url in list {
        let link = ui.rich_text(|text| { text.link(url, ()); }).w_fill().text_size(theme.typography.description);
        if link.clicked_key().is_some() && urls.open(url).is_err() {
            *failed = Some(url.clone());
        }
    }
}

fetch_flow::fetched!(
    ModelDownloads,
    Review,
    CoreCommand::GetModelDownloadCatalog,
    CoreCommand::GetModelDownloadState,
    "download_failed",
    REVIEW_DIALOG
);

#[cfg(test)]
mod tests {
    use super::*;

    fn model(restrictions: &[&str]) -> CatalogModel {
        CatalogModel::parse(&json!({
            "id": "nllb", "name": "NLLB-200", "target": "translation", "total_bytes": 650_000_000u64,
            "license": "CC-BY-NC-4.0", "restrictions": restrictions, "source": "https://huggingface.co/a/b",
            "licenses": ["https://huggingface.co/a/b"], "destination": "downloaded_models/nllb/1",
            "artifacts": [{ "filename": "model.bin", "size": 1234567 }], "notice": "nllb",
        }))
        .expect("a model")
    }

    fn ticked(kinds: &[&str]) -> BTreeSet<String> {
        kinds.iter().map(|kind| (*kind).to_owned()).collect()
    }

    #[test]
    fn a_ready_job_cannot_replace_a_missing_file_in_the_latest_inventory() {
        let mut list = ModelDownloads::default();
        let jobs = json!({"asr":{"job_id":"1","phase":"ready","paths":{"model":"old.gguf"}}});
        list.set_for_test(&json!({"models":[{"id":"asr","name":"ASR","target":"asr","total_bytes":1,"license":"MIT"}]}),
            &json!({"jobs":jobs}));
        assert_eq!(list.downloaded_path("asr", "model"), Some("old.gguf"));
        list.apply_state(&json!({"jobs":jobs,"downloaded":{"asr":{"model":"new.gguf"}}}));
        assert_eq!(list.downloaded_path("asr", "model"), Some("new.gguf"));
        assert_eq!(list.status_of(&list.models[0], None), ModelStatus::Ready);
        list.apply_state(&json!({"jobs":jobs,"downloaded":{}}));
        assert!(list.downloaded_models("asr").is_empty());
        assert_eq!(list.status_of(&list.models[0], None), ModelStatus::NotDownloaded);
    }

    #[test]
    fn an_empty_job_snapshot_clears_only_the_progress_warning() {
        let mut list = ModelDownloads::default();
        list.abandon_stalled_progress();
        assert!(list.refusal.is_some());
        list.apply_state(&json!({"downloaded":{}}));
        assert!(list.refusal.is_some());
        list.apply_state(&json!({"jobs":{}}));
        assert!(list.refusal.is_none());
        list.refused("download_busy".into());
        list.apply_state(&json!({"jobs":{}}));
        assert!(matches!(list.refusal, Some(Refusal::Code(ref code)) if code == "download_busy"));
    }

    #[test]
    fn a_saved_path_with_trailing_spaces_is_not_the_downloaded_file() {
        let mut downloads = ModelDownloads::default();
        downloads.set_for_test(&json!({"models":[{"id":"asr","name":"ASR","target":"asr","total_bytes":1,"license":"MIT"}]}),
            &json!({"downloaded":{"asr":{"model":"/models/asr.gguf"}}}));
        assert_eq!(downloads.find_by_path("asr", "/models/asr.gguf").unwrap().id, "asr");
        assert!(downloads.find_by_path("asr", "/models/asr.gguf ").is_none());
    }

    #[test]
    fn only_a_download_is_said_to_download() {
        for (action, phase, words) in [
            ("download", "queued", text::PHASE_DOWNLOADING),
            ("download", "downloading", text::PHASE_DOWNLOADING),
            ("download", "verifying", APPLYING),
            ("check", "queued", APPLYING),
            ("verify", "queued", APPLYING),
        ] {
            let mut list = ModelDownloads::default();
            list.set_for_test(&json!({}), &json!({"jobs":{"asr":{"job_id":"a","action":action,"phase":phase}}}));
            assert_eq!(list.waits_for(), words, "{action} {phase}");
        }
    }

    /// The field that a download fills says how far it is. The others keep what they show.
    #[test]
    fn a_field_shows_the_work_of_its_own_model() {
        let _language = astarot_i18n::testing::use_language("en");
        let catalog = json!({"models":[
            {"id":"heard","name":"ASR","target":"asr","total_bytes":200,"license":"MIT"},
            {"id":"voice","name":"TTS","target":"japanese","total_bytes":200,"license":"MIT"},
        ]});
        let job = |id: &str, phase: &str, received: u64| json!({"jobs":{id:{"job_id":"a","action":"download","phase":phase,"received_bytes":received,"total_bytes":200}}});
        let mut list = ModelDownloads::default();
        list.set_for_test(&catalog, &json!({"jobs":{}}));
        assert_eq!(list.field_work("asr"), None);

        list.apply_state(&job("voice", "downloading", 91));
        let own = list.field_work("japanese").expect("its own model");
        assert_eq!((own.own, own.fraction, own.with_amount.as_deref()), (true, Some(0.455), Some("Downloading model… (45%)")));
        for other in ["asr", "asr_listening", "multilingual"] {
            assert_eq!(list.field_work(other).map(|work| (work.own, work.fraction)), Some((false, None)), "{other}");
        }

        // A recognizer fills the field it was taken for.
        list.apply_state(&job("heard", "downloading", 200));
        assert_eq!(list.field_work("asr").unwrap().with_amount.as_deref(), Some("Downloading model… (100%)"));
        list.pending_apply = Some(PendingApply {
            explicit: false, id: "heard".into(), target: "asr".into(), speaker: true, retry_if_busy: false, job_id: Some("a".into()), expected: Value::Null,
        });
        assert_eq!(["asr", "asr_listening"].map(|field| list.field_work(field).unwrap().own), [false, true]);
        // Once it is here it is applied, and nobody can tell how long that takes.
        list.apply_state(&job("heard", "verifying", 200));
        let applied = list.field_work("asr_listening").unwrap();
        assert_eq!((applied.words, applied.fraction, applied.own), (APPLYING.to_string(), None, true));
    }

    #[test]
    fn mic_start_waits_for_the_selected_recognizer_before_language_validation() {
        let mut list = ModelDownloads::default();
        list.set_for_test(&json!({}), &json!({"jobs":{"new":{"job_id":"check","action":"verify","phase":"verifying"}}}));
        let selection = PendingApply {
            explicit: true, id: "new".into(), target: "asr".into(), speaker: false, retry_if_busy: false,
            job_id: Some("check".into()), expected: json!({"model":"previous"}),
        };
        list.pending_apply = Some(selection.clone());
        assert!(list.mic_model_changing());
        list.pending_apply = None;
        let apply = ApplyRequest {
            destination: selection.destination().into(), request_id: RequestId::for_test(1),
            id: selection.id, job_id: "check".into(), slot: RequestSlot::default(),
            sent: Instant::now(), expired: false, retry_if_busy: false, companion: None,
            expected: selection.expected,
        };
        list.track_apply(true, apply);
        assert!(list.mic_model_changing());
        let applied = list.applying.pop().unwrap();
        list.finish_apply(applied, &json!({"jobs":{"new":{"job_id":"check","phase":"applied"}}}));
        assert!(!list.mic_model_changing());
    }

    #[test]
    fn mic_start_waits_for_the_check_of_a_download_and_not_for_the_download() {
        let mut list = ModelDownloads::default();
        let download = |job: Option<&str>| PendingApply {
            explicit: false, id: "new".into(), target: "asr".into(), speaker: false, retry_if_busy: true,
            job_id: job.map(Into::into), expected: json!({"model":""}),
        };
        list.pending_apply = Some(download(None));
        assert!(!list.mic_model_changing(), "the start of the download is not answered yet");
        list.pending_apply = Some(download(Some("a")));
        for (phase, waits) in [("queued", false), ("downloading", false), ("verifying", true), ("ready", true)] {
            list.set_for_test(&json!({}), &json!({"jobs":{"new":{"job_id":"a","action":"download","phase":phase}}}));
            assert_eq!(list.mic_model_changing(), waits, "{phase}");
        }
    }

    /// The other input can have used up the job of a download, and Silero VAD can be here already.
    /// Both are checked again before they are applied, and the model of another job says nothing
    /// about them.
    #[test]
    fn mic_start_waits_for_a_model_that_is_here_also_while_another_one_downloads() {
        let mut list = ModelDownloads::default();
        let pending = |target: &str, job: Option<&str>| PendingApply {
            explicit: false, id: "here".into(), target: target.into(), speaker: false, retry_if_busy: true,
            job_id: job.map(Into::into), expected: json!({"model":""}),
        };
        let downloaded = json!({"here":{"asr":"/models/here.gguf"}});
        for target in ["asr", "vad"] {
            list.set_for_test(&json!({}), &json!({"jobs":{}, "downloaded":downloaded}));
            list.pending_apply = Some(pending(target, None));
            assert!(list.mic_model_changing(), "the request to check {target} is not answered yet");
            list.pending_apply = Some(pending(target, Some("a")));
            list.set_for_test(&json!({}), &json!({"downloaded":downloaded, "jobs":{
                "here":{"job_id":"a","action":"verify","phase":"ready"},
                "other":{"job_id":"b","action":"download","phase":"downloading"},
            }}));
            assert!(list.mic_model_changing(), "{target} is checked and waits to be applied");
        }
    }

    #[test]
    fn a_download_completes_recognition_only_with_what_the_settings_already_have() {
        let (dir, config) = choices::tests::memory_config();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"GGUF").unwrap();
            path.to_str().unwrap().to_owned()
        };
        let (asr, vad) = (file("asr.gguf"), file("vad.gguf"));
        let gone = dir.path().join("gone.gguf");
        let gone = gone.to_str().unwrap();
        for (target, speaker, server, model, vad_model, completes) in [
            ("asr", false, "bundled", "", vad.as_str(), true),
            ("vad", false, "bundled", asr.as_str(), "", true),
            ("asr", false, "bundled", "", "", false),
            ("vad", false, "bundled", "", "", false),
            // For Listening alone. Mic input still has no recognizer.
            ("asr", true, "bundled", "", vad.as_str(), false),
            // The settings name a file that is no longer there.
            ("asr", false, "bundled", "", gone, false),
            ("vad", false, "bundled", gone, "", false),
            // A server of the user's own takes neither model.
            ("asr", false, "external", "", vad.as_str(), false),
            ("vad", false, "external", asr.as_str(), "", false),
        ] {
            config.update("SPEECH_SERVER_SETTINGS", |saved| {
                let mut saved = saved.clone();
                saved["profiles"]["asr"]["model"] = json!(model);
                saved["profiles"]["asr"]["vad_model"] = json!(vad_model);
                saved
            });
            config.update("REALTIME_ASR_SETTINGS", |saved| {
                let mut saved = saved.clone();
                saved["server"] = json!(server);
                saved
            });
            let mut list = ModelDownloads::default();
            assert!(!list.complete_recognition(&config, Feature::MicInput));
            list.pending_apply = Some(PendingApply {
                explicit: true, id: "new".into(), target: target.into(), speaker, retry_if_busy: false,
                job_id: Some("check".into()), expected: json!({"model":""}),
            });
            for feature in [Feature::MicInput, Feature::Listening] {
                assert_eq!(list.complete_recognition(&config, feature), completes, "{feature:?}: {target} for Listening alone: {speaker}, with {model:?} and {vad_model:?} on the {server} server");
            }
        }
    }

    #[test]
    fn a_step_the_core_put_off_still_completes_recognition() {
        let (dir, config) = choices::tests::memory_config();
        let now = Instant::now();
        let companion = CompanionVad {
            after_model: "asr".into(), asr_settled: false, vad_id: "vad".into(),
            check_only: false, attempts: 0, catalog_version: "v1".into(), job_id: Some("first".into()),
        };
        let apply = || ApplyRequest {
            expected: json!({"model":""}), destination: "asr".into(), request_id: RequestId::for_test(1), id: "asr".into(),
            job_id: "first".into(), slot: RequestSlot::default(), sent: now, expired: false, retry_if_busy: true,
            companion: Some(companion.clone()),
        };
        let mut list = ModelDownloads::default();
        list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"ready"}}}));

        // The core was busy with another model.
        list.reject_apply(apply(), "download_busy");
        assert!(list.complete_recognition(&config, Feature::MicInput), "the apply waits for its turn");
        assert!(list.restore_followup(now));
        assert!(list.apply_read.is_some());
        assert!(list.complete_recognition(&config, Feature::MicInput), "the job is read again before the apply");
        let retry = list.apply_read.take().unwrap();
        list.resume_auto_apply(retry);
        assert!(list.complete_recognition(&config, Feature::MicInput), "the apply is about to be sent again");

        // The recognizer is applied. The VAD model of the same consent waits for its turn.
        config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let path = dir.path().join("asr.gguf");
            std::fs::write(&path, b"GGUF").unwrap();
            let mut saved = saved.clone();
            saved["profiles"]["asr"]["model"] = json!(path);
            saved
        });
        let mut list = ModelDownloads::default();
        list.finish_apply(apply(), &json!({"jobs":{"asr":{"job_id":"first","phase":"applied"}}}));
        assert!(list.companion_vad.is_none());
        assert!(list.complete_recognition(&config, Feature::MicInput), "the VAD model has yet to start");

        // An apply without an answer in time is not waited for.
        let mut list = ModelDownloads::default();
        list.applying.push(apply());
        assert!(list.complete_recognition(&config, Feature::MicInput));
        assert!(list.applying[0].expire(now + REQUEST_WAIT));
        assert!(!list.complete_recognition(&config, Feature::MicInput));
    }

    #[test]
    fn a_download_completes_an_input_only_with_the_models_that_it_loads() {
        let (dir, config) = choices::tests::memory_config();
        let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let (asr, own, gone) = (path("asr.gguf"), path("own.gguf"), path("gone.gguf"));
        for there in [&asr, &own] {
            std::fs::write(there, b"GGUF").unwrap();
        }
        let (asr, own, gone) = (asr.as_str(), own.as_str(), gone.as_str());
        for (target, model, listening_model, diarization_model, completes) in [
            ("vad", asr, "", "", [true, true]),
            ("vad", asr, own, "", [true, true]),
            ("vad", asr, gone, "", [true, false]),
            ("vad", gone, own, "", [false, true]),
            ("asr", "", own, "", [true, true]),
            ("asr", "", gone, "", [true, false]),
            // One server hears both inputs, and tells speakers apart.
            ("vad", asr, "", gone, [false, false]),
            ("vad", asr, asr, gone, [false, false]),
            // Listening's own server does.
            ("vad", asr, own, gone, [true, false]),
            ("vad", asr, own, asr, [true, true]),
        ] {
            config.update("SPEECH_SERVER_SETTINGS", |saved| {
                let mut saved = saved.clone();
                let row = &mut saved["profiles"]["asr"];
                row["model"] = json!(model);
                row["listening_model"] = json!(listening_model);
                row["diarization_model"] = json!(diarization_model);
                row["vad_model"] = json!(if target == "vad" { "" } else { asr });
                saved
            });
            let pending = PendingApply {
                explicit: true, id: "new".into(), target: target.into(), speaker: false, retry_if_busy: false,
                job_id: Some("check".into()), expected: json!({"model":""}),
            };
            let list = ModelDownloads { pending_apply: Some(pending), ..ModelDownloads::default() };
            let told = [Feature::MicInput, Feature::Listening].map(|feature| list.complete_recognition(&config, feature));
            assert_eq!(told, completes, "{target} with {model:?}, {listening_model:?} for Listening and {diarization_model:?} for the speakers");
        }
    }

    #[test]
    fn a_download_that_another_list_cancels_is_no_longer_on_its_way() {
        let mut list = ModelDownloads::default();
        let coming = |list: &ModelDownloads| ["asr", "vad"].map(|target| list.coming(target));
        list.pending_apply = Some(PendingApply {
            explicit: false, id: "asr".into(), target: "asr".into(), speaker: false, retry_if_busy: false,
            job_id: Some("first".into()), expected: json!({"model":""}),
        });
        list.companion_vad = Some(CompanionVad {
            after_model: "asr".into(), asr_settled: false, vad_id: "vad".into(),
            check_only: false, attempts: 0, catalog_version: "v1".into(), job_id: Some("first".into()),
        });
        list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"downloading"}, "voice":{"job_id":"other","phase":"cancelling"}}}));
        assert_eq!(coming(&list), [true, true]);
        list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"cancelling"}}}));
        assert_eq!(coming(&list), [false, false]);

        list.pending_apply = None;
        list.companion_vad.as_mut().unwrap().asr_settled = true;
        list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"applied"}, "vad":{"job_id":"second","phase":"downloading"}}}));
        assert_eq!(coming(&list), [false, true]);
        list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"applied"}, "vad":{"job_id":"second","phase":"cancelling"}}}));
        assert_eq!(coming(&list), [false, false]);
    }

    #[test]
    fn a_late_apply_releases_controls_then_reports_its_own_commit_despite_a_newer_job() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut downloads = ModelDownloads::default();
        let now = Instant::now();
        downloads.set_for_test(&json!({}), &json!({
            "observation_id":"20", "jobs":{"a":{"job_id":"first","phase":"verifying"}}
        }));
        downloads.applying.push(ApplyRequest {
            expected: json!({"model":""}),
            destination: "asr".into(), request_id: RequestId::for_test(1), id: "a".into(), job_id: "first".into(), slot: RequestSlot::default(),
            sent: now, expired: false, retry_if_busy: false, companion: Some(CompanionVad {
                asr_settled: false, after_model: "a".into(), vad_id: "silero".into(), check_only: false, attempts: 0,
                catalog_version: "v1".into(), job_id: Some("first".into()),
            }),
        });
        assert!(downloads.is_busy());
        assert!(!downloads.applying[0].expire(now + REQUEST_WAIT - Duration::from_millis(1)));
        assert!(downloads.applying[0].expire(now + REQUEST_WAIT));
        downloads.refusal = Some(Refusal::Unconfirmed(RequestId::for_test(1)));
        let warning = error_words("model_apply_unconfirmed");
        assert_ne!(warning, "model_apply_unconfirmed");
        assert_eq!(downloads.refusal(), Some(warning));
        assert!(!downloads.is_busy());
        assert!(downloads.has_workflow());
        assert!(downloads.companion_vad.is_none());
        downloads.set_for_test(&json!({}), &json!({
            "observation_id":"22", "jobs":{"a":{"job_id":"second","phase":"ready"}}
        }));
        let apply = downloads.applying.pop().unwrap();
        downloads.finish_apply(apply, &json!({
            "observation_id":"21", "jobs":{"a":{"job_id":"first","phase":"applied"}}
        }));
        assert!(!downloads.restore_followup(now));
        assert!(downloads.companion_vad.as_ref().unwrap().asr_settled);
        assert_eq!(downloads.job("a").unwrap().job_id, "second");
        assert_eq!(downloads.companion_vad.unwrap().job_id.as_deref(), Some("first"));
    }

    #[test]
    fn a_late_success_clears_only_the_notice_for_that_apply_attempt() {
        let mut downloads = ModelDownloads::default();
        let apply = |number| ApplyRequest {
            expected: json!({"model":""}),
            destination: "asr".into(), request_id: RequestId::for_test(number), id: "voice".into(), job_id: "job".into(),
            slot: RequestSlot::default(), sent: Instant::now(), expired: true, retry_if_busy: false, companion: None,
        };
        let state = json!({"jobs":{"voice":{"job_id":"job","phase":"applied"}}});
        downloads.refusal = Some(Refusal::Unconfirmed(RequestId::for_test(4)));
        downloads.finish_apply(apply(1), &state);
        downloads.accepted(RequestId::for_test(99));
        assert!(downloads.refusal().is_some(), "a later check is still unconfirmed");
        downloads.refusal = Some(Refusal::Unconfirmed(RequestId::for_test(3)));
        downloads.finish_apply(apply(2), &state);
        assert!(downloads.refusal().is_some(), "another attempt on the same job is still unconfirmed");
        downloads.finish_apply(apply(3), &state);
        assert!(downloads.refusal().is_none());
    }

    #[test]
    fn a_late_failure_cannot_outlive_a_successful_retry_in_the_same_field() {
        let mut downloads = ModelDownloads::default();
        let apply = |number| ApplyRequest {
            expected: json!({"model":""}),
            destination: "japanese".into(), request_id: RequestId::for_test(number), id: "voice".into(),
            job_id: "job".into(), slot: RequestSlot::default(), sent: Instant::now(), expired: true,
            retry_if_busy: false, companion: None,
        };
        downloads.reject_apply(apply(1), "settings_changed");
        assert!(downloads.apply_results["japanese"].failure.is_some());
        downloads.reject_apply(ApplyRequest { destination: "multilingual".into(), ..apply(2) }, "settings_changed");
        downloads.finish_apply(apply(4), &json!({"jobs":{"voice":{"job_id":"job","phase":"applied"}}}));
        assert!(downloads.apply_results["japanese"].failure.is_none());
        downloads.reject_apply(apply(3), "settings_changed");
        assert!(downloads.apply_results["japanese"].failure.is_none());
        assert!(downloads.apply_results["multilingual"].failure.is_some());
        downloads.reject_apply(ApplyRequest {
            destination: "multilingual".into(), expired: false, ..apply(6)
        }, "model_target_busy");
        downloads.reject_apply(ApplyRequest { destination: "multilingual".into(), ..apply(5) }, "settings_changed");
        assert!(downloads.apply_results["multilingual"].failure.is_none());
        assert!(matches!(downloads.refusal, Some(Refusal::Code(ref code)) if code == "model_target_busy"));
    }

    #[test]
    fn an_interrupted_vad_step_remains_visible_until_another_vad_job_starts() {
        let mut downloads = ModelDownloads::default();
        downloads.set_for_test(&json!({"models":[{"id":"other"},{"id":"v","target":"vad"}]}), &json!({}));
        downloads.reject_apply(ApplyRequest {
            expected: json!({"model":""}),
            destination: "asr".into(), request_id: RequestId::for_test(1), id: "asr".into(),
            job_id: "job".into(), slot: RequestSlot::default(), sent: Instant::now(), expired: false,
            retry_if_busy: true, companion: Some(CompanionVad {
                after_model: "asr".into(), asr_settled: false, vad_id: "v".into(), check_only: false,
                attempts: 0, catalog_version: "v1".into(), job_id: Some("job".into()),
            }),
        }, "hash_mismatch");
        assert!(downloads.prepare_review("other", None));
        downloads.apply_state(&json!({"jobs":{"other":{"job_id":"2","phase":"ready"}}}));
        assert_eq!(downloads.companion_error, Some(("asr".into(), "hash_mismatch".into())));
        downloads.apply_state(&json!({"jobs":{"v":{"job_id":"3","phase":"downloading"}}}));
        assert!(downloads.companion_error.is_none());
    }

    #[test]
    fn a_timely_start_does_not_silently_lose_its_job_to_a_newer_state() {
        let mut downloads = ModelDownloads::default();
        downloads.apply_state(&json!({"jobs":{"asr":{"job_id":"second","phase":"ready"}}}));
        assert!(downloads.bound_job("asr", None).is_none());
        assert!(downloads.superseded_starts.is_empty());
        assert!(downloads.bound_job("asr", Some("first")).is_none());
        assert!(downloads.superseded_starts.contains("asr"));
    }

    #[test]
    fn delayed_busy_replies_retry_the_reviewed_vad_only_up_to_the_third_attempt() {
        let now = Instant::now();
        for attempts in 1..=3 {
            let mut downloads = ModelDownloads::default();
            let late = LateStart {
                request: RequestId::for_test(1), slot: RequestSlot::default(),
                model: "vad".into(), pending: Some(PendingApply {
                    explicit: false,
                    id: "vad".into(), target: "vad".into(), speaker: false, retry_if_busy: true, job_id: None, expected: json!({"model":""}),
                }),
                companion: Some(CompanionVad {
                    after_model: "asr".into(), asr_settled: true, vad_id: "vad".into(),
                    check_only: false, attempts, catalog_version: "v1".into(), job_id: Some("a".into()),
                }),
            };
            downloads.finish_late_start(late, Err("download_busy".into()));
            assert_eq!(downloads.needs_retry_read(now), attempts < 3);
            if attempts < 3 {
                assert_eq!(downloads.retry_sent, Some(now));
                assert_eq!(downloads.starting_companion.unwrap().attempts, attempts);
            } else {
                assert!(!downloads.is_busy());
                assert_eq!(downloads.companion_error, Some(("asr".into(), "download_busy".into())));
            }
        }
    }

    #[test]
    fn a_missing_state_reply_after_a_busy_vad_start_releases_the_controls() {
        let now = Instant::now();
        let mut downloads = ModelDownloads {
            retry_sent: Some(now),
            starting_companion: Some(CompanionVad {
                after_model: "asr".into(), asr_settled: true, vad_id: "vad".into(),
                check_only: false, attempts: 1, catalog_version: "v1".into(), job_id: Some("a".into()),
            }),
            ..ModelDownloads::default()
        };
        downloads.expire_retry(now + REQUEST_WAIT - Duration::from_millis(1));
        assert!(downloads.is_busy());
        downloads.expire_retry(now + REQUEST_WAIT);
        assert!(!downloads.is_busy());
        assert!(downloads.retry_sent.is_none());
        assert_eq!(downloads.companion_error, Some(("asr".into(), fetch_flow::UNCONFIRMED.into())));
    }

    #[test]
    fn a_disconnect_reports_interrupted_work_without_reusing_consent() {
        let mut downloads = ModelDownloads::default();
        downloads.set_for_test(&json!({}), &json!({"jobs":{"asr":{"job_id":"a","phase":"verifying"}}}));
        assert!(downloads.has_workflow());
        downloads.reset_for_link();
        downloads.reset_for_link();
        assert!(downloads.interrupted);
        assert!(!downloads.has_workflow());
        assert_ne!(error_words("model_selection_interrupted"), "model_selection_interrupted");
        let mut reviewing = ModelDownloads::default();
        fetch_flow::sync_ready(&mut reviewing, true, ModelDownloads::reset_for_link);
        reviewing.review_for_test("asr", None);
        fetch_flow::sync_ready(&mut reviewing, false, ModelDownloads::reset_for_link);
        fetch_flow::sync_ready(&mut reviewing, true, ModelDownloads::reset_for_link);
        assert!(reviewing.interrupted);
        assert!(reviewing.reviewed().is_none());
    }

    #[test]
    fn sizes_read_as_in_the_shipping_app() {
        assert_eq!(file_size(512 * 1024), "512.0 KiB");
        assert_eq!(file_size(30 * 1024 * 1024), "30.0 MiB");
        assert_eq!(file_size(650_000_000), "0.61 GiB", "from a twentieth of a GiB the unit is GiB");
        assert_eq!(size_of(1024 * 1024 * 1024, 4 * 1024 * 1024 * 1024), "1.00 GiB", "a part in the whole's unit");
        assert_eq!(grouped(1234567), "1,234,567");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
    }

    #[test]
    fn nothing_starts_without_the_consent() {
        let free = model(&[]);
        assert!(!can_start(&free, false, &ticked(&[])));
        assert!(can_start(&free, true, &ticked(&[])));
    }

    #[test]
    fn every_restriction_is_ticked_on_its_own_before_the_start() {
        let restricted = model(&["non_commercial", "gemma_terms"]);
        assert!(!can_start(&restricted, true, &ticked(&[])));
        assert!(!can_start(&restricted, true, &ticked(&["non_commercial"])));
        assert!(!can_start(&restricted, false, &ticked(&["non_commercial", "gemma_terms"])), "the consent is its own box");
        assert!(can_start(&restricted, true, &ticked(&["non_commercial", "gemma_terms"])));
    }

    #[test]
    fn a_restriction_without_words_can_never_be_acknowledged() {
        let unknown = model(&["made_up_terms"]);
        assert!(!can_start(&unknown, true, &ticked(&["made_up_terms"])));
        assert_eq!(unknown.restrictions, ["made_up_terms"], "kept, so that it is shown and holds the start back");
        let _language = astarot_i18n::testing::use_language("en");
        assert!(unknown.restriction_words("other", "title").is_some());
        assert_eq!(unknown.restriction_words("made_up_terms", "acknowledge"), None);
    }

    #[test]
    fn the_start_names_the_version_shown_and_what_was_ticked() {
        let free = model(&[]);
        assert_eq!(
            start_request(&free, "v7", &ticked(&[])),
            json!({ "id": "nllb", "consent": true, "catalog_version": "v7" }),
            "a model without restrictions sends no list"
        );
        let restricted = model(&["non_commercial", "gemma_terms", "non_commercial"]);
        assert_eq!(restricted.restrictions, ["non_commercial", "gemma_terms"], "each kind once");
        assert_eq!(
            start_request(&restricted, "v7", &ticked(&["gemma_terms", "non_commercial", "something_else"])),
            json!({ "id": "nllb", "consent": true, "catalog_version": "v7", "acknowledged": ["non_commercial", "gemma_terms"] }),
            "in the catalog's order, and only the model's own kinds"
        );
    }

    #[test]
    fn a_restriction_names_the_license_or_the_characters_it_comes_from() {
        let _language = astarot_i18n::testing::use_language("en");
        let restricted = model(&["non_commercial"]);
        let note = restricted.restriction_words("non_commercial", "note").expect("words");
        assert!(note.contains("CC-BY-NC-4.0"), "{note}");

        let pack = CatalogModel::parse(&json!({
            "id": "vv", "name": "Voices", "target": "voicevox", "license": "VOICEVOX", "restrictions": ["no_audio_works"],
            "voices": [
                { "name": "Alpha", "restrictions": ["no_audio_works"] },
                { "name": "Beta", "restrictions": [] },
                { "name": "Gamma", "restrictions": ["no_audio_works", "no_voice_conversion"] },
            ],
        }))
        .expect("a pack");
        let acknowledge = pack.restriction_words("no_audio_works", "acknowledge").expect("words");
        assert!(acknowledge.contains("Alpha, Gamma"), "{acknowledge}");
        assert!(!acknowledge.contains("Beta"), "{acknowledge}");
    }

    #[test]
    fn a_job_says_its_phase_how_much_has_come_and_why_it_failed() {
        let _language = astarot_i18n::testing::use_language("en");
        let running = Job::parse(&json!({
            "job_id": "j1", "action": "download", "phase": "downloading",
            "received_bytes": 1024 * 1024 * 1024u64, "total_bytes": 2 * 1024 * 1024 * 1024u64,
        }))
        .expect("a job");
        assert!(running.is_active());
        assert_eq!(running.words(), "Downloading model… · 50% · 1.00 / 2.00 GiB");

        let failed = Job::parse(&json!({ "job_id": "j2", "action": "download", "phase": "failed", "error_code": "insufficient_space" }))
            .expect("a job");
        assert!(!failed.is_active());
        assert_eq!(failed.words(), "Download failed.");
        assert_eq!(failed.error_words(), Some(text::errors::INSUFFICIENT_SPACE.to_string()));
        assert_eq!(error_words("made_up_code"), "made_up_code");
    }

    #[test]
    fn an_older_state_that_arrives_late_does_not_take_a_running_job_away() {
        let mut downloads = ModelDownloads::new();
        let running = json!({ "observation_id": "200", "jobs": { "nllb": { "job_id": "j1", "action": "download", "phase": "downloading" } } });
        downloads.set_for_test(&json!({}), &running);
        assert!(downloads.is_busy());
        // Read before the start, answered after it.
        downloads.set_for_test(&json!({}), &json!({ "observation_id": "100", "jobs": {} }));
        assert!(downloads.job("nllb").is_some(), "the older state changes nothing");
        assert!(downloads.is_busy(), "so the state is still read, and the download can be cancelled");
        downloads.set_for_test(&json!({}), &json!({ "observation_id": "300", "jobs": {} }));
        assert!(downloads.job("nllb").is_none(), "a newer one is taken");
    }

    #[test]
    fn opening_a_review_again_clears_every_box() {
        let mut downloads = ModelDownloads::new();
        let catalog = json!({ "catalog_version": "v1", "models": [{ "id": "nllb", "name": "NLLB", "restrictions": ["non_commercial"] }] });
        downloads.set_for_test(&catalog, &json!({}));
        downloads.review_for_test("nllb", None);
        downloads.tick_for_test(true, &["non_commercial"]);
        downloads.review_for_test("nllb", None);
        let review = downloads.review.as_ref().expect("open");
        assert!(!review.consent);
        assert!(review.acknowledged.is_empty());
        assert_eq!(review.catalog_version, "v1", "the consent is for the version shown");
    }

    #[test]
    fn only_the_matching_cancel_reply_updates_the_warning() {
        let mut downloads = ModelDownloads::default();
        let id = RequestId::for_test(2);
        downloads.refusal = Some(Refusal::Unconfirmed(id));
        downloads.finish_late_command(RequestId::for_test(1), None);
        assert!(matches!(downloads.refusal, Some(Refusal::Unconfirmed(request)) if request == id));
        downloads.finish_late_command(id, Some("download_busy".into()));
        assert!(matches!(downloads.refusal, Some(Refusal::Code(ref code)) if code == "download_busy"));
        downloads.refusal = Some(Refusal::Unconfirmed(id));
        downloads.finish_late_command(id, None);
        assert!(downloads.refusal.is_none());
    }

    #[test]
    fn a_late_download_replaces_a_paused_selection_only_when_accepted() {
        let choice = |id: &str, job: Option<&str>| PendingApply {
            explicit: false,
            id: id.into(), target: id.into(), speaker: false, retry_if_busy: false,
            job_id: job.map(str::to_owned), expected: json!({"model":""}),
        };
        for (target, accepted) in [("multilingual", true), ("japanese", true), ("japanese", false)] {
            let mut list = ModelDownloads::default();
            list.pending_apply = Some(choice("japanese", Some("first")));
            list.abandon_stalled_progress();
            let request = RequestId::for_test(2);
            list.track_replacement(request, target);
            list.finish_late_command(RequestId::for_test(1), None);
            assert!(!list.paused.is_empty(), "an unrelated reply cannot replace the selection");
            list.late_starts.push(LateStart {
                request, slot: RequestSlot::default(), model: "multilingual".into(),
                pending: Some(PendingApply { target: target.into(), ..choice("multilingual", None) }), companion: None,
            });
            let state = json!({"jobs":{
                "japanese":{"job_id":"first","phase":"ready"},
                "multilingual":{"job_id":"second","phase":"ready"}
            }});
            list.apply_state(&state);
            list.resume_selection();
            // Only a start for the same setting can supersede the paused choice.
            assert_eq!(list.pending_apply.take(), (target != "japanese").then(|| choice("japanese", Some("first"))));
            let late = list.late_starts.pop().unwrap();
            list.finish_late_start(late, if accepted { Ok(state) } else { Err("download_busy".into()) });
            if accepted {
                assert_eq!(list.pending_apply.take().unwrap().job_id.as_deref(), Some("second"));
            }
            list.resume_selection();
            assert_eq!(list.pending_apply, (!accepted && target == "japanese").then(|| choice("japanese", Some("first"))));
        }
    }

    #[test]
    fn an_unanswered_voice_start_does_not_block_the_mic_and_its_reviewed_vad() {
        let mut list = ModelDownloads::default();
        let mic = PendingApply {
            explicit: false, id: "mic".into(), target: "asr".into(), speaker: false, retry_if_busy: true,
            job_id: Some("a".into()), expected: json!({"model":""}),
        };
        let vad = CompanionVad {
            after_model: "mic".into(), asr_settled: false, vad_id: "silero".into(),
            check_only: false, attempts: 0, catalog_version: "v1".into(), job_id: Some("a".into()),
        };
        list.apply_state(&json!({"jobs":{"mic":{"job_id":"a","phase":"downloading"}}}));
        list.pending_apply = Some(mic.clone());
        list.companion_vad = Some(vad.clone());
        list.abandon_stalled_progress();
        let voice = PendingApply {
            id: "voice".into(), target: "japanese".into(), job_id: Some("b".into()), retry_if_busy: false,
            ..mic.clone()
        };
        list.pending_apply = Some(voice.clone());
        list.abandon_stalled_progress();
        let request = RequestId::for_test(9);
        list.track_replacement(request, "japanese");
        list.late_starts.push(LateStart {
            request, slot: RequestSlot::default(), model: "other".into(),
            pending: Some(PendingApply { id: "other".into(), job_id: None, ..voice.clone() }), companion: None,
        });
        list.apply_state(&json!({"jobs":{
            "mic":{"job_id":"a","phase":"ready"}, "voice":{"job_id":"b","phase":"ready"}
        }}));
        list.resume_selection();
        assert_eq!(list.pending_apply.take(), Some(mic));
        assert_eq!(list.companion_vad.take(), Some(vad));
        list.resume_selection();
        assert!(list.pending_apply.is_none());
        let late = list.late_starts.pop().unwrap();
        list.finish_late_start(late, Err("download_busy".into()));
        list.resume_selection();
        assert_eq!(list.pending_apply, Some(voice));
    }

    #[test]
    fn applying_an_installed_model_replaces_only_choices_for_the_same_setting() {
        for (speaker, destination, replaced) in [
            (false, "asr_listening", false), (true, "asr", false),
            (false, "asr", true), (true, "asr_listening", true),
        ] {
            let mut list = ModelDownloads::default();
            let first = PendingApply {
                explicit: speaker, id: "first".into(), target: "asr".into(), speaker, retry_if_busy: false,
                job_id: Some("a".into()), expected: json!({"model":""}),
            };
            let vad = (!speaker).then(|| CompanionVad {
                after_model: "first".into(), asr_settled: false, vad_id: "silero".into(),
                check_only: false, attempts: 0, catalog_version: "v1".into(), job_id: Some("a".into()),
            });
            list.apply_state(&json!({"jobs":{"first":{"job_id":"a","phase":"downloading"}}}));
            list.pending_apply = Some(first.clone());
            list.companion_vad = vad.clone();
            list.abandon_stalled_progress();
            list.track_apply(true, ApplyRequest {
                destination: destination.into(), request_id: RequestId::for_test(2),
                id: "second".into(), job_id: "b".into(), slot: RequestSlot::default(),
                sent: Instant::now(), expired: true, retry_if_busy: false, companion: None,
                expected: json!({"model":""}),
            });
            list.apply_state(&json!({"jobs":{
                "first":{"job_id":"a","phase":"ready"}, "second":{"job_id":"b","phase":"applied"}
            }}));
            assert!(!list.is_busy(), "manual choices are available after timeout");
            list.resume_selection();
            assert!(list.pending_apply.is_none() && list.companion_vad.is_none());
            let apply = list.applying.pop().unwrap();
            list.finish_apply(apply, &json!({"jobs":{
                "first":{"job_id":"a","phase":"ready"}, "second":{"job_id":"b","phase":"applied"}
            }}));
            list.resume_selection();
            assert_eq!(list.pending_apply, (!replaced).then_some(first));
            assert_eq!(list.companion_vad, vad.filter(|_| !replaced));
        }
    }

    #[test]
    fn the_same_job_applied_to_listening_keeps_the_mic_expectation_and_vad() {
        let mut list = ModelDownloads::default();
        let mic = PendingApply {
            explicit: false, id: "asr".into(), target: "asr".into(), speaker: false, retry_if_busy: true,
            job_id: Some("shared".into()), expected: json!({"model":"  "}),
        };
        let vad = CompanionVad {
            after_model: "asr".into(), asr_settled: false, vad_id: "silero".into(),
            check_only: false, attempts: 0, catalog_version: "v1".into(), job_id: Some("shared".into()),
        };
        list.apply_state(&json!({"jobs":{
            "asr":{"job_id":"shared","phase":"ready"}, "other":{"job_id":"b","phase":"downloading"}
        }}));
        list.pending_apply = Some(mic.clone());
        list.companion_vad = Some(vad.clone());
        list.abandon_stalled_progress();
        list.track_apply(true, ApplyRequest {
            destination: "asr_listening".into(), request_id: RequestId::for_test(3),
            id: "asr".into(), job_id: "shared".into(), slot: RequestSlot::default(),
            sent: Instant::now(), expired: false, retry_if_busy: false, companion: None,
            expected: json!({"model":""}),
        });
        let apply = list.applying.pop().unwrap();
        list.finish_apply(apply, &json!({"jobs":{"asr":{"job_id":"shared","phase":"applied"}}}));
        list.resume_selection();
        assert_eq!(list.pending_apply, Some(mic));
        assert_eq!(list.companion_vad, Some(vad));
    }

    #[test]
    fn fresh_progress_restores_only_the_reviewed_job_and_its_consent() {
        let pending = PendingApply {
            explicit: false,
            id: "asr".into(), target: "asr".into(), speaker: false, retry_if_busy: false,
            job_id: Some("first".into()), expected: json!({"model":"  "}),
        };
        let companion = CompanionVad {
            after_model: "asr".into(), asr_settled: false,
            vad_id: "vad".into(), check_only: false, attempts: 0,
            catalog_version: "v1".into(), job_id: Some("first".into()),
        };
        // Accepting a local check is not a successful model switch.
        let mut list = ModelDownloads::default();
        list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"downloading"}}}));
        list.pending_apply = Some(pending.clone());
        list.companion_vad = Some(companion.clone());
        list.abandon_stalled_progress();
        list.pending_apply = Some(PendingApply { explicit: true, id: "other".into(), job_id: None, ..pending.clone() });
        list.accepted(RequestId::for_test(6));
        list.apply_state(&json!({"jobs":{
            "asr":{"job_id":"first","phase":"ready"}, "other":{"job_id":"second","phase":"failed"}
        }}));
        list.resume_selection();
        assert_eq!(list.pending_apply.take().unwrap().id, "other");
        list.resume_selection();
        assert_eq!(list.pending_apply, Some(pending.clone()));
        assert_eq!(list.companion_vad, Some(companion.clone()));

        for (phase, committed) in [("failed", false), ("ready", false), ("ready", true)] {
            let mut list = ModelDownloads::default();
            list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"downloading"}}}));
            list.pending_apply = Some(pending.clone());
            list.companion_vad = Some(companion.clone());
            list.abandon_stalled_progress();
            list.accepted(RequestId::for_test(6));
            list.apply_state(&json!({"jobs":{
                "asr":{"job_id":"first","phase":"ready"}, "other":{"job_id":"second","phase":"verifying"}
            }}));
            let checked = PendingApply {
                explicit: true, id: "other".into(), job_id: Some("second".into()), ..pending.clone()
            };
            list.pending_apply = Some(checked.clone());
            list.abandon_stalled_progress();
            list.resume_selection();
            assert!(list.pending_apply.is_none());
            list.apply_state(&json!({"jobs":{
                "asr":{"job_id":"first","phase":"ready"}, "other":{"job_id":"second","phase":phase}
            }}));
            list.resume_selection();
            if phase == "failed" {
                assert_eq!(list.pending_apply, Some(pending.clone()));
                assert_eq!(list.companion_vad, Some(companion.clone()));
                continue;
            }
            assert_eq!(list.pending_apply.take(), Some(checked));
            assert!(list.companion_vad.is_none());
            let request_id = RequestId::for_test(7);
            list.track_apply(true, ApplyRequest {
                expected: json!({"model":""}),
                id: "other".into(), job_id: "second".into(), request_id, slot: RequestSlot::default(),
                sent: Instant::now(), expired: true, retry_if_busy: false, companion: None, destination: "asr".into(),
            });
            list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"ready"}}}));
            list.resume_selection();
            assert!(list.pending_apply.is_none() && list.companion_vad.is_none());
            let apply = list.applying.pop().unwrap();
            if committed {
                list.finish_apply(apply, &json!({"jobs":{
                    "other":{"job_id":"second","phase":"applied"}, "asr":{"job_id":"first","phase":"ready"}
                }}));
            } else {
                list.reject_apply(apply, "download_busy");
            }
            list.resume_selection();
            assert_eq!(list.pending_apply, (!committed).then(|| pending.clone()));
            assert_eq!(list.companion_vad, (!committed).then(|| companion.clone()));
        }
        for replaced in [false, true] {
            let mut list = ModelDownloads::default();
            list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"verifying"}}}));
            list.pending_apply = Some(pending.clone());
            list.abandon_stalled_progress();
            if replaced {
                let request = RequestId::for_test(8);
                list.track_replacement(request, "asr");
                list.accepted(request);
            } else {
                list.refused("download_busy".into());
            }
            list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"ready"}}}));
            list.resume_selection();
            assert_eq!(list.pending_apply, (!replaced).then(|| pending.clone()));
        }
        for (job, phase, restore) in [
            ("first", "ready", true), ("first", "downloading", true), ("second", "ready", false),
            ("first", "cancelled", false), ("first", "failed", false),
        ] {
            // A configured mic leaves only the reviewed VAD step to resume.
            for apply in [Some(pending.clone()), None] {
                let mut list = ModelDownloads::default();
                list.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"downloading"}}}));
                list.pending_apply = apply.clone();
                list.companion_vad = Some(companion.clone());
                list.abandon_stalled_progress();
                assert!(!list.is_busy());
                assert!(list.cancellable_job("asr").is_some());
                list.resume_selection();
                assert!(list.pending_apply.is_none() && list.companion_vad.is_none());
                list.apply_state(&json!({"jobs":{"asr":{"job_id":job,"phase":phase}}}));
                list.resume_selection();
                assert_eq!(list.pending_apply, if restore { apply } else { None });
                assert_eq!(list.companion_vad, restore.then(|| companion.clone()));
                assert_eq!(list.superseded_starts.contains("asr"), job != "first");
            }
        }
    }

    #[test]
    fn losing_progress_releases_controls_but_keeps_the_cancellable_job() {
        let mut downloads = ModelDownloads::default();
        let state = |id| json!({"jobs":{"voice":{"job_id":id,"phase":"downloading"}}});
        downloads.apply_state(&state("first"));
        assert!(downloads.is_busy());
        downloads.abandon_stalled_progress();
        assert!(!downloads.is_busy());
        let job = downloads.cancellable_job("voice").unwrap();
        assert!(job.is_active());
        assert_eq!(job.job_id, "first");
        downloads.apply_state(&state("first"));
        assert!(downloads.is_busy(), "fresh progress confirms the same job is active");
        downloads.abandon_stalled_progress();
        downloads.apply_state(&state("second"));
        assert!(downloads.is_busy());
    }

    #[test]
    fn retrying_the_first_apply_preserves_the_original_job_and_empty_mic_condition() {
        let mut downloads = ModelDownloads::default();
        let cv = CompanionVad {
            after_model: "asr".into(), asr_settled: false, vad_id: "vad".into(),
            check_only: false, attempts: 0, catalog_version: "v1".into(), job_id: Some("original".into()),
        };
        let state = |id| json!({"jobs":{"asr":{"job_id":id,"phase":"ready"}}});
        for companion in [None, Some(cv.clone())] {
            downloads.apply_state(&state("other"));
            downloads.reject_apply(ApplyRequest {
                expected: json!({"model":"  "}),
                destination: "asr".into(), request_id: RequestId::for_test(1), id: "asr".into(),
                job_id: "original".into(), slot: RequestSlot::default(), sent: Instant::now(),
                expired: companion.is_none(), retry_if_busy: true, companion: companion.clone(),
            }, "download_busy");
            let now = Instant::now();
            assert!(downloads.restore_followup(now));
            assert_eq!(downloads.retry_sent.take(), Some(now));
            let queued = downloads.apply_read.take().unwrap();
            downloads.resume_auto_apply(queued.clone());
            assert!(downloads.pending_apply.is_none() && downloads.companion_vad.is_none());
            downloads.apply_state(&state("original"));
            downloads.resume_auto_apply(queued);
            let pending = downloads.pending_apply.take().unwrap();
            assert_eq!(pending.job_id, cv.job_id);
            assert_eq!(pending.expected, json!({"model":"  "}));
            assert!(!pending.retry_if_busy);
            assert_eq!(downloads.companion_vad.take(), companion);
        }
    }

    #[test]
    fn a_refusal_does_not_hide_a_download_still_waiting_for_confirmation() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut downloads = ModelDownloads::default();
        downloads.late_starts.push(LateStart {
            model: "test-voice".into(), request: RequestId::for_test(1), slot: RequestSlot::default(),
            pending: None, companion: None,
        });
        downloads.refused("download_busy".into());
        let notice = downloads.refusal().unwrap();
        assert!(notice.contains("test-voice"), "{notice}");
        assert!(notice.contains(&error_words("download_busy")));
    }

    #[test]
    fn a_rejected_second_start_cannot_discard_the_first_committed_jobs_vad() {
        let mut downloads = ModelDownloads::default();
        let first = CompanionVad {
            after_model: "first".into(), asr_settled: false,
            vad_id: "silero".into(), check_only: true, attempts: 0,
            catalog_version: "v1".into(), job_id: Some("committed".into()),
        };
        let second = CompanionVad {
            after_model: "second".into(), job_id: None, check_only: false, ..first.clone()
        };
        downloads.companion_vad = Some(second.clone());
        let apply = ApplyRequest {
            expected: json!({"model":""}),
            destination: "asr".into(), request_id: RequestId::for_test(1), id: first.after_model.clone(), job_id: "committed".into(),
            slot: RequestSlot::default(), sent: Instant::now(), expired: true, retry_if_busy: false, companion: Some(first.clone()),
        };
        downloads.finish_apply(apply, &json!({"jobs":{"first":{"job_id":"committed","phase":"applied"}}}));
        assert_eq!(downloads.companion_vad, Some(second));
        downloads.refused("download_busy".into());
        assert!(!downloads.restore_followup(Instant::now()));
        assert!(downloads.has_workflow(), "the original VAD still needs to run");
        assert_eq!(downloads.companion_vad, Some(CompanionVad { asr_settled: true, ..first }));
    }

    #[test]
    fn a_home_relative_path_matches_the_servers_absolute_model_path() {
        let downloads = ModelDownloads::default();
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert!(downloads.same_file("~/.", std::path::Path::new(&home).to_str().unwrap()));
    }

    #[test]
    fn a_first_recognizer_with_vad_already_set_survives_a_progress_outage() {
        let mut downloads = ModelDownloads::default();
        downloads.apply_state(&json!({"jobs":{"asr":{"job_id":"a","phase":"downloading"}}}));
        downloads.pending_apply = Some(PendingApply {
            explicit: false,
            id: "asr".into(), target: "asr".into(), speaker: false, retry_if_busy: true,
            job_id: Some("a".into()), expected: json!({"model":""}),
        });
        downloads.abandon_stalled_progress();
        assert!(!downloads.is_busy() && downloads.has_workflow());
        assert!(downloads.refusal().is_some());
        downloads.apply_state(&json!({"jobs":{"asr":{"job_id":"a","phase":"ready"}}}));
        assert!(downloads.refusal().is_none());
        downloads.restore_followup(Instant::now());
        assert_eq!(downloads.pending_apply.unwrap().job_id.as_deref(), Some("a"));
        assert!(downloads.companion_vad.is_none());
    }

    #[test]
    fn progress_recovery_leaves_other_requests_and_terminal_failures_visible() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut downloads = ModelDownloads::default();
        downloads.take_catalog(&json!({"models":[{"id":"asr","name":"Test recognizer","target":"asr","total_bytes":1,"license":"MIT"}]}));
        let state = json!({"jobs":{"asr":{"job_id":"a","phase":"ready"}}});
        downloads.apply_state(&json!({"jobs":{"asr":{"job_id":"other","phase":"verifying"}}}));
        downloads.pending_apply = Some(PendingApply {
            explicit: true, id: "asr".into(), target: "asr".into(), speaker: false, retry_if_busy: false,
            job_id: Some("other".into()), expected: json!({"model":""}),
        });
        downloads.abandon_stalled_progress();
        assert!(downloads.refusal().is_some());
        downloads.apply_state(&state);
        downloads.resume_selection();
        assert!(downloads.pending_apply.is_none());
        let notice = tr!(text::SUPERSEDED_START, name = "Test recognizer").to_string();
        assert_eq!(downloads.refusal(), Some(notice.clone()));
        for (refusal, code) in [
            (Refusal::Code("model_progress_unavailable".into()), "model_progress_unavailable"),
            (Refusal::Unconfirmed(RequestId::for_test(3)), fetch_flow::UNCONFIRMED),
        ] {
            downloads.refusal = Some(refusal);
            downloads.apply_state(&state);
            let messages = downloads.refusal().unwrap();
            assert!(messages.contains(&error_words(code)));
            assert_eq!(messages.matches(&notice).count(), 1);
        }
    }

    #[test]
    fn an_unfinished_asr_and_its_reviewed_vad_resume_together_after_progress_returns() {
        let mut downloads = ModelDownloads::default();
        downloads.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"downloading"}}}));
        downloads.pending_apply = Some(PendingApply {
            explicit: false,
            id: "asr".into(), target: "asr".into(), speaker: false, retry_if_busy: true,
            job_id: Some("first".into()), expected: json!({"model":""}),
        });
        downloads.companion_vad = Some(CompanionVad {
            after_model: "asr".into(), asr_settled: false, vad_id: "silero".into(),
            check_only: false, attempts: 0, catalog_version: "v1".into(), job_id: Some("first".into()),
        });
        downloads.set_catalog_visible(true);
        downloads.fetch.miss_both_progress_reads();
        downloads.abandon_stalled_progress();
        assert!(!downloads.is_busy() && downloads.has_workflow());
        assert!(!downloads.restore_followup(Instant::now()));
        assert!(downloads.pending_apply.is_none());
        assert!(downloads.refusal().is_some());
        for visible in [true, false, false] {
            downloads.set_catalog_visible(visible);
            assert!(!downloads.fetch.should_read_progress(true), "no automatic third attempt");
        }
        downloads.set_catalog_visible(true);
        assert!(downloads.fetch.should_read_progress(false), "reopening Advanced requests a fresh snapshot");
        downloads.apply_state(&json!({"jobs":{"asr":{"job_id":"first","phase":"ready"}}}));
        assert!(downloads.refusal().is_none());
        assert!(!downloads.restore_followup(Instant::now()));
        assert_eq!(downloads.pending_apply.unwrap().job_id.as_deref(), Some("first"));
        assert_eq!(downloads.companion_vad.unwrap().job_id.as_deref(), Some("first"));
    }

    #[test]
    fn a_ready_vad_releases_the_controls_until_other_late_replies_arrive() {
        let mut list = ModelDownloads::default();
        list.apply_state(&json!({"jobs":{"vad":{"job_id":"original","phase":"ready"}}}));
        let vad = PendingApply {
            explicit: false, id: "vad".into(), target: "vad".into(), speaker: false,
            retry_if_busy: true, job_id: Some("original".into()), expected: json!({"model":""}),
        };
        list.pending_apply = Some(vad.clone());
        list.applying.push(ApplyRequest {
            destination: "japanese".into(), request_id: RequestId::for_test(2),
            id: "voice".into(), job_id: "b".into(), slot: RequestSlot::default(),
            sent: Instant::now(), expired: true, retry_if_busy: false, companion: None,
            expected: json!({"model":""}),
        });
        assert!(list.take_bound_apply().is_none());
        list.resume_selection();
        assert!(!list.is_busy() && list.has_workflow());
        list.applying.clear();
        list.late_starts.push(LateStart {
            request: RequestId::for_test(3), slot: RequestSlot::default(), model: "other".into(),
            pending: None, companion: None,
        });
        list.resume_selection();
        assert!(!list.is_busy() && list.has_workflow());
        let late = list.late_starts.pop().unwrap();
        list.finish_late_start(late, Err("download_busy".into()));
        list.resume_selection();
        assert_eq!(list.take_bound_apply().unwrap().0, vad);
        assert!(!list.has_workflow());
    }

    #[test]
    fn a_vad_download_keeps_its_apply_when_progress_recovers() {
        let mut downloads = ModelDownloads::default();
        downloads.apply_state(&json!({"jobs":{"vad":{"job_id":"v","phase":"downloading"}}}));
        downloads.pending_apply = Some(PendingApply {
            explicit: false,
            id: "vad".into(), target: "vad".into(), speaker: false, retry_if_busy: true,
            job_id: Some("v".into()), expected: json!({"model":""}),
        });
        downloads.abandon_stalled_progress();
        assert!(!downloads.is_busy() && downloads.has_workflow());
        downloads.apply_state(&json!({"jobs":{"vad":{"job_id":"v","phase":"ready"}}}));
        assert!(!downloads.restore_followup(Instant::now()));
        assert_eq!(downloads.pending_apply.unwrap().job_id.as_deref(), Some("v"));
    }

    #[test]
    fn a_reviewed_vad_waits_without_blocking_controls_after_progress_is_lost() {
        let mut downloads = ModelDownloads::default();
        let now = Instant::now();
        downloads.apply_state(&json!({"jobs":{"voice":{"job_id":"b","phase":"downloading"}}}));
        let cv = CompanionVad {
            after_model: "first".into(), asr_settled: true,
            vad_id: "silero".into(), check_only: true, attempts: 0,
            catalog_version: "v1".into(), job_id: Some("committed".into()),
        };
        downloads.resume_companion(Some(cv.clone()));
        assert!(downloads.is_busy());
        for _ in 0..2 {
            downloads.abandon_stalled_progress();
            assert!(!downloads.restore_followup(now));
            assert!(!downloads.is_busy());
            assert!(downloads.has_workflow());
            assert!(downloads.cancellable_job("voice").is_some());
        }
        downloads.apply_state(&json!({"jobs":{"voice":{"job_id":"b","phase":"ready"}}}));
        assert!(!downloads.restore_followup(now));
        assert_eq!(downloads.companion_vad, Some(cv));
        assert!(downloads.is_busy());
    }

    #[test]
    fn a_busy_companion_apply_rechecks_the_same_job_and_retries_only_once() {
        let mut downloads = ModelDownloads::default();
        let now = Instant::now();
        let job = ApplyRetry { expected: json!({"model":"  "}), id: "vad".into(), job_id: "first".into(), target: "vad".into(), companion: None };
        downloads.apply_retries.push_back(job.clone());
        assert!(downloads.restore_followup(now));
        assert!(downloads.is_busy());
        downloads.expire_retry(now + REQUEST_WAIT);
        assert!(!downloads.is_busy());
        assert!(!downloads.restore_followup(now + REQUEST_WAIT));
        downloads.apply_state(&json!({"jobs":{"vad":{"job_id":"first","phase":"ready"}}}));
        downloads.resume_auto_apply(ApplyRetry { job_id: "other".into(), ..job.clone() });
        assert!(downloads.pending_apply.is_none());
        downloads.resume_auto_apply(job);
        let pending = downloads.pending_apply.unwrap();
        assert_eq!(pending.job_id.as_deref(), Some("first"));
        assert_eq!(pending.expected, json!({"model":"  "}));
        assert!(!pending.retry_if_busy);
    }

    #[test]
    fn retrying_a_busy_vad_start_only_reports_the_final_failure() {
        let now = Instant::now();
        for attempts in 1..=3 {
            let mut downloads = ModelDownloads::default();
            downloads.starting_companion = Some(CompanionVad {
                after_model: "asr".into(), asr_settled: true,
                vad_id: "vad".into(), check_only: false, attempts,
                catalog_version: "v1".into(), job_id: Some("original".into()),
            });
            let other = RequestId::for_test(7);
            if attempts == 2 {
                downloads.refusal = Some(Refusal::Unconfirmed(other));
            }
            downloads.refused("download_busy".into());
            assert_eq!(downloads.needs_retry_read(now), attempts < 3);
            if attempts == 1 {
                downloads.accepted(RequestId::for_test(99));
                assert!(downloads.refusal().is_none());
            } else if attempts == 2 {
                assert!(matches!(downloads.refusal, Some(Refusal::Unconfirmed(id)) if id == other));
            } else {
                assert_eq!(downloads.companion_error, Some(("asr".into(), "download_busy".into())));
            }
        }
    }

    #[test]
    fn a_superseded_late_start_reports_the_missing_step_without_transferring_consent() {
        let _language = astarot_i18n::testing::use_language("en");
        for own_notice in [true, false] {
            let mut downloads = ModelDownloads::default();
            downloads.set_for_test(&json!({}), &json!({
                "observation_id":"20","jobs":{"recognizer":{"job_id":"replacement","phase":"ready"}}
            }));
            let request = RequestId::for_test(1);
            let other = RequestId::for_test(2);
            downloads.refusal = Some(Refusal::Unconfirmed(if own_notice { request } else { other }));
            let late = LateStart {
                request, slot: RequestSlot::default(), model: "recognizer".into(),
                pending: Some(PendingApply {
                    explicit: false,
                    id: "recognizer".into(), target: "asr".into(), speaker: false, retry_if_busy: false,
                    job_id: None, expected: json!({"model":""}),
                }),
                companion: Some(CompanionVad {
                    after_model: "recognizer".into(), asr_settled: false,
                    vad_id: "silero".into(), check_only: true, attempts: 0,
                    catalog_version: "v1".into(), job_id: None,
                }),
            };
            downloads.finish_late_start(late, Ok(json!({
                "observation_id":"19","jobs":{"recognizer":{"job_id":"original","phase":"ready"}}
            })));
            assert_eq!(downloads.job("recognizer").unwrap().job_id, "replacement");
            assert!(downloads.pending_apply.is_none() && downloads.companion_vad.is_none());
            assert!(!downloads.has_workflow());
            let notice = downloads.refusal().expect("the original setup was interrupted");
            assert!(notice.contains("recognizer"));
            assert_eq!(notice.contains(&error_words(fetch_flow::UNCONFIRMED)), !own_notice);
        }
    }
}
