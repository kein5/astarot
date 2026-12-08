//! Downloading a model: the review that shows what it is and asks for consent, and the download
//! it starts.
//!
//! A model is downloaded only after its license and size were shown and the user agreed
//! (`AGENTS.md`, "User actions and consent"; `docs/internals/model-downloads.md`). The rules are
//! the shipping app's (`catalogCard.tsx`, `ModelDownloads.tsx`, `modelRestrictions.ts`):
//!
//! - The review lists each file with its license and size, what the license restricts, what
//!   the download connects to, and in a fold the provider, the pages, where it is saved and
//!   each file's exact size.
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
//!
//! A downloaded model is verified and kept. Choosing it for a feature is the feature's page's
//! step and is not done here.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use astarot_i18n::keys::model_downloads as text;
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::{FontWeight, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, focus_when_shown, fold, progress, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint};

/// How often the downloads' state is read while one runs or a request waits.
pub const POLL_EVERY: Duration = Duration::from_millis(750);
/// How long a request waits for its answer before it is given up as unconfirmed.
pub const REQUEST_WAIT: Duration = Duration::from_secs(10);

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
fn grouped(value: u64) -> String {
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
    pub error_code: Option<String>,
}

impl Job {
    fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            job_id: value.get("job_id")?.as_str()?.to_owned(),
            action: text_of(value, "action"),
            phase: text_of(value, "phase"),
            received_bytes: value.get("received_bytes").and_then(Value::as_u64).unwrap_or(0),
            total_bytes: value.get("total_bytes").and_then(Value::as_u64).unwrap_or(0),
            error_code: value.get("error_code").and_then(Value::as_str).filter(|code| !code.is_empty()).map(str::to_owned),
        })
    }

    /// Whether it still runs, so it can be cancelled and its state is read again.
    pub fn is_active(&self) -> bool {
        matches!(self.phase.as_str(), "queued" | "downloading" | "verifying" | "cancelling")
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
            format!("{phase} · {received} / {total}")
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

/// The review that is open: the model, the catalog version it was opened with, and what is
/// ticked.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Review {
    model: String,
    catalog_version: String,
    consent: bool,
    acknowledged: BTreeSet<String>,
    /// A link that could not be opened, shown to be copied.
    link_error: Option<String>,
}

/// What the list asks its host to do this frame; nothing is done by the list itself.
const REVIEW_DIALOG: &str = "model-download-review";

/// The model downloads over a [`CoreLink`]: the catalog, the state, the review and its start.
#[derive(Default)]
pub struct ModelDownloads {
    catalog_version: String,
    models: Vec<CatalogModel>,
    catalog_read: RequestSlot,
    catalog_asked: bool,
    jobs: HashMap<String, Job>,
    downloaded: BTreeSet<String>,
    state_read: RequestSlot,
    state_asked: Option<Instant>,
    /// The newest state taken, by the core's number for it.
    observation: Option<u128>,
    /// The start or the cancel on its way, and when it was sent.
    request: RequestSlot,
    request_sent: Option<Instant>,
    review: Option<Review>,
    breakdown_open: bool,
    /// What the core refused of the last start or cancel, by its code.
    refusal: Option<String>,
    was_ready: bool,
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

    /// Whether the model's files are on this PC.
    pub fn is_downloaded(&self, id: &str) -> bool {
        self.downloaded.contains(id)
    }

    /// Whether a start or a cancel waits for its answer, or a download runs.
    pub fn is_busy(&self) -> bool {
        self.request.is_pending() || self.jobs.values().any(Job::is_active)
    }

    /// The model whose review is open.
    pub fn reviewed(&self) -> Option<&str> {
        self.review.as_ref().map(|review| review.model.as_str())
    }

    /// What the core refused of the last start or cancel, in words.
    pub fn refusal(&self) -> Option<String> {
        self.refusal.as_deref().map(error_words)
    }

    /// Once a frame while the list is shown: reads the catalog once and the state while
    /// something runs, and takes the answers. Starts nothing. Returns how long until the next
    /// read is due, or none while nothing runs.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, ..Self::default() };
        }
        if !ready {
            return None;
        }
        if let Some(reply) = self.catalog_read.poll(link)
            && let Ok(catalog) = reply.outcome
        {
            self.take_catalog(&catalog);
        }
        if let Some(reply) = self.state_read.poll(link)
            && let Ok(state) = reply.outcome
        {
            self.take_state(&state);
        }
        if let Some(reply) = self.request.poll(link) {
            self.request_sent = None;
            match reply.outcome {
                Ok(state) => {
                    self.take_state(&state);
                    // Answered after all: it is no longer unconfirmed.
                    if self.refusal.as_deref() == Some("request_unconfirmed") {
                        self.refusal = None;
                    }
                }
                Err(error) => {
                    self.refusal = Some(error.error_code().unwrap_or("download_failed").to_owned());
                    // A catalog that changed is read again, so the next review shows the new one.
                    self.catalog_asked = false;
                }
            }
        }
        // A request the core has not answered in time is said to be unconfirmed, once. It is
        // still waited for: the core may yet start the download, and its answer then brings the
        // job. Meanwhile the state is read on, as for any request on its way.
        if self.request_sent.is_some_and(|sent| now.saturating_duration_since(sent) >= REQUEST_WAIT) {
            self.request_sent = None;
            self.refusal = Some("request_unconfirmed".to_owned());
        }
        if !self.catalog_asked {
            self.catalog_asked = true;
            self.catalog_read.send(link, &endpoint::get_data("model_download_catalog"), None);
        }
        let due = self.state_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= POLL_EVERY);
        if (self.state_asked.is_none() || self.is_busy()) && due && !self.state_read.is_pending() {
            self.state_asked = Some(now);
            self.state_read.send(link, &endpoint::get_data("model_download_state"), None);
        }
        self.is_busy().then(|| self.state_asked.map_or(Duration::ZERO, |asked| (asked + POLL_EVERY).saturating_duration_since(now)))
    }

    fn take_catalog(&mut self, catalog: &Value) {
        self.catalog_version = text_of(catalog, "catalog_version");
        self.models = catalog
            .get("models")
            .and_then(Value::as_array)
            .map(|models| models.iter().filter_map(CatalogModel::parse).collect())
            .unwrap_or_default();
    }

    /// Takes a state of the downloads, unless a newer one was taken already: a read that set out
    /// before a start may arrive after the start's own answer, and would take the job away.
    fn take_state(&mut self, state: &Value) {
        let observation = state.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse::<u128>().ok());
        if let (Some(seen), Some(new)) = (self.observation, observation)
            && new < seen
        {
            return;
        }
        if observation.is_some() {
            self.observation = observation;
        }
        if let Some(jobs) = state.get("jobs").and_then(Value::as_object) {
            self.jobs = jobs.iter().filter_map(|(id, job)| Some((id.clone(), Job::parse(job)?))).collect();
        }
        if let Some(downloaded) = state.get("downloaded").and_then(Value::as_object) {
            self.downloaded = downloaded.keys().cloned().collect();
        }
    }

    /// Opens the review of a model, with nothing ticked.
    pub fn open_review(&mut self, ui: &mut Ui<'_>, id: &str) {
        if !self.models.iter().any(|model| model.id == id) {
            return;
        }
        self.review = Some(Review {
            model: id.to_owned(),
            catalog_version: self.catalog_version.clone(),
            consent: false,
            acknowledged: BTreeSet::new(),
            link_error: None,
        });
        self.breakdown_open = false;
        self.refusal = None;
        ui.open_dialog(REVIEW_DIALOG);
    }

    /// The review's Start: sends the download's start with the consent given in the review.
    /// True when it was sent, which is only with the consent and every restriction ticked.
    pub fn start_reviewed(&mut self, link: &CoreLink, now: Instant) -> bool {
        let Some(review) = self.review.as_ref() else { return false };
        let Some(model) = self.models.iter().find(|model| model.id == review.model) else { return false };
        if self.is_busy() || !link.is_ready() || !can_start(model, review.consent, &review.acknowledged) {
            return false;
        }
        let request = start_request(model, &review.catalog_version, &review.acknowledged);
        self.request.send(link, &endpoint::run("start_model_download"), Some(&request));
        self.request_sent = Some(now);
        self.review = None;
        true
    }

    /// Cancels the download of a model that runs.
    pub fn cancel(&mut self, link: &CoreLink, id: &str, now: Instant) -> bool {
        let Some(job) = self.jobs.get(id).filter(|job| job.is_active() && job.phase != "cancelling") else {
            return false;
        };
        let request = json!({ "id": id, "job_id": job.job_id });
        self.request.send(link, &endpoint::run("cancel_model_download"), Some(&request));
        self.request_sent = Some(now);
        true
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, catalog: &Value, state: &Value) {
        self.take_catalog(catalog);
        self.take_state(state);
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
            link_error: None,
        });
    }

    /// Draws the list of models: each with its license and size, what its download is doing,
    /// and the button that opens its review or cancels its download. Draws the review while one
    /// is open. `link` carries a press to the core; without one the list only shows.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        if self.models.is_empty() {
            ui.text(tr!(text::LOADING)).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
            return;
        }
        ui.text(tr!(text::HELP)).text_size(theme.typography.description).text_color(theme.palette.description_text);
        if let Some(refusal) = self.refusal() {
            status_readout(ui, theme, ReadoutTone::Failed, &refusal);
        }
        let busy = self.is_busy();
        let mut review = None;
        let mut cancel = None;
        for model in &self.models {
            let job = self.jobs.get(&model.id);
            let style = cpui::Style::column().w_fill().gap(theme.spacing.xsmall).py(theme.spacing.small);
            ui.container(style).children(|ui| {
                ui.text(&model.name).font_weight(FontWeight::SEMIBOLD);
                let facts = [model.license.clone(), file_size(model.total_bytes)].join(" · ");
                ui.text(facts).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                if let Some(job) = job {
                    status_readout(ui, theme, job.tone(), &job.words());
                    if job.is_active() && job.phase != "cancelling" {
                        let fraction = (job.total_bytes > 0).then(|| job.received_bytes as f64 / job.total_bytes as f64);
                        progress(ui, theme, ReadoutTone::Info, &tr!(text::PROGRESS).to_string(), fraction);
                    }
                    if let Some(error) = job.error_words() {
                        status_readout(ui, theme, ReadoutTone::Failed, &error);
                    }
                } else if self.downloaded.contains(&model.id) {
                    status_readout(ui, theme, ReadoutTone::Active, &tr!(text::PHASE_READY).to_string());
                }
                if job.is_some_and(Job::is_active) {
                    let cancelling = job.is_some_and(|job| job.phase == "cancelling");
                    if ui.button(tr!(text::CANCEL)).small().outline().disabled(link.is_none() || cancelling).clicked() {
                        cancel = Some(model.id.clone());
                    }
                } else if !self.downloaded.contains(&model.id) {
                    // Opens the review only: nothing is downloaded before its Start.
                    if ui.button(tr!(text::REVIEW)).small().outline().disabled(busy).clicked() {
                        review = Some(model.id.clone());
                    }
                }
            });
            ui.separator();
        }
        if let Some(id) = review {
            self.open_review(ui, &id);
        }
        if let (Some(id), Some(link)) = (cancel, link) {
            self.cancel(link, &id, now);
        }
        self.show_review(ui, theme, link, urls, now);
    }

    /// The review of the model being reviewed, while its dialog is open.
    fn show_review(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        if !ui.is_dialog_open(REVIEW_DIALOG) {
            // Closed by Escape or a press outside: the review is over, and what was ticked with it.
            self.review = None;
            return;
        }
        let Some(mut review) = self.review.take() else {
            ui.close_dialog(REVIEW_DIALOG);
            return;
        };
        let Some(model) = self.models.iter().find(|model| model.id == review.model).cloned() else {
            ui.close_dialog(REVIEW_DIALOG);
            return;
        };
        let busy = self.is_busy();
        let mut breakdown_open = self.breakdown_open;
        let (mut back, mut start) = (false, false);
        let title = tr!(text::WARNING_TITLE).to_string();
        dialog(ui, theme, REVIEW_DIALOG, &title, |ui| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                ui.text(model.summary());
                for kind in &model.restrictions {
                    let known = if RESTRICTIONS.contains(&kind.as_str()) { kind.as_str() } else { "other" };
                    let title = model.restriction_words(known, "title").unwrap_or_default();
                    let note = model.restriction_words(known, "note").unwrap_or_default();
                    status_readout(ui, theme, ReadoutTone::Warning, &title);
                    ui.text(note).text_size(theme.typography.description);
                }
                if let Some(notice) = Key::find(&format!("model_downloads.notice_{}", model.notice)).filter(|key| key.variables().is_empty()) {
                    ui.text(notice.to_string()).text_size(theme.typography.description);
                }
                let connection =
                    if model.target == "voicevox" { text::CONNECTION_NOTICE_VOICEVOX } else { text::CONNECTION_NOTICE };
                ui.text(connection.to_string()).text_size(theme.typography.description);

                let breakdown = tr!(text::BREAKDOWN).to_string();
                fold(ui, theme, &breakdown, &mut breakdown_open, |ui| {
                    ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                        if !model.provider.is_empty() {
                            ui.text(tr!(text::PROVIDER, provider = &model.provider)).text_size(theme.typography.description);
                        }
                        ui.text(tr!(text::SOURCE)).text_size(theme.typography.description);
                        links(ui, urls, &model.sources, &mut review.link_error);
                        ui.text(tr!(text::LICENSE_LINKS)).text_size(theme.typography.description);
                        links(ui, urls, &model.licenses, &mut review.link_error);
                        ui.text(tr!(text::DESTINATION)).text_size(theme.typography.description);
                        ui.text(&model.destination).mono().text_size(theme.typography.description).selectable();
                        for (filename, size) in &model.artifacts {
                            let exact = tr!(text::EXACT_BYTES, bytes = grouped(*size)).to_string();
                            let line = format!("{filename} · {exact} ({})", file_size(*size));
                            ui.text(line).mono().text_size(theme.typography.description);
                        }
                        ui.text(tr!(text::NO_START)).text_size(theme.typography.description);
                    });
                });
                if let Some(url) = &review.link_error {
                    status_readout(ui, theme, ReadoutTone::Failed, &tr!(text::LINK_ERROR).to_string());
                    ui.text(url).mono().text_size(theme.typography.description).selectable();
                }

                ui.checkbox(&mut review.consent, tr!(text::CONSENT));
                // One more box per restriction, each ticked on its own. A kind without words
                // has no box, so it can never be acknowledged.
                for kind in model.restrictions.iter().filter(|kind| RESTRICTIONS.contains(&kind.as_str())) {
                    let Some(words) = model.restriction_words(kind, "acknowledge") else { continue };
                    let mut ticked = review.acknowledged.contains(kind);
                    if ui.checkbox(&mut ticked, words).changed() {
                        if ticked {
                            review.acknowledged.insert(kind.clone());
                        } else {
                            review.acknowledged.remove(kind);
                        }
                    }
                }
                let agreed = can_start(&model, review.consent, &review.acknowledged);
                ui.row().w_fill().gap(theme.spacing.small).justify_end().children(|ui| {
                    // Back has the keyboard when the review opens: Enter then starts nothing.
                    let back_button = ui.button(tr!(text::BACK)).outline().response();
                    focus_when_shown(ui, &back_button);
                    back = back_button.clicked();
                    start = ui.button(tr!(text::START)).primary().disabled(!agreed || busy).clicked() && agreed;
                });
            });
        });
        self.breakdown_open = breakdown_open;
        self.review = Some(review);
        if back {
            self.review = None;
            ui.close_dialog(REVIEW_DIALOG);
        } else if start
            && let Some(link) = link
            && self.start_reviewed(link, now)
        {
            ui.close_dialog(REVIEW_DIALOG);
        }
    }
}

/// The links of a list, one button each. A link that cannot be opened is kept to be shown, so
/// that it can be copied.
pub(crate) fn links(ui: &mut Ui<'_>, urls: &dyn UrlOpener, list: &[String], failed: &mut Option<String>) {
    for url in list {
        if ui.button(url).link().small().clicked() && urls.open(url).is_err() {
            *failed = Some(url.clone());
        }
    }
}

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
        assert_eq!(running.words(), "Downloading model… · 1.00 GiB / 2.00 GiB");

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
        downloads.take_state(&running);
        assert!(downloads.is_busy());
        // Read before the start, answered after it.
        downloads.take_state(&json!({ "observation_id": "100", "jobs": {} }));
        assert!(downloads.job("nllb").is_some(), "the older state changes nothing");
        assert!(downloads.is_busy(), "so the state is still read, and the download can be cancelled");
        downloads.take_state(&json!({ "observation_id": "300", "jobs": {} }));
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
}
