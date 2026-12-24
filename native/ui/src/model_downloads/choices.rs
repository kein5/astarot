//! The models one setting can take, as a short list beside what uses them: the detail panel of a
//! node. It offers one file of each model, and the catalog the rest. What a press asks for goes
//! through [`ModelDownloads::after_rows_with_navigation`] like that of a catalog's row, so a
//! download starts from its review alone.

use super::{CatalogModel, Config, CoreLink, Job, ModelDownloads, ModelStatus, error_words, file_size, model_hardware, text, warning_words};
use astarot_core::controller::resource_budget::measured_model_load;
use astarot_i18n::{keys::node_graph::models as words, tr};

/// How a model of the list stands.
#[derive(Debug, Clone, PartialEq)]
pub enum ChoiceState {
    /// The setting names it.
    Selected,
    Downloaded,
    NotDownloaded,
    /// Its files are here, and a server could not read them.
    Unreadable,
    /// It is downloaded or checked now. `fraction` is how far, and `stoppable` whether a press can
    /// still stop it.
    Working { words: String, fraction: Option<f64>, stoppable: bool },
}

/// The memory a model takes where the settings run it. `bytes` is `None` without a figure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelMemory {
    pub on_gpu: bool,
    pub bytes: Option<u64>,
}

/// A memory in one unit, so that the models of a list compare at a glance.
pub(crate) fn memory_size(bytes: u64) -> String {
    const GIB: f64 = (1_u64 << 30) as f64;
    let gib = bytes as f64 / GIB;
    // i18n-exempt: units, written the same in every language
    if gib < 0.05 { format!("{:.0} MiB", gib * 1024.0) } else { format!("{gib:.1} GiB") }
}

impl ModelMemory {
    fn words(self) -> String {
        match self.bytes {
            None => words::MEMORY_UNMEASURED.to_string(),
            Some(bytes) if self.on_gpu => tr!(words::ON_GPU, memory = memory_size(bytes)).to_string(),
            Some(bytes) => tr!(words::ON_CPU, memory = memory_size(bytes)).to_string(),
        }
    }
}

/// One model of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    /// The license, the size of the download and the memory it takes.
    pub facts: Vec<String>,
    pub memory: ModelMemory,
    pub recommended: bool,
    pub state: ChoiceState,
    /// Why it may be too heavy for this PC.
    pub warning: Option<String>,
    /// Why its last download, check or use failed.
    pub problem: Option<String>,
}

/// The models of one setting, those on this PC first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelChoices {
    pub models: Vec<ModelChoice>,
    /// How many of the first ones show before the list is opened: those on this PC and those that
    /// arrive now, and at least a few.
    pub first: usize,
    /// The list has not arrived yet.
    pub loading: bool,
    /// Why none of them can be chosen now.
    pub locked: Option<String>,
    /// What was refused of the last press.
    pub refusal: Option<String>,
    /// A download, a check or a change runs: another waits for it.
    pub busy: bool,
    /// The download that runs is of a model of another list.
    pub elsewhere: bool,
    /// At least one model of this target has downloaded files on this PC, regardless of whether
    /// it is currently verifying or unreadable.
    pub any_downloaded: bool,
}

/// How many models show before the list is opened, with fewer than that on this PC.
const FIRST: usize = 3;

impl ModelDownloads {
    /// The models of `target` for the setting of the mic input, or of Listening with `speaker`.
    pub(crate) fn choices(&self, target: &str, speaker: bool, config: &Config, link: Option<&CoreLink>) -> ModelChoices {
        let picks = self.recommendations(Some(config));
        let on_this_pc = |model: &CatalogModel| {
            self.is_downloaded(&model.id) || self.unusable(&model.id) || self.jobs.get(&model.id).is_some_and(Job::is_active)
        };
        // The other files of one model, smaller or larger, are the catalog's to offer.
        let mut rows: Vec<&CatalogModel> = self.models.iter()
            .filter(|model| model.target == target && (model.default_file || on_this_pc(model))).collect();
        // A choice moves no row: the order depends on what is here, not on what is chosen.
        rows.sort_by_key(|model| if on_this_pc(model) { 0 } else if picks.for_model(model).is_some() { 1 } else { 2 });
        let first = rows.iter().filter(|model| on_this_pc(model)).count().max(FIRST).min(rows.len());
        let ready = link.is_some_and(CoreLink::is_ready);
        let locked = if !ready {
            Some(words::NOT_CONNECTED.to_string())
        } else if link.is_some_and(|link| link.backend().core().model_target_busy(target)) {
            Some(error_words("model_target_busy"))
        } else {
            None
        };
        let any_downloaded = self.models.iter().any(|model| model.target == target && self.is_downloaded(&model.id));
        ModelChoices {
            models: rows.into_iter().map(|model| self.choice(model, speaker, config, picks.for_model(model).is_some())).collect(),
            first,
            loading: self.models.is_empty(),
            locked,
            refusal: self.refusal(),
            busy: self.is_busy(),
            elsewhere: self.jobs.iter().any(|(id, job)| {
                job.is_active() && !self.models.iter().any(|model| model.target == target && model.id == *id)
            }),
            any_downloaded,
        }
    }

    fn choice(&self, model: &CatalogModel, speaker: bool, config: &Config, recommended: bool) -> ModelChoice {
        let job = self.jobs.get(&model.id);
        let state = match self.status_of(model, Some(config)) {
            ModelStatus::Working => job.map_or(ChoiceState::NotDownloaded, |job| ChoiceState::Working {
                words: job.words(),
                fraction: (job.total_bytes > 0 && job.phase != "cancelling").then(|| job.received_bytes as f64 / job.total_bytes as f64),
                stoppable: job.phase != "cancelling" && !self.cancellation.is_pending(),
            }),
            ModelStatus::Unreadable => ChoiceState::Unreadable,
            ModelStatus::NotDownloaded => ChoiceState::NotDownloaded,
            ModelStatus::InUse | ModelStatus::InUseBoth => ChoiceState::Selected,
            ModelStatus::InUseMic if !speaker => ChoiceState::Selected,
            ModelStatus::InUseSpeaker if speaker => ChoiceState::Selected,
            _ => ChoiceState::Downloaded,
        };
        let refused = self.apply_results.values().filter_map(|result| result.failure.as_ref()).find(|(id, _)| *id == model.id);
        let problem = refused.map(|(_, code)| error_words(code))
            .or_else(|| job.filter(|job| job.phase == "failed").and_then(Job::error_words))
            .or_else(|| self.companion_error.as_ref().filter(|(id, _)| *id == model.id).and_then(|_| self.companion_error()));
        let memory = self.memory_of(model);
        let facts = [model.license.clone(), file_size(model.total_bytes), memory.words()];
        ModelChoice {
            id: model.id.clone(),
            name: model.name.clone(),
            facts: facts.into_iter().filter(|fact| !fact.is_empty()).collect(),
            memory,
            recommended,
            state,
            warning: self.warning_of(model).map(|warning| warning_words(&warning)),
            problem,
        }
    }

    /// The memory of a model where its engine runs: what was measured of it in this app, else what
    /// its card and its check say.
    fn memory_of(&self, model: &CatalogModel) -> ModelMemory {
        let mode = self.device_modes.get(&model.target).map_or("auto", String::as_str);
        // Until the devices are known the setting alone says it.
        let on_gpu = if self.hardware.is_ready() { model_hardware::engine_gpu(&self.hardware, mode).is_some() } else { mode != "cpu" };
        let bytes = match measured_model_load(&model.id) {
            Some(load) if on_gpu => Some(load.vram),
            Some(load) => Some(load.in_ram().ram),
            None => model.needs.required_memory(),
        };
        ModelMemory { on_gpu, bytes }
    }

    /// Whether a dialog of a download is open over the page.
    pub(crate) fn dialog_open(&self, ui: &cpui::Ui<'_>) -> bool {
        [super::REVIEW_DIALOG, super::CANCEL_DIALOG, self.bundled_proposal.dialog_key()].iter().any(|key| ui.is_dialog_open(*key))
    }
}

/// The accessible name of the press that opens the review of a model.
pub(crate) fn review_name(name: &str) -> String {
    tr!(astarot_i18n::keys::model_catalog::REVIEW_NAMED, name = name).to_string()
}

/// The accessible name of the press that stops the download of a model.
pub(crate) fn stop_name(name: &str) -> String {
    tr!(text::CANCEL_NAMED, name = name).to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Environment, Platform};
    use serde_json::{Value, json};
    use std::sync::Arc;

    /// Settings of a PC with nothing on it, in a folder that goes with them.
    pub(crate) fn memory_config() -> (tempfile::TempDir, Arc<Config>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let env = Environment {
            version: "0.10.0-test".into(), state_dir: path.clone(), app_dir: path.clone(), data_dir: path,
            platform: Platform::Linux, compute_devices: vec![Environment::cpu_device()], devices: None, websocket_token: None,
        };
        (dir, Config::open_with(env, MemoryStore::new()))
    }

    /// Four recognizers, two of them with a smaller file of their own, and a voice.
    pub(crate) fn catalog() -> Value {
        let model = |id: &str, name: &str, default: bool, memory: u64| json!({
            "id": id, "name": name, "target": "asr", "license": "MIT", "total_bytes": 500_000_000_u64,
            "speech": { "default": default }, "profile": { "memory_bytes": memory },
        });
        json!({ "catalog_version": "1", "models": [
            model("large", "Large", true, 3 << 30),
            model("small", "Small", true, 30 << 20),
            model("large-q4", "Large (q4)", false, 2 << 30),
            model("bare", "Bare", true, 0),
            model("here", "Here", true, 1 << 30),
            model("here-q4", "Here (q4)", false, 1 << 29),
            { "id": "voice", "name": "Voice", "target": "japanese", "license": "MIT", "total_bytes": 1 },
        ]})
    }

    fn read(state: Value, config: &Config, speaker: bool) -> ModelChoices {
        let mut downloads = ModelDownloads::new();
        downloads.set_for_test(&catalog(), &state);
        downloads.choices("asr", speaker, config, None)
    }

    fn ids(choices: &ModelChoices) -> Vec<&str> {
        choices.models.iter().map(|model| model.id.as_str()).collect()
    }

    fn of<'a>(choices: &'a ModelChoices, id: &str) -> &'a ModelChoice {
        choices.models.iter().find(|model| model.id == id).unwrap_or_else(|| panic!("{id} is not listed"))
    }

    #[test]
    fn a_list_has_one_file_of_each_model_and_those_on_this_pc_first() {
        let (_dir, config) = memory_config();
        let none = read(json!({ "jobs": {}, "downloaded": {}, "unreadable": [] }), &config, false);
        assert_eq!(ids(&none), ["large", "small", "bare", "here"], "the other files are the catalog's to offer");
        assert_eq!(none.first, 3);

        let some = read(json!({
            "jobs": { "bare": { "job_id": "1", "phase": "downloading", "received_bytes": 1, "total_bytes": 4 } },
            "downloaded": { "here": { "model": "/m/here" }, "here-q4": { "model": "/m/here-q4" } },
            "unreadable": ["small"],
        }), &config, false);
        assert_eq!(ids(&some), ["small", "bare", "here", "here-q4", "large"]);
        assert_eq!(some.first, 4, "all that is on this PC or arrives shows without opening the list");
        assert!(some.busy && !some.elsewhere);
    }

    #[test]
    fn a_choice_moves_no_row_and_is_read_for_the_input_it_is_for() {
        let (_dir, config) = memory_config();
        let here = json!({ "jobs": {}, "downloaded": { "large": { "model": "/m/large" }, "here": { "model": "/m/here" } } });
        let before = read(here.clone(), &config, false);
        config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut saved = saved.clone();
            saved["profiles"]["asr"]["model"] = json!("/m/here");
            saved["profiles"]["asr"]["listening_model"] = json!("/m/large");
            saved
        });
        let (mic, listening) = (read(here.clone(), &config, false), read(here, &config, true));
        assert_eq!(ids(&before), ids(&mic));
        assert_eq!((&of(&mic, "here").state, &of(&mic, "large").state), (&ChoiceState::Selected, &ChoiceState::Downloaded));
        assert_eq!((&of(&listening, "here").state, &of(&listening, "large").state), (&ChoiceState::Downloaded, &ChoiceState::Selected));
    }

    #[test]
    fn a_row_says_the_license_the_size_and_the_memory_where_the_model_runs() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, config) = memory_config();
        let mut downloads = ModelDownloads::new();
        downloads.set_for_test(&catalog(), &json!({ "jobs": {}, "downloaded": {} }));
        let facts = |downloads: &ModelDownloads, id: &str| of(&downloads.choices("asr", false, &config, None), id).facts.clone();
        assert_eq!(facts(&downloads, "large"), vec!["MIT", &file_size(500_000_000), "GPU about 3.0 GiB"]);
        assert_eq!(facts(&downloads, "small"), vec!["MIT", &file_size(500_000_000), "GPU about 30 MiB"]);
        assert_eq!(facts(&downloads, "bare"), vec!["MIT", &file_size(500_000_000), "Memory not measured"]);
        downloads.device_modes.insert("asr".into(), "cpu".into());
        assert_eq!(facts(&downloads, "large"), vec!["MIT", &file_size(500_000_000), "RAM about 3.0 GiB"]);
    }

    #[test]
    fn a_failed_download_says_why_and_one_of_another_list_holds_these_back() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, config) = memory_config();
        let failed = read(json!({
            "jobs": { "small": { "job_id": "1", "phase": "failed", "error_code": "download_failed" } }, "downloaded": {},
        }), &config, false);
        let small = of(&failed, "small");
        assert_eq!(small.state, ChoiceState::NotDownloaded);
        assert_eq!(small.problem.as_deref(), Some(error_words("download_failed").as_str()));
        assert!(!failed.busy);

        let other = read(json!({
            "jobs": { "voice": { "job_id": "2", "phase": "downloading", "received_bytes": 0, "total_bytes": 1 } }, "downloaded": {},
        }), &config, false);
        assert!(other.busy && other.elsewhere);
    }

    #[test]
    fn nothing_can_be_chosen_before_the_app_is_ready() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, config) = memory_config();
        let choices = read(json!({ "jobs": {}, "downloaded": {} }), &config, false);
        assert_eq!(choices.locked, Some(words::NOT_CONNECTED.to_string()));
        assert!(ModelDownloads::new().choices("asr", false, &config, None).loading);
    }
}
