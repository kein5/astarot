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

use astarot_i18n::keys::{model_catalog, model_downloads as text};
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::{FontWeight, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, fold, progress, separator, status_readout};
use serde_json::{Value, json};

use astarot_core::config::Config;

use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::model_hardware::{self, Hardware, Needs, Reason, Warning};
use crate::fetch_flow::{self, Fetch, UNCONFIRMED, review_buttons, review_in};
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
pub(crate) struct Review {
    model: String,
    catalog_version: String,
    consent: bool,
    acknowledged: BTreeSet<String>,
    /// A link that could not be opened, shown to be copied.
    link_error: Option<String>,
}

/// What the list asks its host to do this frame; nothing is done by the list itself.
const REVIEW_DIALOG: &str = "model-download-review";
/// A gap between two looks this long means the list was not shown in between.
const SHOWN_AGAIN: Duration = Duration::from_secs(1);

/// The model downloads over a [`CoreLink`]: the catalog, the state, the review and its start.
#[derive(Default)]
pub struct ModelDownloads {
    more_pages: usize,
    catalog_version: String,
    models: Vec<CatalogModel>,
    jobs: HashMap<String, Job>,
    downloaded: BTreeSet<String>,
    /// The reads, and the start or the cancel on its way.
    fetch: Fetch,
    review: Option<Review>,
    breakdown_open: bool,
    /// What the core refused of the last start or cancel, by its code.
    refusal: Option<String>,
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
        self.fetch.is_pending() || self.jobs.values().any(Job::is_active)
    }

    /// The model whose review is open.
    pub fn reviewed(&self) -> Option<&str> {
        self.review.as_ref().map(|review| review.model.as_str())
    }

    /// What the core refused of the last start or cancel, in words.
    pub fn refusal(&self) -> Option<String> {
        self.refusal.as_deref().map(error_words)
    }

    /// Once a frame while the list is shown: reads what is due and takes the answers
    /// ([`fetch_flow::poll`]). Starts nothing.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let wait = fetch_flow::poll(self, link, now);
        if !link.is_ready() {
            return wait;
        }
        let probing = self.poll_hardware(link, now);
        match (wait, probing) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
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
            self.hardware_read.send(link, &endpoint::get_data("model_download_hardware"), None);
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
        self.hardware_refresh.send(link, &endpoint::run("refresh_model_download_hardware"), Some(&json!({})));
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

    /// Takes a probe's answer as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_hardware_for_test(&mut self, hardware: &Value) {
        self.hardware = Hardware::parse(hardware);
    }

    /// The list is shown again: what is on this PC is read again at the next look, as another
    /// screen may have downloaded a model meanwhile.
    pub fn read_state_again(&mut self) {
        self.fetch.read_state_again();
    }

    /// The start or the cancel was refused, or is unconfirmed.
    fn refused(&mut self, code: String) {
        self.refusal = Some(code);
    }

    /// The start or the cancel was accepted: it is no longer unconfirmed.
    fn accepted(&mut self) {
        if self.refusal.as_deref() == Some(UNCONFIRMED) {
            self.refusal = None;
        }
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
        self.fetch.send(link, "start_model_download", &request, now);
        self.review = None;
        true
    }

    /// Cancels the download of a model that runs.
    pub fn cancel(&mut self, link: &CoreLink, id: &str, now: Instant) -> bool {
        let Some(job) = self.jobs.get(id).filter(|job| job.is_active() && job.phase != "cancelling") else { return false };
        self.fetch.cancel(link, "cancel_model_download", id, &job.job_id, now);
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
            link_error: None,
        });
    }

    /// Draws the list of models: each with its license and size, what its download is doing,
    /// and the button that opens its review or cancels its download. Draws the review while one
    /// is open. `link` carries a press to the core; without one the list only shows.
    /// `stops` is told of each row's button that can be pressed: its host makes them stops of Tab,
    /// so that Tab also reaches the rows that have scrolled out of view.
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        stops: &mut dyn FnMut(&cpui::Response),
    ) {
        if self.models.is_empty() {
            self.fetch.show_missing(ui, theme, link.is_some_and(CoreLink::is_ready), stops, [text::LOADING, text::CATALOG_ERROR, text::CATALOG_EMPTY]);
            return;
        }
        ui.text(tr!(text::HELP)).text_size(theme.typography.description).text_color(theme.palette.description_text);
        if let Some(refusal) = self.refusal() {
            status_readout(ui, theme, ReadoutTone::Failed, &refusal);
        }
        self.show_hardware_refresh(ui, theme, link, stops);
        let pressed = self.show_rows(ui, theme, link, stops, None);
        self.after_rows(ui, theme, link, urls, now, pressed);
    }

    /// The button that has the probe the warnings read measure the PC again, on the user's press,
    /// and what it is doing meanwhile.
    pub fn show_hardware_refresh(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, stops: &mut dyn FnMut(&cpui::Response)) {
        ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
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
                ui.text(tr!(text::HARDWARE_PROBING)).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
            }
        });
    }

    /// Draws the rows of the models whose ids are in `only`, or of every model: what a page that
    /// needs some of the models shows of them. Draws no review: the page calls
    /// [`Self::after_rows`] once a frame with what its rows answered, after all of them. Answers
    /// the model whose review was asked for and the one whose download is to be cancelled.
    pub fn show_rows(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        stops: &mut dyn FnMut(&cpui::Response),
        only: Option<&[String]>,
    ) -> (Option<String>, Option<String>) {
        if self.models.is_empty() {
            if self.fetch.catalog_answered() {
                self.fetch.show_missing(ui, theme, link.is_some_and(CoreLink::is_ready), stops, [text::LOADING, text::CATALOG_ERROR, text::CATALOG_EMPTY]);
                return Default::default();
            }
            ui.text(tr!(text::LOADING)).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
            return (None, None);
        }
        let busy = self.is_busy();
        let mut review = None;
        let mut cancel = None;
        let mut warned = false;
        // The core downloads one model at a time: a download of a model not listed here keeps
        // these waiting, and that is said, as its own row is not shown.
        if let Some(ids) = only
            && self.jobs.iter().any(|(id, job)| job.is_active() && !ids.contains(id))
        {
            status_readout(ui, theme, ReadoutTone::Info, &tr!(text::errors::DOWNLOAD_BUSY).to_string());
        }
        // Limit the full Advanced list. Always keep an active job and its Cancel button visible.
        const PAGE: usize = 12;
        let limit = if only.is_none() { PAGE * (1 + self.more_pages) } else { self.models.len() };
        let visible = self.models.iter().take(limit).filter(|model| only.is_none_or(|ids| ids.contains(&model.id)));
        let active = self.jobs.iter().filter(|(_, job)| job.is_active())
            .filter_map(|(id, _)| self.models.iter().skip(limit).find(|model| &model.id == id));
        for model in visible.chain(active) {
            let job = self.jobs.get(&model.id);
            let warning = self.warning_of(model);
            warned |= warning.is_some();
            let style = cpui::Style::column().w_fill().gap(theme.spacing.xsmall).py(theme.spacing.small);
            ui.container(style).children(|ui| {
                ui.text(&model.name).font_weight(FontWeight::SEMIBOLD);
                let facts = [model.license.clone(), file_size(model.total_bytes)].join(" · ");
                ui.text(facts).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                if let Some(warning) = &warning {
                    show_warning(ui, theme, warning);
                }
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
                    let off = link.is_none() || cancelling;
                    let label = tr!(text::CANCEL_NAMED, name = &model.name).to_string();
                    let stop = ui.button(tr!(text::CANCEL)).small().outline().disabled(off).aria_label(&label).response();
                    if !off {
                        stops(&stop);
                    }
                    if stop.clicked() {
                        cancel = Some(model.id.clone());
                    }
                } else if !self.downloaded.contains(&model.id) {
                    // Opens the review only: nothing is downloaded before its Start.
                    let label = tr!(model_catalog::REVIEW_NAMED, name = &model.name).to_string();
                    let open = ui.button(tr!(text::REVIEW)).small().outline().disabled(busy).aria_label(&label).response();
                    if !busy {
                        stops(&open);
                    }
                    if open.clicked() {
                        review = Some(model.id.clone());
                    }
                }
            });
            separator(ui, theme);
        }
        if limit < self.models.len() {
            let more = ui.button(astarot_i18n::keys::cpui::MORE_MODELS.to_string()).outline().response();
            stops(&more);
            if more.clicked() {
                self.more_pages += 1;
                ui.request_repaint();
            }
        }
        // A page's own list that warns has the way to measure again too: one who changed the
        // GPU need not go to the advanced page for it.
        if only.is_some() && warned {
            self.show_hardware_refresh(ui, theme, link, stops);
        }
        (review, cancel)
    }

    /// What follows the rows of a frame: opens the review a row asked for, sends the cancel a row
    /// asked for, and draws the review while one is open. Once a frame, after every row.
    pub fn after_rows(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        pressed: (Option<String>, Option<String>),
    ) {
        fetch_flow::after_rows(self, ui, theme, link, urls, now, pressed);
    }

    /// The review of the model being reviewed, while its dialog is open.
    fn show_review(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        let Some(mut review) = review_in(ui, REVIEW_DIALOG, &mut self.review) else { return };
        let Some(model) = self.models.iter().find(|model| model.id == review.model).cloned() else {
            ui.close_dialog(REVIEW_DIALOG);
            return;
        };
        let busy = self.is_busy();
        let warning = self.warning_of(&model);
        let mut breakdown_open = self.breakdown_open;
        let (mut back, mut start) = (false, false);
        let title = tr!(text::WARNING_TITLE).to_string();
        dialog(ui, theme, REVIEW_DIALOG, &title, |ui| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                ui.text(model.summary());
                // Only a guide: the download can still be agreed to and started.
                if let Some(warning) = &warning {
                    show_warning(ui, theme, warning);
                }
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
                let (back_words, start_words) = (text::BACK.to_string(), text::START.to_string());
                (back, start) = review_buttons(ui, theme.spacing.small, &back_words, &start_words, agreed, busy);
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
    status_readout(ui, theme, ReadoutTone::Warning, &tr!(words::BADGE).to_string());
    ui.text(warning_words(warning)).text_size(theme.typography.description);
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

fetch_flow::fetched!(ModelDownloads, Review, "model_download_catalog", "model_download_state", "download_failed", REVIEW_DIALOG);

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
}
