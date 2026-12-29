//! Models of one's own: model files on this PC that the user registers under a name, to use
//! them next to the catalog's models (#403).
//!
//! The rules are the shipping app's (`UserModels.tsx`, `modelCatalog.ts`):
//!
//! - Registering only records where the file is, under a name, for one use: nothing is copied,
//!   moved or downloaded, and nothing is switched. The core checks the files.
//! - The uses that take a model of one's own, and the files each takes, are the catalog's
//!   (`kinds[].user_files`): the model file first, required, then the voice changer's index.
//! - The app has not checked where a registered model comes from or its license: the form says
//!   so, and the user checks the terms.
//! - "Use this model" writes the model's paths into the settings through the same checks as
//!   applying a download: the value the settings hold now goes with it, and the core refuses
//!   the switch when it changed or the use is busy.
//! - Removing a registration asks first, and forgets the registration only: the files, and the
//!   settings that name them, stay.
//! - A file that is gone or changed since it was registered cannot be used until it is
//!   registered again.
//!
//! Showing the list only reads the registrations. Nothing is registered, removed or switched but
//! by its own button.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use astarot_core::config::Config;
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{
    ApplyUserModelRequest, FromRequest, RegisterUserModelRequest, RemoveUserModelRequest,
};
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::keys::cpui::settings::user_models as own;
use astarot_i18n::keys::{model_catalog, model_downloads as download_text, path_picker, user_models as text};
use astarot_i18n::{Key, tr};
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest};
use cpui::Ui;
use segal_cpui::{DangerButton, ReadoutTone, SegalTheme, danger_button, status_readout};
use serde_json::{Value, json};

use crate::bundled_asr_proposal::{BundledAsrProposal, USER_MODELS_DIALOG_KEY, is_external_asr_server};
use crate::core_link::{CoreLink, RequestSlot};
use crate::model_downloads::{error_words as download_error_words, file_size};
use crate::settings_frame::{PageUi, sections};

/// The longest name a registration takes.
pub const NAME_LIMIT: usize = 80;
/// The longest path the core takes.
const PATH_LIMIT: usize = 4096;
/// A gap between two looks this long means the list was not shown in between.
const SHOWN_AGAIN: Duration = Duration::from_secs(1);
/// How long a request waits before the list reads the registrations again.
const READ_AGAIN: Duration = Duration::from_secs(10);

/// The files a model of one use is made of: each role and the end of its file's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub target: String,
    pub files: Vec<(String, String)>,
}

/// The uses that take a model of one's own, as the catalog lists them (`kinds`).
pub fn uses_of(catalog: &Value) -> Vec<Use> {
    catalog
        .get("kinds")
        .and_then(Value::as_array)
        .map(|kinds| {
            kinds
                .iter()
                .filter_map(|kind| {
                    let target = kind.get("id")?.as_str()?.to_owned();
                    let files: Vec<(String, String)> = kind
                        .get("user_files")?
                        .as_array()?
                        .iter()
                        .filter_map(|file| Some((file.get("role")?.as_str()?.to_owned(), file.get("suffix")?.as_str()?.to_owned())))
                        .collect();
                    (!files.is_empty()).then_some(Use { target, files })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One registration, as the core lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    pub id: String,
    pub target: String,
    pub name: String,
    /// Each file by its role.
    pub paths: Vec<(String, String)>,
    pub total_bytes: u64,
    /// `ok`, `missing` or `changed`.
    pub status: String,
}

impl Registered {
    fn parse(value: &Value) -> Option<Self> {
        let paths = value
            .get("paths")
            .and_then(Value::as_object)
            .map(|paths| paths.iter().filter_map(|(role, path)| Some((role.clone(), path.as_str()?.to_owned()))).collect())
            .unwrap_or_default();
        Some(Self {
            id: value.get("id")?.as_str()?.to_owned(),
            target: value.get("target")?.as_str()?.to_owned(),
            name: value.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(),
            paths,
            total_bytes: value.get("total_bytes").and_then(Value::as_u64).unwrap_or(0),
            status: value.get("status").and_then(Value::as_str).unwrap_or("missing").to_owned(),
        })
    }

    fn path(&self, role: &str) -> Option<&str> {
        self.paths.iter().find(|(name, _)| name == role).map(|(_, path)| path.as_str())
    }
}

/// What a registration's row says: in use, registered, or a file gone or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    InUse,
    Registered,
    Missing,
    Changed,
}

impl Status {
    fn key(self) -> Key {
        match self {
            Self::InUse => text::status::IN_USE,
            Self::Registered => text::status::REGISTERED,
            Self::Missing => text::status::MISSING,
            Self::Changed => text::status::CHANGED,
        }
    }
}

/// A registration's status: a file gone or changed first, then whether the settings name its
/// model file now.
pub fn status_of(model: &Registered, expected: Option<&Value>) -> Status {
    match model.status.as_str() {
        "missing" => return Status::Missing,
        "changed" => return Status::Changed,
        _ => {}
    }
    let saved = expected.and_then(|expected| expected.get("model")).and_then(Value::as_str).filter(|saved| !saved.is_empty());
    // A use whose settings hold an index too (RVC) is in use only with both files, as the core
    // applies them together; a registration without an index has none.
    let index_holds = expected
        .and_then(|expected| expected.get("index"))
        .and_then(Value::as_str)
        .is_none_or(|index| index == model.path("index").unwrap_or_default());
    if saved.is_some() && saved == model.path("model") && index_holds { Status::InUse } else { Status::Registered }
}

/// What the settings hold now for a use's files: what a switch sends as `expected`, for the
/// core to refuse it when they changed. None for a use whose files no setting holds.
pub fn expected_of(config: &Config, target: &str) -> Option<Value> {
    if target == "rvc" {
        let direct = config.get("DIRECT_VOICE_SETTINGS");
        let text = |name: &str| direct.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        return direct.is_object().then(|| json!({ "model": text("rvc_model"), "index": text("rvc_index") }));
    }
    let (profile, field) = match target {
        "japanese" => ("japanese", "model"),
        "multilingual" => ("multilingual", "model"),
        "asr" => ("asr", "model"),
        "vad" => ("asr", "vad_model"),
        "diarization" => ("asr", "diarization_model"),
        _ => return None,
    };
    let saved = config.get("SPEECH_SERVER_SETTINGS");
    let value = saved.get("profiles")?.get(profile)?.get(field)?.as_str()?;
    Some(json!({ "model": value }))
}

/// A path as typed or pasted: Windows' "Copy as path" wraps it in double quotes.
pub fn clean_path(value: &str) -> &str {
    let text = value.trim();
    if text.len() > 1 && text.starts_with('"') && text.ends_with('"') { text[1..text.len() - 1].trim() } else { text }
}

/// The request of a registration, or why it cannot be sent yet: the name and the files the use
/// takes, each file of its kind. A file other than the model may be left out.
pub fn registration(model_use: &Use, name: &str, paths: &HashMap<String, String>) -> Result<Value, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("name_missing");
    }
    if name.chars().count() > NAME_LIMIT {
        return Err("name_long");
    }
    let mut chosen = serde_json::Map::new();
    for (role, suffix) in &model_use.files {
        let path = clean_path(paths.get(role).map(String::as_str).unwrap_or_default());
        if path.len() > PATH_LIMIT {
            return Err("path_long");
        }
        if path.is_empty() {
            if role == "model" {
                return Err("model_missing");
            }
            continue;
        }
        if !path.to_lowercase().ends_with(&suffix.to_lowercase()) {
            return Err(if role == "model" { "model_kind" } else { "index_kind" });
        }
        chosen.insert(role.clone(), json!(path));
    }
    Ok(json!({ "target": model_use.target, "name": name, "paths": chosen }))
}

/// A refusal in words: the registration's own words, else a download's.
pub fn error_words(code: &str) -> String {
    Key::find(&format!("user_models.errors.{code}"))
        .filter(|key| key.variables().is_empty())
        .map_or_else(|| download_error_words(code), |key| key.to_string())
}

/// What a request was.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sent {
    /// A registration of this name for this use, and the ids that had it before.
    Register { target: String, name: String, before: Vec<String> },
    Remove,
    Apply { target: String },
}

/// Where the keyboard should land once the control it moves to is drawn and enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FocusAfter {
    Back(String),
    Remove(String),
    AfterRemove { removed: String, next: Option<String>, prev: Option<String> },
    AfterApply(String),
}

enum FocusTarget {
    Back(String),
    Remove(String),
    UseOrRemove(String),
    FormTarget,
}

/// The registrations over a [`CoreLink`], and the form that adds one.
pub struct UserModels {
    models: Vec<Registered>,
    /// Why the registrations could not be read, by its code.
    unreadable: Option<String>,
    read: RequestSlot,
    read_at: Option<Instant>,
    /// When the list was last shown: a gap means it is shown anew.
    polled_at: Option<Instant>,
    /// Whether the read under way was sent before a change that went through.
    read_stale: bool,
    request: RequestSlot,
    sent: Option<Sent>,
    sent_at: Option<Instant>,
    /// What the core refused of the last request, by its code.
    refusal: Option<String>,
    /// The registration whose removal is being confirmed.
    removing: Option<String>,
    focus_after: Option<FocusAfter>,
    was_ready: bool,
    // The form.
    target: String,
    name: String,
    paths: HashMap<String, String>,
    /// Why the form was not sent, by its problem's name.
    problem: Option<&'static str>,
    picker_problem: bool,
    /// Proposal to switch to the bundled ASR server after applying an ASR model while external.
    bundled_proposal: BundledAsrProposal,
}

impl Default for UserModels {
    fn default() -> Self {
        Self {
            models: Vec::new(),
            unreadable: None,
            read: RequestSlot::default(),
            read_at: None,
            polled_at: None,
            read_stale: false,
            request: RequestSlot::default(),
            sent: None,
            sent_at: None,
            refusal: None,
            removing: None,
            focus_after: None,
            was_ready: false,
            target: String::new(),
            name: String::new(),
            paths: HashMap::new(),
            problem: None,
            picker_problem: false,
            bundled_proposal: BundledAsrProposal::with_key(USER_MODELS_DIALOG_KEY),
        }
    }
}

/// The picker of a file of the form, by the file's role.
fn picker(role: &str) -> DialogKey {
    DialogKey::new(format!("user-model-{role}"))
}

impl UserModels {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn models(&self) -> &[Registered] {
        &self.models
    }

    /// Whether a request waits for its answer.
    pub fn is_busy(&self) -> bool {
        self.request.is_pending()
    }

    pub(crate) fn mic_model_changing(&self) -> bool {
        self.is_busy() && matches!(&self.sent, Some(Sent::Apply { target }) if matches!(target.as_str(), "asr" | "vad"))
    }

    /// Proposal to switch to the bundled ASR server after applying a user ASR model while external.
    pub fn bundled_proposal(&self) -> &BundledAsrProposal {
        &self.bundled_proposal
    }

    /// Mutable access to the bundled ASR server proposal state.
    pub fn bundled_proposal_mut(&mut self) -> &mut BundledAsrProposal {
        &mut self.bundled_proposal
    }

    fn take_state(&mut self, state: &Value) {
        self.models = state.get("models").and_then(Value::as_array).map(|rows| rows.iter().filter_map(Registered::parse).collect()).unwrap_or_default();
        self.unreadable = state.get("error_code").and_then(Value::as_str).map(str::to_owned);
    }

    /// Once a frame while the list is shown: reads the registrations once, and takes the
    /// answers. Sends nothing else. A core that came or went starts the list anew.
    pub fn poll(&mut self, link: &CoreLink, dialogs: &dyn DialogService, now: Instant) -> Option<Duration> {
        // The list is read again each time it is shown anew: a drive put back while another page
        // was shown makes a missing file usable again.
        if self.polled_at.is_none_or(|polled| now.saturating_duration_since(polled) >= SHOWN_AGAIN) {
            self.focus_after = None;
            if !self.read.is_pending() {
                self.read_at = None;
            }
        }
        self.polled_at = Some(now);
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { target: std::mem::take(&mut self.target), ..Self::default() };
            self.was_ready = ready;
        }
        if !ready {
            return None;
        }
        let switching = self.bundled_proposal.poll(link, Some(link.backend().core().config()));
        // A read sent before a change that went through tells the list from before it.
        if let Some(reply) = self.read.poll(link)
            && !std::mem::take(&mut self.read_stale)
            && let Ok(state) = reply.outcome
        {
            self.take_state(&state);
        }
        if let Some(reply) = self.request.poll(link) {
            let sent = self.sent.take();
            self.sent_at = None;
            match reply.outcome {
                Ok(state) => {
                    self.take_state(&state);
                    self.read_stale = self.read.is_pending();
                    self.refusal = None;
                    // The form is cleared once the list holds a new model with the name sent;
                    // a duplicate refused must not read as the model just registered.
                    match sent {
                        Some(Sent::Register { target, name, before })
                            if self.models.iter().any(|model| model.target == target && model.name == name && !before.contains(&model.id)) =>
                        {
                            self.name.clear();
                            self.paths.clear();
                            self.problem = None;
                        }
                        Some(Sent::Apply { target })
                            if target == "asr" && is_external_asr_server(Some(link.backend().core().config())) =>
                        {
                            self.bundled_proposal.propose();
                        }
                        _ => {}
                    }
                }
                Err(error) => {
                    self.refusal = Some(error.error_code().unwrap_or("user_models_write_failed").to_owned());
                    // The list may have changed meanwhile.
                    self.read_at = None;
                }
            }
        }
        // A picker's answer fills its field.
        for role in ["model", "index"] {
            match dialogs.take_outcome(&picker(role)) {
                Some(DialogOutcome::Picked(paths)) => {
                    // A name that is not UTF-8 cannot be sent as it is: another file may have
                    // the name it would turn into.
                    match paths.first().map(|path| path.to_str()) {
                        Some(Some(path)) => {
                            self.paths.insert(role.to_owned(), path.to_owned());
                            self.problem = None;
                        }
                        Some(None) => self.problem = Some("path_unreadable"),
                        None => {}
                    }
                }
                Some(DialogOutcome::Unavailable) => self.picker_problem = true,
                Some(DialogOutcome::Cancelled) | None => {}
            }
        }
        // A request unanswered for long: the list is read again, as it may have changed.
        if self.sent_at.is_some_and(|sent| now.saturating_duration_since(sent) >= READ_AGAIN) {
            self.sent_at = None;
            self.read_at = None;
        }
        if self.read_at.is_none() && !self.read.is_pending() {
            self.read_at = Some(now);
            self.read.send_command(link, CoreCommand::GetUserModels);
        }
        (self.read.is_pending() || self.request.is_pending() || switching).then_some(Duration::from_millis(250))
    }

    fn send(&mut self, link: &CoreLink, command: CoreCommand, sent: Sent, now: Instant) {
        self.refusal = None;
        self.request.send_command(link, command);
        self.sent = Some(sent);
        self.sent_at = Some(now);
    }

    /// Sends the form's registration, or says why it cannot be sent yet. True when it was sent.
    pub fn register(&mut self, link: &CoreLink, uses: &[Use], now: Instant) -> bool {
        if self.is_busy() || !link.is_ready() {
            return false;
        }
        let Some(model_use) = uses.iter().find(|model_use| model_use.target == self.target) else { return false };
        match registration(model_use, &self.name, &self.paths) {
            Ok(request) => {
                self.problem = None;
                let name = request["name"].as_str().unwrap_or_default().to_owned();
                let before = self.models.iter().filter(|model| model.target == self.target && model.name == name).map(|model| model.id.clone()).collect();
                let sent = Sent::Register { target: self.target.clone(), name, before };
                let parsed = Result::<RegisterUserModelRequest, &'static str>::from_request(&request);
                self.send(link, CoreCommand::RegisterUserModel(parsed), sent, now);
                true
            }
            Err(problem) => {
                self.problem = Some(problem);
                false
            }
        }
    }

    /// Uses a registration: its paths go into the settings, if they still hold `expected`.
    pub fn apply(&mut self, link: &CoreLink, id: &str, expected: &Value, now: Instant) -> bool {
        if self.is_busy() || !link.is_ready() {
            return false;
        }
        let target = self.models.iter().find(|model| model.id == id).map(|model| model.target.clone()).unwrap_or_default();
        let req = (!id.is_empty()).then(|| ApplyUserModelRequest {
            id: id.to_owned(),
            expected: expected.clone(),
        });
        self.send(link, CoreCommand::ApplyUserModel(req), Sent::Apply { target }, now);
        true
    }

    /// Forgets a registration. Its files stay.
    pub fn remove(&mut self, link: &CoreLink, id: &str, now: Instant) -> bool {
        if self.is_busy() || !link.is_ready() {
            return false;
        }
        self.removing = None;
        let parsed = Option::<RemoveUserModelRequest>::from_request(&json!({ "id": id }));
        self.send(link, CoreCommand::RemoveUserModel(parsed), Sent::Remove, now);
        true
    }

    /// What the form holds, as if it was typed: for a test without drawing.
    #[doc(hidden)]
    pub fn fill_for_test(&mut self, target: &str, name: &str, paths: &[(&str, &str)]) {
        self.target = target.to_owned();
        self.name = name.to_owned();
        self.paths = paths.iter().map(|(role, path)| ((*role).to_owned(), (*path).to_owned())).collect();
    }

    /// Why the form was not sent, and what the core refused of the last request, by their names.
    pub fn problem(&self) -> Option<&str> {
        self.problem
    }

    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// What the form's name field holds.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Takes the core's answer as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, state: &Value) {
        self.take_state(state);
    }

    fn take_focus_target(&mut self, ready: bool) -> Option<FocusTarget> {
        if !ready || self.is_busy() {
            return None;
        }
        let waits_for_read = matches!(self.focus_after, Some(FocusAfter::AfterRemove { .. } | FocusAfter::AfterApply(_)));
        if waits_for_read && self.read.is_pending() {
            return None;
        }
        match self.focus_after.take()? {
            FocusAfter::Back(id) => Some(FocusTarget::Back(id)),
            FocusAfter::Remove(id) => Some(FocusTarget::Remove(id)),
            FocusAfter::AfterRemove { removed, next, prev } => {
                let row = [Some(removed), next, prev]
                    .into_iter()
                    .flatten()
                    .find(|id| self.models.iter().any(|model| model.id == *id))
                    .or_else(|| self.models.first().map(|model| model.id.clone()));
                Some(row.map_or(FocusTarget::FormTarget, FocusTarget::Remove))
            }
            FocusAfter::AfterApply(id) => (!self.bundled_proposal.is_open_or_pending()).then_some(FocusTarget::UseOrRemove(id)),
        }
    }

    /// Draws the registrations and the form, under the model list of the advanced page.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        uses: &[Use],
        dialogs: &dyn DialogService,
        now: Instant,
    ) {
        self.show_with_navigation(ui, theme, page, config, link, uses, dialogs, now, None);
    }

    /// Same as [`Self::show`], with an optional callback to open Settings → Speech recognition
    /// (ASR) when switching to the bundled server fails.
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_navigation(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        uses: &[Use],
        dialogs: &dyn DialogService,
        now: Instant,
        on_open_transcription: Option<&mut dyn FnMut()>,
    ) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let busy = self.is_busy();
        let focus_target = self.take_focus_target(ready);
        let small = theme.typography.description;
        let quiet = theme.palette.description_text;
        let mut apply: Option<(String, Value)> = None;
        let mut remove: Option<String> = None;
        let mut register = false;
        let mut pick: Option<(String, String)> = None;

        page.section(ui, sections::USER_MODELS, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(own::TITLE).to_string()}>
                    <col class="w-full gap-sm">
                        {
                            if let Some(code) = &self.unreadable {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&error_words(code)} />
                                });
                            }
                            if let Some(code) = &self.refusal {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&error_words(code)} />
                                });
                            }
                            self.bundled_proposal.show_outcome(ui, theme);
                            if self.models.is_empty() {
                                ui.text(tr!(own::NONE)).text_size(small).text_color(quiet);
                            }
                            let mut missing = false;
                            for (index, model) in self.models.iter().enumerate() {
                                let expected = expected_of(config, &model.target);
                                let status = status_of(model, expected.as_ref());
                                let group = group_words(&model.target);
                                ui.key(("user-model", model.id.as_str()), |ui| {
                                    segal_cpui::view!(ui, theme, {
                                        <col class="w-full gap-xs py-xs">
                                            {
                                                ui.flow().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                                                    segal_cpui::view!(ui, theme, {
                                                        <text class="font-semibold">{&model.name}</text>
                                                    });
                                                    ui.text(&group).text_size(small).text_color(theme.palette.secondary_text);
                                                    ui.text(text::BADGE.to_string()).text_size(small).text_color(theme.palette.secondary_text);
                                                    let tone = if matches!(status, Status::Missing | Status::Changed) { ReadoutTone::Warning } else { ReadoutTone::Info };
                                                    segal_cpui::components::state_chip(ui, theme, &status.key().to_string(), tone);
                                                });
                                                let roles = uses.iter().find(|model_use| model_use.target == model.target).map(|model_use| model_use.files.clone()).unwrap_or_default();
                                                for (role, path) in &model.paths {
                                                    if !roles.is_empty() && !roles.iter().any(|(name, _)| name == role) {
                                                        continue;
                                                    }
                                                    let label = Key::find(&format!("user_models.file.{role}")).map_or_else(|| role.clone(), |key| key.to_string());
                                                    segal_cpui::view!(ui, theme, {
                                                        <row class="w-full gap-sm">
                                                            {
                                                                ui.text(label).text_size(small);
                                                                ui.text(path).w_fill().mono().text_size(small).selectable();
                                                            }
                                                        </row>
                                                    });
                                                }
                                                if !matches!(status, Status::Missing) {
                                                    ui.text(format!("{}: {}", text::SIZE, file_size(model.total_bytes))).text_size(small);
                                                }
                                                match status {
                                                    Status::Missing => missing = true,
                                                    Status::Changed => status_readout(ui, theme, ReadoutTone::Warning, &text::status_help::CHANGED.to_string()),
                                                    _ => {}
                                                }
                                                if self.removing.as_deref() == Some(model.id.as_str()) {
                                                    ui.key("confirm", |ui| {
                                                        ui.text(tr!(text::REMOVE_CONFIRM)).text_size(small);
                                                        segal_cpui::view!(ui, theme, {
                                                            <row class="gap-sm">
                                                                {
                                                                    let back = ui.button(tr!(download_text::BACK)).small().outline().response();
                                                                    page.tab_stop(&back);
                                                                    if matches!(&focus_target, Some(FocusTarget::Back(id)) if id == &model.id) {
                                                                        ui.focus(&back);
                                                                    }
                                                                    let label = tr!(text::REMOVE_CONFIRM_LABEL, name = &model.name).to_string();
                                                                    let off = !ready || busy;
                                                                    let confirm = danger_button(
                                                                        ui,
                                                                        theme,
                                                                        tr!(text::REMOVE_DO),
                                                                        DangerButton { small: true, disabled: off, idle: false, name: Some(&label) },
                                                                    );
                                                                    if !off {
                                                                        page.tab_stop(&confirm);
                                                                    }
                                                                    let escaped = (back.focused() || confirm.focused())
                                                                        && ui.input().preedit.is_empty()
                                                                        && ui.take_key(cpui::Key::Escape);
                                                                    if back.clicked() || escaped {
                                                                        self.removing = None;
                                                                        self.focus_after = Some(FocusAfter::Remove(model.id.clone()));
                                                                        if back.clicked() {
                                                                            page.hold_repeat(ui);
                                                                        }
                                                                        ui.request_repaint();
                                                                    } else if confirm.clicked() && !off {
                                                                        let next = self.models.get(index + 1).map(|m| m.id.clone());
                                                                        let prev = index.checked_sub(1).and_then(|i| self.models.get(i)).map(|m| m.id.clone());
                                                                        self.focus_after = Some(FocusAfter::AfterRemove { removed: model.id.clone(), next, prev });
                                                                        page.hold_repeat(ui);
                                                                        remove = Some(model.id.clone());
                                                                    }
                                                                }
                                                            </row>
                                                        });
                                                    });
                                                } else {
                                                    ui.key("actions", |ui| {
                                                        segal_cpui::view!(ui, theme, {
                                                            <row class="gap-sm">
                                                                {
                                                                    let mut use_focused = false;
                                                                    if status != Status::InUse {
                                                                        let label = tr!(model_catalog::USE_NAMED, name = &model.name).to_string();
                                                                        let off = !ready || busy || status != Status::Registered || expected.is_none();
                                                                        let button = ui.key("use", |ui| {
                                                                            segal_cpui::widgets::named_primary(ui, &text::USE.to_string(), &label, off, true)
                                                                        });
                                                                        if !off {
                                                                            page.tab_stop(&button);
                                                                            if matches!(&focus_target, Some(FocusTarget::UseOrRemove(id)) if id == &model.id) {
                                                                                ui.focus(&button);
                                                                                use_focused = true;
                                                                            }
                                                                        }
                                                                        if button.clicked()
                                                                            && !off
                                                                            && let Some(expected) = &expected
                                                                        {
                                                                            self.focus_after = Some(FocusAfter::AfterApply(model.id.clone()));
                                                                            page.hold_repeat(ui);
                                                                            apply = Some((model.id.clone(), expected.clone()));
                                                                        }
                                                                    }
                                                                    let label = tr!(text::REMOVE_NAMED, name = &model.name).to_string();
                                                                    let off = !ready || busy;
                                                                    let button = ui.key("remove", |ui| {
                                                                        ui.button(tr!(text::REMOVE)).small().outline().disabled(off).aria_label(&label).response()
                                                                    });
                                                                    if !off {
                                                                        page.tab_stop(&button);
                                                                        let land_here = matches!(&focus_target, Some(FocusTarget::Remove(id)) if id == &model.id)
                                                                            || (!use_focused && matches!(&focus_target, Some(FocusTarget::UseOrRemove(id)) if id == &model.id));
                                                                        if land_here {
                                                                            ui.focus(&button);
                                                                        }
                                                                    }
                                                                    if button.clicked() && !off {
                                                                        self.removing = Some(model.id.clone());
                                                                        self.focus_after = Some(FocusAfter::Back(model.id.clone()));
                                                                        page.hold_repeat(ui);
                                                                        ui.request_repaint();
                                                                    }
                                                                }
                                                            </row>
                                                        });
                                                    });
                                                }
                                            }
                                        </col>
                                    });
                                });
                                segal_cpui::view!(ui, theme, {
                                    <separator />
                                });
                            }
                            if missing {
                                segal_cpui::components::status_banner(ui, theme, ReadoutTone::Warning, |ui| {
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Warning} message={&text::status_help::MISSING.to_string()} />
                                    });
                                });
                            }
                        }
                    </col>
                </setting_group>
            });

            // The form: a use, a name, and the files that use takes.
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::REGISTER_TITLE).to_string()}>
                    <col class="w-full gap-sm">
                        {
                            ui.text(tr!(text::REGISTER_HELP)).text_size(small).text_color(quiet);
                            ui.text(tr!(text::TERMS_HELP)).text_size(small);
                            if uses.is_empty() {
                                ui.text(tr!(download_text::LOADING)).text_size(small).text_color(quiet);
                                return;
                            }
                            if !uses.iter().any(|model_use| model_use.target == self.target) {
                                self.target = uses[0].target.clone();
                            }
                            let off = !ready || busy;
                            let mut submitted = false;
                            let fields = if ui.available_width() >= 420. * theme.ui_scaling_percent as f32 / 100. { ui.row() } else { ui.column() };
                            fields.w_fill().gap(theme.spacing.small).children(|ui| {
                                segal_cpui::view!(ui, theme, {
                                    <col class="w-full">
                                        {
                                            ui.text(tr!(own::TARGET)).text_size(small);
                                            let choices: Vec<(String, String)> = uses.iter().map(|model_use| (model_use.target.clone(), group_words(&model_use.target))).collect();
                                            let mut chosen = self.target.clone();
                                            let label = tr!(own::TARGET).to_string();
                                            let select = ui.select(&mut chosen, choices.as_slice()).w_fill().disabled(off).aria_label(&label).response();
                                            if !off {
                                                page.reveal_target(ui, "models.user_models", &select);
                                                if matches!(focus_target, Some(FocusTarget::FormTarget)) {
                                                    ui.focus(&select);
                                                }
                                            }
                                            if chosen != self.target {
                                                self.target = chosen;
                                                self.paths.clear();
                                                self.problem = None;
                                            }
                                        }
                                    </col>
                                    <col class="w-full">
                                        {
                                            let name_label = tr!(text::NAME).to_string();
                                            ui.text(&name_label).text_size(small);
                                            let before = self.name.clone();
                                            let name = ui.text_input(&mut self.name).disabled(off).aria_label(&name_label).placeholder(tr!(text::NAME_PLACEHOLDER)).w_fill().response();
                                            if !off {
                                                page.tab_stop(&name);
                                            }
                                            submitted |= name.submitted();
                                            if self.name.chars().count() > NAME_LIMIT {
                                                self.name = self.name.chars().take(NAME_LIMIT).collect();
                                            }
                                            if self.name != before {
                                                self.problem = None;
                                            }

                                        }
                                    </col>
                                });
                            });
                            let model_use = uses.iter().find(|model_use| model_use.target == self.target).cloned().unwrap_or_else(|| uses[0].clone());

                            for (role, suffix) in &model_use.files {
                                let field_label = Key::find(&format!("user_models.file_field.{role}"))
                                    .map_or_else(|| role.clone(), |key| key.message().arg("kind", suffix.clone()).to_string());
                                ui.text(&field_label).text_size(small);
                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full gap-sm items-center">
                                        {
                                            let path = self.paths.entry(role.clone()).or_default();
                                            let before = path.clone();
                                            let field = ui.text_input(path).disabled(off).aria_label(&field_label).placeholder(tr!(placeholder_text::USER_MODEL_FILE, kind = suffix.as_str())).w_fill().response();
                                            if *path != before {
                                                self.problem = None;
                                            }
                                            if !off {
                                                page.tab_stop(&field);
                                            }
                                            submitted |= field.submitted();
                                            let words = tr!(path_picker::CHOOSE_FILE_FOR, field = &field_label).to_string();
                                            let choose_off = off || !dialogs.is_available();
                                            let choose = ui.button(tr!(path_picker::CHOOSE_FILE)).small().outline().disabled(choose_off).aria_label(&words).response();
                                            if !choose_off {
                                                page.tab_stop(&choose);
                                            }
                                            if choose.clicked() && !choose_off {
                                                pick = Some((role.clone(), suffix.clone()));
                                            }
                                        }
                                    </row>
                                });
                            }
                            if self.picker_problem {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&path_picker::FILE_PICKER_UNAVAILABLE.to_string()} />
                                });
                            }
                            let button = segal_cpui::widgets::primary_action(ui, &text::REGISTER.to_string(), off);
                            if !off {
                                page.tab_stop(&button);
                            }
                            register = (button.clicked() || submitted) && !off;
                            if let Some(problem) = self.problem {
                                let kind = model_use.files.iter().find(|(role, _)| problem.starts_with(role.as_str())).map(|(_, suffix)| suffix.clone()).unwrap_or_default();
                                let words = Key::find(&format!("user_models.problem.{problem}")).map_or_else(|| problem.to_owned(), |key| key.message().arg("kind", kind).to_string());
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&words} />
                                });
                            }
                        }
                    </col>
                </setting_group>
            });
        });

        self.show_bundled_proposal(ui, theme, link, Some(config), on_open_transcription);
        let Some(link) = link.filter(|link| link.is_ready()) else { return };
        if let Some((id, expected)) = apply {
            self.apply(link, &id, &expected, now);
        } else if let Some(id) = remove {
            self.remove(link, &id, now);
        } else if register {
            self.register(link, uses, now);
        }
        if let Some((role, suffix)) = pick {
            self.picker_problem = false;
            let extension = suffix.trim_start_matches('.').to_owned();
            let request = PickRequest::new(PickKind::File).title(tr!(path_picker::CHOOSE_FILE).to_string()).filter(FileFilter::new(suffix.clone(), &[extension.as_str()]));
            if dialogs.request(picker(&role), request).is_err() && !dialogs.is_pending(&picker(&role)) {
                self.picker_problem = true;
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
}

/// A use in words: the catalog's group name.
fn group_words(target: &str) -> String {
    Key::find(&format!("model_catalog.group.{target}")).map_or_else(|| target.to_owned(), |key| key.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rvc() -> Use {
        Use { target: "rvc".into(), files: vec![("model".into(), ".pth".into()), ("index".into(), ".index".into())] }
    }

    fn paths(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(role, path)| ((*role).to_owned(), (*path).to_owned())).collect()
    }

    #[test]
    fn the_uses_are_the_catalogs_kinds_that_take_files() {
        let catalog = json!({ "kinds": [
            { "id": "japanese", "user_files": [{ "role": "model", "suffix": ".gguf" }], "pathless": false },
            { "id": "rvc", "user_files": [{ "role": "model", "suffix": ".pth" }, { "role": "index", "suffix": ".index" }] },
            { "id": "translation", "user_files": [], "pathless": true },
        ] });
        let uses = uses_of(&catalog);
        assert_eq!(uses.iter().map(|model_use| model_use.target.as_str()).collect::<Vec<_>>(), ["japanese", "rvc"]);
        assert_eq!(uses[1], rvc());
    }

    #[test]
    fn a_registration_needs_a_name_and_a_model_file_of_its_kind() {
        assert_eq!(registration(&rvc(), "  ", &paths(&[("model", "C:\\v.pth")])), Err("name_missing"));
        assert_eq!(registration(&rvc(), &"x".repeat(81), &paths(&[("model", "C:\\v.pth")])), Err("name_long"));
        assert_eq!(registration(&rvc(), "Voice", &paths(&[])), Err("model_missing"));
        assert_eq!(registration(&rvc(), "Voice", &paths(&[("model", "C:\\v.onnx")])), Err("model_kind"));
        assert_eq!(registration(&rvc(), "Voice", &paths(&[("model", "C:\\v.pth"), ("index", "C:\\v.txt")])), Err("index_kind"));
        // The index may be left out; the name is trimmed; a path in quotes is taken without them.
        assert_eq!(
            registration(&rvc(), " Voice ", &paths(&[("model", "\"C:\\My Voice.PTH\"")])),
            Ok(json!({ "target": "rvc", "name": "Voice", "paths": { "model": "C:\\My Voice.PTH" } }))
        );
    }

    #[test]
    fn a_registration_in_use_is_the_one_the_settings_name() {
        let model = Registered {
            id: "user-1".into(),
            target: "japanese".into(),
            name: "Mine".into(),
            paths: vec![("model".into(), "C:\\m.gguf".into())],
            total_bytes: 10,
            status: "ok".into(),
        };
        assert_eq!(status_of(&model, Some(&json!({ "model": "C:\\m.gguf" }))), Status::InUse);
        assert_eq!(status_of(&model, Some(&json!({ "model": "C:\\other.gguf" }))), Status::Registered);
        assert_eq!(status_of(&model, Some(&json!({ "model": "" }))), Status::Registered);
        let gone = Registered { status: "missing".into(), ..model.clone() };
        assert_eq!(status_of(&gone, Some(&json!({ "model": "C:\\m.gguf" }))), Status::Missing, "a file gone is said first");

        // RVC: in use only when the index the settings hold is the registration's too.
        let voice = Registered { target: "rvc".into(), paths: vec![("model".into(), "C:\\v.pth".into()), ("index".into(), "C:\\v.index".into())], ..model.clone() };
        assert_eq!(status_of(&voice, Some(&json!({ "model": "C:\\v.pth", "index": "" }))), Status::Registered);
        assert_eq!(status_of(&voice, Some(&json!({ "model": "C:\\v.pth", "index": "C:\\v.index" }))), Status::InUse);
        let without_index = Registered { paths: vec![("model".into(), "C:\\v.pth".into())], ..voice };
        assert_eq!(status_of(&without_index, Some(&json!({ "model": "C:\\v.pth", "index": "" }))), Status::InUse);
        // A path past the limit is refused, not cut.
        assert_eq!(registration(&rvc(), "Mine", &paths(&[("model", &format!("C:\\{}.pth", "a".repeat(4096)))])), Err("path_long"));
    }

    #[test]
    fn a_refusal_is_said_in_the_registrations_words() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(error_words("user_model_exists"), "A model with the same name or the same file is already registered.");
        assert_eq!(error_words("made_up"), "made_up");
    }
}
