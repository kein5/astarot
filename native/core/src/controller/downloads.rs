//! Model downloads and the hardware probe behind them ([`controller.py`]: `getModelDownload*`,
//! `startModelDownload`, `cancelModelDownload`, `applyModelDownload`; `astarot_ops::downloads`).
//! A model already on the PC is checked instead of downloaded (`/run/check_model_download`, #1263),
//! and its files are verified on the user's press alone (`/run/verify_model_download`, #517).
//!
//! A download starts only from the user's consent to one entry of the current catalog, and for
//! an entry with restrictions (a non-commercial license) from their separate acknowledgement
//! too ([`astarot_ops::downloads::Downloads::start`]); nothing here reaches the network or the disk
//! otherwise. Applying a finished download is a separate
//! request that writes the verified paths into the settings, and only when the settings still
//! hold what the user saw (`expected`) and nothing runs on that target. The failures answer
//! `{"error_code": ...}` without the error body, as Python's `_modelDownloadFailure` did: 409
//! for a state that may pass, 400 otherwise.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

use super::routes::{Builder, OPEN};
use super::{Core, OpsPorts, ok};
use crate::config::Environment;
use crate::errors::UiErrorCode;
use crate::protocol::Reply;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use astarot_ops::downloads::catalog;
use astarot_ops::downloads::hardware::{BinarySource, HardwareProbe};
use astarot_ops::downloads::translation_catalog::{self, TranslationCatalog};
use astarot_ops::downloads::transcription_catalog::{self, TranscriptionCatalog};
use astarot_ops::downloads::user_models::{self, UserModels};
use astarot_ops::downloads::{Downloads, Error};
use astarot_ops::telemetry::Telemetry;
use crate::config::keys;

/// How long the hardware probe may take (`HardwareProbe(timeout=3)`).
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// How long shutdown waits for a download, an apply or a probe (`close(timeout=2)`).
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Makes the download manager of a root ([`OpsPorts::model_downloads`]).
pub type DownloadsSource = Arc<dyn Fn(&Path) -> Result<Downloads, Error> + Send + Sync>;
/// Finds the bundled speech.cpp ([`OpsPorts::speech_binary`]).
pub type SpeechBinary = Arc<dyn Fn(&Environment) -> Result<PathBuf, String> + Send + Sync>;

/// The default [`OpsPorts::model_downloads`]: the reviewed catalog over the public transport.
pub(crate) fn default_downloads(root: &Path) -> Result<Downloads, Error> {
    Downloads::new(root)
}

/// The default [`OpsPorts::speech_binary`]: the checked speech.cpp of the app's bundle
/// (`runtime.bundled_binary`, `<resources>/build/speechcpp`). With both Linux builds it is the
/// Vulkan build when it lists its devices on this PC, else the CPU build, so that the probe
/// sees the devices a server can use.
pub(crate) fn default_speech_binary(env: &Environment) -> Result<PathBuf, String> {
    let builds = astarot_speech_server::builds::Builds::find(&super::speech::bundle_folders(env), &astarot_speech_server::bundle::pinned());
    builds
        .for_listing(|binary| astarot_speech_server::devices::device_rows(binary, &None).is_some())
        .ok_or_else(|| astarot_speech_server::Code::SpeechBundleMissingOrInvalid.to_string())
}

/// What the download and usage-event endpoints keep for the run.
pub(crate) struct Ops {
    pub(super) downloads: Downloads,
    pub(super) hardware: HardwareProbe,
    pub(super) telemetry: Telemetry,
    /// The models the user registered under a name (#403).
    pub(super) user_models: UserModels,
    /// The translation entries the user added to the translation catalog (#413). Shared with
    /// the settings, which record when the key store takes an entry's key.
    pub(super) translation_catalog: Arc<TranslationCatalog>,
    /// The speech recognition APIs the user added (#414). Shared with the settings, which record
    /// when the key store takes an entry's key.
    pub(super) transcription_catalog: Arc<TranscriptionCatalog>,
    /// Held while an apply checks and writes the settings (Python's `_speech_settings_lock` and
    /// `_voice_settings_lock`).
    apply_lock: Mutex<()>,
    /// This run's hook in the error reports ([`crate::errors::register_report_hook`]).
    report_hook: u64,
}

impl Ops {
    fn new(env: &Environment, ports: &OpsPorts, readiness: Arc<super::readiness::Watch>) -> Self {
        // Next to config.json, as Python's `Path(config_path).parent / 'downloaded_models'`;
        // chat reading finds the OCR models there too.
        let root = env.state_dir.join("downloaded_models");
        let downloads = (ports.model_downloads)(&root).expect("the reviewed catalog is valid");
        downloads.on_settle(Arc::new(move || readiness.poke()));
        let (source, env_copy) = (Arc::clone(&ports.speech_binary), env.clone());
        let binary: BinarySource = Arc::new(move || source(&env_copy));
        let hardware = HardwareProbe::new(Arc::clone(&binary), PROBE_TIMEOUT);
        let telemetry = (ports.telemetry)();
        telemetry.set_hardware_source(Arc::new(move || {
            let binary = binary().ok();
            Some(astarot_ops::telemetry::hardware::cached(binary.as_deref(), astarot_ops::telemetry::hardware::TIMEOUT))
        }));
        // Every reported error code reaches the usage events (`register_error_report_hook`);
        // the telemetry itself sends nothing until it is started, and once a day per code.
        let reporter = telemetry.clone();
        let report_hook = crate::errors::register_report_hook(Arc::new(move |code| reporter.track_error(code)));
        let user_models = UserModels::new(env.state_dir.join(user_models::FILE_NAME));
        let translation_catalog = Arc::new(TranslationCatalog::new(env.state_dir.join(translation_catalog::FILE_NAME)));
        let transcription_catalog = Arc::new(TranscriptionCatalog::new(env.state_dir.join(transcription_catalog::FILE_NAME)));
        Ops { downloads, hardware, telemetry, user_models, translation_catalog, transcription_catalog, apply_lock: Mutex::new(()), report_hook }
    }

    /// Takes this run's hook away: the error codes of a later run are not counted here.
    pub(super) fn stop_reporting(&self) {
        crate::errors::unregister_report_hook(self.report_hook);
    }
}

impl Drop for Ops {
    fn drop(&mut self) {
        self.stop_reporting();
    }
}

impl Core {
    /// Whether a bundled server is using the model's settings. The apply
    /// handler checks again under the settings lock before saving.
    pub fn model_target_busy(&self, target: &str) -> bool {
        let Some((profile, field)) = catalog::speech_field(target) else { return false };
        if profile == "asr" {
            return self.recognition_models_busy();
        }
        astarot_speech_server::settings::Profile::from_name(profile)
            .is_ok_and(|p| self.speech_servers().file_in_use(p, field))
    }

    /// Made on first use, so that a run that never asks touches nothing.
    pub(crate) fn ops(&self) -> &Ops {
        self.ops.get_or_init(|| Ops::new(self.config().environment(), &self.services().ops, Arc::clone(self.readiness_watch())))
    }

    /// Share the Appearance page's manager with Stop all, including across window rebuilds.
    pub fn share_font_downloads(&self, manager: Arc<Downloads>) -> Arc<Downloads> {
        let _opening = self.opening.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fonts = self.font_downloads.get_or_init(|| manager);
        if self.shutdown_requested() {
            fonts.request_close();
        }
        Arc::clone(fonts)
    }

    pub(crate) fn font_download_generation(&self) -> u64 {
        self.font_downloads.get().map_or(0, |fonts| fonts.generation())
    }

    pub(crate) fn download_generation(&self) -> u64 {
        self.ops.get().map_or(0, |ops| ops.downloads.generation())
    }

    /// None while a download changes its state.
    pub fn workflow_downloads_idle(&self) -> Option<bool> {
        let models = self.ops.get().map_or(Some(true), |ops| ops.downloads.idle());
        let setup = self.voice().map_or(Some(true), |v| v.runtime_idle());
        let fonts = self.font_downloads.get().map_or(Some(true), |fonts| fonts.idle());
        if [models, setup, fonts].contains(&Some(false)) { return Some(false); }
        Some(models? && setup? && fonts?)
    }

    pub(crate) fn cancel_workflow_downloads(&self, models: u64, fonts: u64, current: impl Fn() -> bool) -> bool {
        let fonts_stopped = self.font_downloads.get().is_none_or(|manager| manager.cancel_active(fonts, &current));
        let models_stopped = self.ops.get().is_none_or(|ops| ops.downloads.cancel_active(models, current));
        fonts_stopped && models_stopped
    }

    /// Stops the downloads and the probe at shutdown: every owner is told first, then each is
    /// waited for (`Controller.shutdown`).
    pub(crate) fn close_downloads(&self) {
        let ops = self.ops.get();
        if let Some(ops) = ops {
            ops.downloads.request_close();
        }
        if let Some(fonts) = self.font_downloads.get()
            && !fonts.close(CLOSE_TIMEOUT)
        {
            self.step("[fonts] download shutdown pending");
        }
        let Some(ops) = ops else { return };
        if !ops.downloads.close(CLOSE_TIMEOUT) {
            self.step("[models] download/apply shutdown pending");
        }
        if !ops.hardware.close(CLOSE_TIMEOUT) {
            self.step("[models] hardware inspection shutdown pending");
        }
    }

    /// Writes the paths of a verified download or a registered model into the settings
    /// (`_applyModelPaths`). For a download it runs at the manager's commit point; a refusal
    /// leaves the download ready.
    /// `listening`: a recognition model for Listening alone (#1242), written to the asr profile's
    /// `listening_model`.
    fn apply_model_paths(&self, target: &str, id: &str, paths: &[(String, String)], expected: &Value, listening: bool) -> Result<(), Error> {
        let path = |role: &str| paths.iter().find(|(r, _)| r == role).map(|(_, p)| p.clone());
        if catalog::kind(target).is_some_and(|kind| kind.pathless) || target == catalog::VOICEVOX_TARGET {
            // Chat reading, the local translation and in-app VOICEVOX find verified downloads by
            // catalog id; no setting holds a path. VOICEVOX's voice packs are listed apart from the
            // kinds (`catalog::voicevox`), so its target is named here.
            if !(expected.is_null() || *expected == json!({})) {
                return Err(Error::Code(UiErrorCode::DownloadRequestInvalid.as_str()));
            }
            if target == catalog::TRANSLATION_TARGET {
                self.translation_model_downloaded(id);
            }
            return Ok(());
        }
        let rvc = target == "rvc";
        if listening && target != "asr" {
            return Err(Error::Code(UiErrorCode::DownloadRequestInvalid.as_str()));
        }
        let keys: &[&str] = if rvc { &["model", "index"] } else { &["model"] };
        let shaped = expected.as_object().is_some_and(|o| o.len() == keys.len() && keys.iter().all(|k| o.get(*k).is_some_and(Value::is_string)));
        if !shaped {
            return Err(Error::Code(UiErrorCode::DownloadRequestInvalid.as_str()));
        }
        let ops = self.ops();
        let _held = ops.apply_lock.lock().unwrap();
        let config = self.config();
        if rvc {
            if !(self.services().ops.model_target_idle)("rvc") {
                return Err(Error::Code(UiErrorCode::ModelTargetBusy.as_str()));
            }
            // Under the voice settings' lock, refused while a conversion runs (`voice`).
            self.apply_rvc_download(expected, &path("model").unwrap_or_default(), &path("index").unwrap_or_default()).map_err(Error::Code)?;
        } else {
            // A VAD or diarization file goes to a field of the asr profile; `expected` names
            // that field's value, not the recognizer's.
            let Some((profile, field)) = catalog::speech_field(target) else {
                return Err(Error::Code(UiErrorCode::DownloadRequestInvalid.as_str()));
            };
            let (field, server) = if listening { ("listening_model", "asr_listening") } else { (field, profile) };
            let vad = {
                // Read, checked against `expected` and written back under the lock the Settings
                // page saves them under: settings it saved meanwhile are not put back
                // (`docs/spec/atomicity.md`, RV-08). What uses the model and whether the VAD could
                // be turned on are read under it too, so that a wait for a save does not leave
                // them as they were before the save.
                let _settings = self.speech_servers().settings_guard();
                let running = astarot_speech_server::settings::Profile::from_name(server).is_ok_and(|p| self.speech_servers().file_in_use(p, field));
                // Realtime recognition listening on the bundled server keeps its model in use.
                let recognizing = profile == "asr" && self.realtime_uses_bundled_server();
                if running || recognizing || !(self.services().ops.model_target_idle)(profile) || !self.voice_target_idle(profile) {
                    return Err(Error::Code(UiErrorCode::ModelTargetBusy.as_str()));
                }
                let vad = self.vad_available();
                let mut settings = config.read(keys::SPEECH_SERVER_SETTINGS);
                let slot = astarot_speech_server::settings::Profile::from_name(profile).ok().and_then(|row| settings.file_mut(row, field));
                let Some(slot) = slot else {
                    return Err(Error::Code(UiErrorCode::DownloadRequestInvalid.as_str()));
                };
                if expected["model"].as_str() != Some(slot.as_str()) {
                    return Err(Error::Code(UiErrorCode::SettingsChanged.as_str()));
                }
                *slot = path("model").unwrap_or_default();
                config.write(keys::SPEECH_SERVER_SETTINGS, settings).map_err(|_| Error::Code(UiErrorCode::DownloadApplyFailed.as_str()))?;
                vad
            };
            self.vad_available_since(vad);
        }
        Ok(())
    }
}

impl Core {
    /// The files of an RVC voice model for its audition (#415), by id: `(model, index)`, the
    /// index empty when there is none. A catalog entry counts once its download is on this PC, a
    /// registered model while its files are as registered. `None` otherwise, and for a model of
    /// another use. The paths never leave the core.
    pub(crate) fn rvc_model_files(&self, id: &str) -> Option<(String, String)> {
        let ops = self.ops();
        let files = if ops.downloads.entries().iter().any(|entry| entry.id == id) {
            if !ops.downloads.entries().iter().any(|entry| entry.id == id && entry.target == "rvc") {
                return None;
            }
            let downloaded = to_value(ops.downloads.downloaded());
            downloaded.get(id)?.as_object()?.iter().map(|(role, path)| (role.clone(), path.as_str().unwrap_or_default().to_owned())).collect::<Vec<_>>()
        } else {
            let (target, paths) = ops.user_models.usable(id).ok()?;
            if target != "rvc" {
                return None;
            }
            paths
        };
        let path = |role: &str| files.iter().find(|(r, _)| r == role).map(|(_, path)| path.clone());
        let model = path("model").filter(|model| !model.is_empty())?;
        Some((model, path("index").unwrap_or_default()))
    }

    /// A catalog translation model was downloaded or applied: its weight is marked as downloaded, as
    /// the CTranslate2 download told the UI (`downloaded_ctranslate2_weight`). The manager has
    /// verified every file in its folder before this runs.
    fn translation_model_downloaded(&self, id: &str) {
        #[cfg(feature = "onnx-translation")]
        if let Some((weight, _)) = super::translation_onnx::weight_of_catalog_id(id) {
            let config = self.config();
            // In the table as it is now: the translation catalog's refresh writes it too
            // (`docs/spec/atomicity.md`, AR-04, RV-09).
            config.update(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT.name(), |weights| {
                let mut weights = weights.clone();
                if let Some(map) = weights.as_object_mut() {
                    map.insert(weight.to_string(), json!(true));
                }
                weights
            });
            if config.read(keys::CTRANSLATE2_WEIGHT_TYPE) == weight {
                self.set_translation_available(true);
            }
            self.notify("downloaded_ctranslate2_weight", json!({ "weight_type": weight, "downloaded": true }));
        }
        #[cfg(not(feature = "onnx-translation"))]
        let _ = id;
    }
}

impl Core {
    /// Whether a model of the download catalog for the local translation's `weight` is being
    /// downloaded, and whether the catalog has one (`setupNeeds.ts` read the catalog the same way
    /// before #1333): the catalog lists a translation model by the weight it is made from, one
    /// entry per variant ([`super::readiness::translation_catalog_ids`]).
    pub(crate) fn translation_download_state(&self, weight: &str) -> (bool, Option<bool>) {
        let ids = super::readiness::translation_catalog_ids(weight);
        let ops = self.ops();
        let listed: Vec<&str> = ops.downloads.entries().iter()
            .filter(|entry| entry.target == "translation" && ids.iter().any(|id| *id == *entry.id))
            .map(|entry| &*entry.id)
            .collect();
        let jobs = to_value(ops.downloads.state())["jobs"].clone();
        // Still coming: not yet on this PC, and not failed or cancelled.
        let downloading = listed.iter().any(|id| jobs[*id]["phase"].as_str().is_some_and(|phase| ["queued", "downloading", "verifying"].contains(&phase)));
        (downloading, Some(!listed.is_empty()))
    }
}

fn to_value(json: astarot_ops::json::Json) -> Value {
    serde_json::to_value(json).expect("plain JSON converts")
}

/// `_modelDownloadFailure`.
fn failure(code: &str) -> Reply {
    // 409 for a state that may pass ([`crate::errors::refusal_status`]), 400 otherwise.
    Reply::status(crate::errors::refusal_status(code), json!({ "error_code": code }))
}

fn answer(result: Result<astarot_ops::json::Json, Error>, other: &str) -> Reply {
    match result {
        Ok(state) => ok(to_value(state)),
        Err(Error::Code(code)) => failure(code),
        // A file error or a fixed description: neither is shown; the UI gets the fixed code.
        Err(_) => failure(other),
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    use crate::protocol::input::downloads::{
        ApplyModelDownloadRequest, ApplyUserModelRequest, CancelModelDownloadRequest, HardwareRefreshRequest, ModelCatalogRequest,
        RegisterUserModelRequest, RemoveUserModelRequest, StartModelDownloadRequest,
    };
    // The built-in CTranslate2 download and its reviews (`legacy_models`) are gone: the core
    // retired the download in 0.5.0, and the UI's half of it went with #1015.
    b.with("/get/data/model_download_catalog", OPEN, |core, _| core.model_download_catalog_reply());
    b.with("/get/data/model_download_hardware", OPEN, |core, _| core.model_download_hardware_reply());
    b.command("/run/refresh_model_download_hardware", OPEN, |core, request: Option<HardwareRefreshRequest>| {
        core.refresh_model_download_hardware_reply(request)
    });
    b.with("/get/data/model_download_state", OPEN, |core, _| core.model_download_state_reply());
    b.command("/run/start_model_download", OPEN, |core, request: Result<StartModelDownloadRequest, &'static str>| {
        core.start_model_download_reply(request)
    });
    // A model already on the PC (#1263): its files are checked, never downloaded, and no consent is
    // asked. The job then applies as a download's does.
    b.command("/run/check_model_download", OPEN, |core, request: Option<ModelCatalogRequest>| {
        core.check_model_download_reply(request)
    });
    // The files of a model on the PC verified when the user asks (#517): the check above with
    // nothing applied after it, for bytes that changed while the size did not. The job ends
    // `verified`, or fails with `model_files_changed` and leaves the files for a download.
    b.command("/run/verify_model_download", OPEN, |core, request: Option<ModelCatalogRequest>| match request {
        Some(request) => answer(core.ops().downloads.verify(&request.raw), UiErrorCode::DownloadFailed.as_str()),
        None => failure(UiErrorCode::DownloadRequestInvalid.as_str()),
    });
    b.command("/run/cancel_model_download", OPEN, |core, request: Option<CancelModelDownloadRequest>| {
        core.cancel_model_download_reply(request)
    });
    b.command("/run/apply_model_download", OPEN, |core, request: Option<ApplyModelDownloadRequest>| {
        core.apply_model_download_reply(request)
    });
    // Models the user registers under a name (#403). The routes carry "user_model" so the
    // process log masks their names and paths (`log::SENSITIVE_ENDPOINT_MARKERS`).
    b.with("/get/data/user_models", OPEN, |core, _| core.user_models_reply());
    b.command("/run/register_user_model", OPEN, |core, request: Result<RegisterUserModelRequest, &'static str>| {
        core.register_user_model_reply(request)
    });
    b.command("/run/remove_user_model", OPEN, |core, request: Option<RemoveUserModelRequest>| {
        core.remove_user_model_reply(request)
    });
    b.command("/run/apply_user_model", OPEN, |core, request: Option<ApplyUserModelRequest>| {
        core.apply_user_model_reply(request)
    });
}

impl Core {
    pub(crate) fn model_download_catalog_reply(&self) -> Reply {
        ok(to_value(self.ops().downloads.catalog()))
    }

    pub(crate) fn model_download_hardware_reply(&self) -> Reply {
        ok(to_value(self.ops().hardware.state()))
    }

    pub(crate) fn refresh_model_download_hardware_reply(
        &self,
        request: Option<crate::protocol::input::downloads::HardwareRefreshRequest>,
    ) -> Reply {
        if request.is_none() {
            return failure(UiErrorCode::DownloadRequestInvalid.as_str());
        }
        match self.ops().hardware.refresh() {
            Ok(state) => ok(to_value(state)),
            Err(code) => Reply::status(409, json!({ "error_code": code })),
        }
    }

    pub(crate) fn model_download_state_reply(&self) -> Reply {
        ok(to_value(self.ops().downloads.state()))
    }

    pub(crate) fn start_model_download_reply(
        self: &Arc<Self>,
        request: Result<crate::protocol::input::downloads::StartModelDownloadRequest, &'static str>,
    ) -> Reply {
        let request = match request {
            Ok(request) => request,
            Err(code) => return failure(code),
        };
        let owner = Arc::downgrade(self);
        let result = self.ops().downloads.start_with(&request.raw, move |entry| {
            if entry.target == catalog::TRANSLATION_TARGET
                && let Some(core) = owner.upgrade()
            {
                core.translation_model_downloaded(&entry.id);
            }
        });
        answer(result, UiErrorCode::DownloadFailed.as_str())
    }

    pub(crate) fn check_model_download_reply(
        &self,
        request: Option<crate::protocol::input::downloads::ModelCatalogRequest>,
    ) -> Reply {
        match request {
            Some(request) => answer(self.ops().downloads.check(&request.raw), UiErrorCode::DownloadFailed.as_str()),
            None => failure(UiErrorCode::DownloadRequestInvalid.as_str()),
        }
    }

    pub(crate) fn cancel_model_download_reply(
        &self,
        request: Option<crate::protocol::input::downloads::CancelModelDownloadRequest>,
    ) -> Reply {
        match request {
            Some(crate::protocol::input::downloads::CancelModelDownloadRequest { id, job_id }) => {
                answer(self.ops().downloads.cancel(&id, &job_id), UiErrorCode::DownloadFailed.as_str())
            }
            None => failure(UiErrorCode::DownloadRequestInvalid.as_str()),
        }
    }

    pub(crate) fn apply_model_download_reply(
        &self,
        request: Option<crate::protocol::input::downloads::ApplyModelDownloadRequest>,
    ) -> Reply {
        let Some(crate::protocol::input::downloads::ApplyModelDownloadRequest {
            id,
            job_id,
            expected,
            listening,
            select_if_empty,
        }) = request
        else {
            return failure(UiErrorCode::DownloadRequestInvalid.as_str());
        };
        let mut select = false;
        let result = self.ops().downloads.apply(&id, &job_id, |entry, paths| {
            select = select_if_empty && matches!(entry.target.as_str(), "asr" | "vad");
            self.apply_model_paths(&entry.target, &entry.id, paths, &expected, listening)
        });
        if let Ok(state) = &result
            && select
            && !self.select_local_engine_if_empty()
        {
            let mut state = to_value(state.clone());
            state["engine_selection_failed"] = json!(true);
            return ok(state);
        }
        answer(result, UiErrorCode::DownloadApplyFailed.as_str())
    }

    pub(crate) fn user_models_reply(&self) -> Reply {
        ok(self.ops().user_models.state())
    }

    pub(crate) fn register_user_model_reply(
        &self,
        request: Result<crate::protocol::input::downloads::RegisterUserModelRequest, &'static str>,
    ) -> Reply {
        let request = match request {
            Ok(request) => request,
            Err(code) => return failure(code),
        };
        match self.ops().user_models.register(&request.raw) {
            Ok(state) => ok(state),
            Err(error) => failure(error.code().unwrap_or(UiErrorCode::UserModelsWriteFailed.as_str())),
        }
    }

    pub(crate) fn remove_user_model_reply(
        &self,
        request: Option<crate::protocol::input::downloads::RemoveUserModelRequest>,
    ) -> Reply {
        let Some(request) = request else { return failure(UiErrorCode::UserModelInvalid.as_str()) };
        match self.ops().user_models.remove(&request.raw) {
            Ok(state) => ok(state),
            Err(error) => failure(error.code().unwrap_or(UiErrorCode::UserModelsWriteFailed.as_str())),
        }
    }

    pub(crate) fn apply_user_model_reply(
        &self,
        request: Option<crate::protocol::input::downloads::ApplyUserModelRequest>,
    ) -> Reply {
        let Some(crate::protocol::input::downloads::ApplyUserModelRequest { id, expected }) = request else {
            return failure(UiErrorCode::UserModelInvalid.as_str());
        };
        let ops = self.ops();
        let result = ops
            .user_models
            .usable(&id)
            .and_then(|(target, paths)| self.apply_model_paths(&target, &id, &paths, &expected, false));
        match result {
            Ok(()) => ok(ops.user_models.state()),
            Err(Error::Code(code)) => failure(code),
            Err(_) => failure(UiErrorCode::DownloadApplyFailed.as_str()),
        }
    }
}

#[cfg(test)]
mod refusal_tests {
    use crate::errors::{Family, StatusClass, UiErrorCode, refusal_status};
    use astarot_ops::downloads::{transcription_catalog as asr_catalog, translation_catalog as mt_catalog};
    use std::collections::HashSet;

    #[test]
    fn the_refusals_answered_with_409_are_those_the_endpoints_listed() {
        // The rows up to `vc_runtime_closed` held these lists. The 409 refusals after them are the
        // ones the core answers elsewhere, moved into the table group by group (#1796).
        let lists = UiErrorCode::DownloadBusy as usize..=UiErrorCode::VcRuntimeClosed as usize;
        // The lists `CONFLICTS` of downloads.rs, translation_catalog.rs and transcription_catalog.rs,
        // and the one of the RVC runtime's setup (`runtime_status` of controller/voice), held until
        // #1350.
        let listed = [
            "download_busy",
            "downloads_closed",
            "stale_job",
            "download_not_ready",
            "settings_changed",
            "model_target_busy",
            "model_not_downloaded",
            UiErrorCode::TranslationCatalogInUse.as_str(),
            UiErrorCode::TranslationCatalogUnusable.as_str(),
            UiErrorCode::TranslationCatalogKeyUnreadable.as_str(),
            mt_catalog::codes::EXISTS,
            UiErrorCode::TranscriptionCatalogUnusable.as_str(),
            UiErrorCode::TranscriptionCatalogKeyUnreadable.as_str(),
            asr_catalog::codes::EXISTS,
            asr_catalog::codes::UNREADABLE,
            astarot_voice_conversion::Code::VcRuntimeBusy.as_str(),
            astarot_voice_conversion::Code::VcRuntimeClosed.as_str(),
        ];
        for code in listed {
            assert_eq!(refusal_status(code), 409, "{code}");
        }
        let table: HashSet<&str> = UiErrorCode::ALL
            .iter()
            .filter(|code| code.metadata().family == Family::Refusal && code.metadata().status_class == StatusClass::Conflict)
            .filter(|code| lists.contains(&(**code as usize)))
            .map(|code| code.as_str())
            .collect();
        assert_eq!(table, HashSet::from(listed));
        // The others are answered with 400, the codes of the full body and the failures too.
        for code in ["download_request_invalid", mt_catalog::codes::UNREADABLE, "TRANSLATION_MODEL_MISSING", "speech_server_exited", "consent_required", "vc_runtime_changed", "vc_runtime_request_invalid", "", "free text"] {
            assert_eq!(refusal_status(code), 400, "{code}");
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{Config, Environment, Platform, keys};
    use crate::controller::{Core, Services};
    use crate::dispatch::Output;
    use crate::errors::UiErrorCode;
    use crate::log::Log;
    use astarot_ops::downloads::Error;
    use astarot_speech_server::settings::Profile;
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    /// What the core tells the UI, by endpoint.
    #[derive(Default)]
    struct Told(Mutex<Vec<(String, Value)>>);

    impl Told {
        fn of(&self, endpoint: &str) -> Vec<Value> {
            self.0.lock().unwrap().iter().filter(|(e, _)| e == endpoint).map(|(_, value)| value.clone()).collect()
        }
    }

    impl Output for Told {
        fn answer(&self, _: u16, endpoint: Option<&str>, value: &Value) {
            if let Some(endpoint) = endpoint {
                self.0.lock().unwrap().push((endpoint.to_owned(), value.clone()));
            }
        }
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    fn core_with(dir: &std::path::Path, told: Arc<Told>, services: Services) -> Arc<Core> {
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.join("app"),
            data_dir: dir.join("data"),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        Core::new(config, Arc::new(Log::disabled()), told, services)
    }

    fn core(dir: &std::path::Path) -> Arc<Core> {
        core_with(dir, Arc::default(), Services::default())
    }

    fn vad_model(core: &Core) -> Value {
        core.config().read_json(keys::SPEECH_SERVER_SETTINGS)["profiles"]["asr"]["vad_model"].clone()
    }

    /// Sets a file of the asr profile, as a save of the Settings page does.
    fn set_asr_file(core: &Core, field: &str, path: &str) {
        let mut settings = core.config().read(keys::SPEECH_SERVER_SETTINGS);
        *settings.file_mut(Profile::Asr, field).unwrap() = path.to_owned();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, settings).unwrap();
    }

    /// Applies a downloaded VAD model on a thread of its own, as the downloads do.
    fn apply_vad(core: &Arc<Core>, expected: &str) -> JoinHandle<Result<(), Error>> {
        let core = Arc::clone(core);
        let expected = json!({ "model": expected });
        std::thread::spawn(move || core.apply_model_paths("vad", "vad-test", &[("model".into(), "/downloads/vad.gguf".into())], &expected, false))
    }

    /// Waits until `apply` asks for the servers' settings lock that the test holds. From then
    /// on, nothing it does under the lock can have happened yet, however slowly it was started.
    fn wait_until_asked<T>(core: &Core, apply: &JoinHandle<T>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.speech_servers().settings_waiting() == 0 {
            assert!(!apply.is_finished(), "the apply ended without asking for the servers' settings lock");
            assert!(Instant::now() < deadline, "the apply did not ask for the servers' settings lock within 10 s");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // RV-08 (`docs/spec/atomicity.md`): a downloaded model's apply read the speech servers'
    // settings, checked the field against what the page expected and wrote them back under the
    // downloads' own lock, while the Settings page saves them under the servers' settings lock.
    // Settings the page saved in between were put back. Nothing outside can stop the apply
    // between its read and its write, so the test holds the servers' settings lock as a save
    // does, and the apply must wait for it: once it asks for the lock, it has not written.
    #[test]
    fn a_model_s_apply_waits_for_a_save_of_the_speech_servers_settings() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        assert_eq!(vad_model(&core), json!(""));

        let held = core.speech_servers().settings_guard();
        let apply = apply_vad(&core, "");
        wait_until_asked(&core, &apply);
        assert_eq!(vad_model(&core), json!(""), "the apply wrote before it had the settings' lock");
        drop(held);

        assert!(apply.join().unwrap().is_ok(), "the apply goes on once the save is done");
        assert_eq!(vad_model(&core), json!("/downloads/vad.gguf"));
    }

    // The UI learns whether the VAD can be turned on from a change it is told of: the apply
    // compares the state after its write with the state before it. Read before the wait for a
    // save, the state before missed what the save changed, and a change was not told: a save
    // that emptied the VAD model and told the UI so, then the apply of a new VAD model, left
    // the UI saying the VAD could not be turned on.
    #[test]
    fn a_model_s_apply_tells_the_vad_change_against_the_save_it_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let core = core_with(dir.path(), Arc::clone(&told), Services::default());
        set_asr_file(&core, "model", "/models/asr.gguf");
        set_asr_file(&core, "vad_model", "/models/vad-old.gguf");
        assert!(core.vad_available());

        let held = core.speech_servers().settings_guard();
        let apply = apply_vad(&core, "");
        wait_until_asked(&core, &apply);
        // The save the apply waits for empties the VAD model.
        set_asr_file(&core, "vad_model", "");
        assert!(!core.vad_available());
        drop(held);

        assert!(apply.join().unwrap().is_ok());
        assert_eq!(vad_model(&core), json!("/downloads/vad.gguf"));
        assert_eq!(told.of("/get/data/vad_available"), vec![json!(true)], "the UI is told the VAD can be turned on again");
    }

    // Whether something uses the model was checked before the wait for a save, and a server
    // started meanwhile did not stop the apply. It is checked under the lock now.
    #[test]
    fn a_model_s_apply_is_refused_when_its_model_came_into_use_while_it_waited() {
        let dir = tempfile::tempdir().unwrap();
        let idle = Arc::new(AtomicBool::new(true));
        let services = Services::default().with({
            let idle = Arc::clone(&idle);
            |s| s.ops.model_target_idle = Arc::new(move |_| idle.load(Ordering::SeqCst))
        });
        let core = core_with(dir.path(), Arc::default(), services);

        let held = core.speech_servers().settings_guard();
        let apply = apply_vad(&core, "");
        wait_until_asked(&core, &apply);
        idle.store(false, Ordering::SeqCst);
        drop(held);

        let result = apply.join().unwrap();
        assert!(matches!(result, Err(Error::Code(code)) if code == UiErrorCode::ModelTargetBusy.as_str()), "the apply goes on with a model in use");
        assert_eq!(vad_model(&core), json!(""));
    }
}
