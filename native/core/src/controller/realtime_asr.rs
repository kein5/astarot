//! Realtime recognition on speech.cpp (#288): its settings, endpoints, models, state, start and
//! stop, and the main switches where they run it (Linux always, Windows with the local engine).
//!
//! Port of the realtime parts of [`src-python/controller.py`] (`_initRealtimeASR` to
//! `_startRealtime`). The session, its transport and the delivery of captions are in
//! `astarot_transcription::realtime`. Captions go to the UI as `/run/realtime_caption` and to the
//! VR large log; finals go through the message pipeline (`REALTIME_MIC`, `REALTIME_SPEAKER`).
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

use super::audio_devices::Source;
use super::credentials::{
    REALTIME_ASR_SECRET, apply_speech_remote_key, has_saved_speech_secret,
    read_speech_remote_key, speech_secret_status,
};
use super::messages::{MicLineCheck, REALTIME_MIC, REALTIME_SPEAKER, Snapshot};
use super::microphone::Ticket;
use super::routes::{Builder, OPEN};
use super::transcription::{direction, flags, index};
use super::{Core, PreviewMemoryRefusal, error, ok};
use crate::errors::{ErrorReply, Family, UiErrorCode};
use crate::protocol::Reply;
use crate::protocol::input::{
    FromRequest, ModelsSource, RealtimeGeneration, RealtimeSettingsChange, RealtimeSource, RealtimeStart, TranscriptionOn,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use astarot_audio_routing::app_capture::SpeakerApp;
use astarot_audio_routing::graph::{Endpoint, SourceId};
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::selection::{self, Saved};
use astarot_audio_routing::snapshot::LOOPBACK_SUFFIX;
use astarot_transcription::capture::{CaptureError, CapturePlatform, Code as CaptureCode};
use astarot_speech_server::settings::Settings as ServerSettings;
use astarot_speech_server::{Code as SpeechCode, Profile};
use astarot_transcription::realtime::{Admission, AuthKey, Code, Delivery, Options, Session};
use astarot_transcription::realtime::delivery::{Display, FinalTranscript, Current};
use astarot_transcription::server_vad::{self, ServerVad, Unusable};
use astarot_transcription::speechcpp;
use astarot_transcription::vad::Vad;
use astarot_translation::http::Cancel;
use crate::config::{Platform, Setting, SettingValue, TabSlots, keys};
use crate::languages::{PresetLanguage, preset_language};
use crate::voice_settings::{InputLanguage, RealtimeAsrSettings, RealtimeInput, RealtimeServer};

/// How long a microphone's utterance must sound as loud as the microphone threshold to be sent
/// (#1516): the energy listener's `phrase_threshold`, 0.3 s.
const QUIET_SOUND_MS: u32 = 300;

const SETTINGS_KEY: Setting<RealtimeAsrSettings> = keys::REALTIME_ASR_SETTINGS;
/// A started server enforces its own start timeout; this only bounds a switch's wait.
const ASR_SERVER_WAIT: Duration = Duration::from_secs(120 + 5);
/// How long the switch's stop waits for the caption worker to be seen gone before it answers that
/// it could not confirm it. What it stops is already told to stop, and no lock is held meanwhile.
const CONFIRM_STOP: Duration = Duration::from_millis(500);
const ASR_START_FAILURES: [SpeechCode; 8] = [SpeechCode::SpeechServerOutOfMemory, SpeechCode::SpeechServerStartTimeout,
    SpeechCode::SpeechServerVulkanMissing, SpeechCode::SpeechServerDeviceFailed, SpeechCode::SpeechBundleMissingOrInvalid,
    // #517 and #2006: the three codes of a model file speech.cpp refused, each with its own words.
    SpeechCode::SpeechServerModelUnreadable, SpeechCode::SpeechServerModelTooNew, SpeechCode::SpeechServerModelUnsupported];

/// How long realtime recognition waits ([`super::TranscriptionPorts::realtime_limits`]). The app keeps
/// [`RealtimeLimits::default`], Python's values; tests shorten them (decision 81 in
/// `docs/records/core-integration.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RealtimeLimits {
    /// Each step of the model list request (`GET /v1/models`): connecting, writing and each
    /// read (5 s).
    pub models: Duration,
    /// How long a start waits for the previous session of its source to end, before it fails
    /// with `realtime_previous_owner_busy` (3 s).
    pub drain: Duration,
    /// The session's own ([`astarot_transcription::realtime::Limits`]).
    pub session: astarot_transcription::realtime::Limits,
}

impl Default for RealtimeLimits {
    fn default() -> RealtimeLimits {
        RealtimeLimits { models: Duration::from_secs(5), drain: Duration::from_secs(3), session: Default::default() }
    }
}

#[derive(Clone)]
struct Owner {
    preview_refusal: Arc<Mutex<Option<PreviewMemoryRefusal>>>,
    starter: Starter,
    bundled: Option<AsrSelection>,
    plan: Option<caption_plan::Shared>,
    id: u64,
    session: Session,
    delivery: Delivery,
    /// The device the session records, by the name the device list shows it with (#1314, M-6):
    /// the inputs and outputs panel says which microphone and which output the captions use.
    device: String,
    /// Include the server and node incarnation when following a speaker change.
    endpoint: Endpoint,
    /// Target application when capturing a single app instead of a speaker device.
    app: Option<SpeakerApp>,
    /// What the session listens for, while it follows its language preset.
    preset: Option<FollowedPreset>,
}

fn app_endpoint(app: &SpeakerApp) -> Endpoint {
    Endpoint {
        cookie: 0,
        serial: 0,
        name: format!("app:{}", app.executable),
        media_class: "App/Audio".into(),
    }
}

/// The language a session listens for while its input follows its language preset, and what is
/// needed to tell whether the preset now asks its model for another.
#[derive(Clone)]
struct FollowedPreset {
    heard: PresetLanguage,
    listed: Vec<String>,
    detects: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct AsrSelection {
    fallback: bool,
    profile: Profile,
    model: String,
}

/// A session as it was looked at: which one, and what it records.
struct Observed {
    owner: u64,
    endpoint: Endpoint,
}

struct Prepared {
    starter: Starter,
    resume: Option<Resume>,
    options: Options,
    auth_key: Option<AuthKey>,
    bundled: Option<AsrSelection>,
    preset: Option<FollowedPreset>,
    /// What the session records that this one takes over from in another language.
    recorded: Option<Endpoint>,
}

struct State {
    grant: permission::Decision,
    manual_mic_start: bool,
    settings: RealtimeAsrSettings,
    generation: [u64; 2],
    /// Ends the model list request of a start when its source's generation moves on
    /// ([`advance`]), so that a stop does not wait behind it (decision 81).
    cancels: [Cancel; 2],
    requested: [bool; 2],
    owners: [Option<Owner>; 2],
    /// The old microphone owner until a Talk AI return commits or is cancelled.
    talk_owner: Option<u64>,
    /// The bundled server each source's session uses, and its run, with the source's
    /// generation: Mic input's, or Listening's own (#1242).
    server_runs: [Option<(u64, Profile, u64)>; 2],
    /// OFF can cancel preparation before the settings lock yields a profile. Only
    /// report the model's loading stage once the switch knows its server (#1393).
    awaiting: [Option<(u64, Option<Profile>)>; 2],
    errors: [Option<String>; 2],
    closed: bool,
    /// Stopped while Settings is open (`_realtime_settings_paused`).
    paused: [bool; 2],
    /// Not to resume when Settings closes (`_realtime_resume_refused`).
    refused: [[bool; 2]; 2],
}

/// The bundled recognition servers, each switch's own (#1242): Mic input's, which also serves
/// Listening while Listening has no model of its own, and Listening's.
const ASR_SERVERS: [Profile; 2] = [Profile::Asr, Profile::AsrListening];

/// A recognition server's place in [`ASR_SERVERS`].
fn server_slot(profile: Profile) -> usize {
    usize::from(profile == Profile::AsrListening)
}

/// Who holds a run of a bundled ASR server that the core started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AsrHold {
    /// A switch, or a recording's VAD, started the run or took it over: it stops once no source
    /// uses it ([`Core::release_asr_server`]).
    Switch(u64),
    /// The launch started the run before any switch (#1154, "B" of the model decided on
    /// 2026-11-28): it stays until the first switch that uses it takes it over.
    Launch(u64),
}

/// The bundled ASR servers the launch starts before any switch (#1154): the server each source
/// would start if its switch were turned on now, Mic input's first. A source uses the bundled
/// server when the settings choose it and its switch runs realtime recognition (`realtime`) or
/// records with the VAD (`vad`, decision 84); `profiles` are the servers each source runs on.
fn launch_servers(bundled: bool, realtime: [bool; 2], vad: [bool; 2], profiles: [Profile; 2]) -> Vec<Profile> {
    let mut servers = Vec::new();
    for ((realtime, vad), profile) in realtime.into_iter().zip(vad).zip(profiles) {
        if bundled && (realtime || vad) && !servers.contains(&profile) {
            servers.push(profile);
        }
    }
    servers
}

#[derive(Default)]
struct Toggle {
    #[cfg(test)]
    before_notice: Option<Box<dyn FnOnce() + Send>>,
    shown: [bool; 2],
    /// An OFF notice waiting for the worker slot. A new generation supersedes it.
    deferred_reason: [Option<(u64, String)>; 2],
    /// A session that starts again on the Device page's new choice (#1510): the switch shows on
    /// until the new one has started or failed, so the end of the old one changes nothing. The
    /// restart lifts it under the same lock as it tells the switch its outcome.
    restarting: [bool; 2],
    /// Each bundled ASR server's run the core started, and who holds it ([`ASR_SERVERS`]).
    asr_owned: [Option<AsrHold>; 2],
    starting: usize,
    /// Recorders whose VAD may use each bundled server ([`VadUser`]): it is not stopped while
    /// one lives (decision 84).
    vad_users: [usize; 2],
}

/// A recorder's hold on the bundled ASR server of its source for its VAD (decision 84). Counted
/// while the recorder's VAD lives; the last one gone lets [`Core::release_asr_server`] stop a
/// server a switch or a VAD started.
struct VadUser(std::sync::Weak<Core>, Profile);

impl VadUser {
    fn new(core: &Arc<Core>, profile: Profile) -> VadUser {
        core.realtime().toggle().vad_users[server_slot(profile)] += 1;
        VadUser(Arc::downgrade(core), profile)
    }
}

impl Drop for VadUser {
    fn drop(&mut self) {
        let Some(core) = self.0.upgrade() else { return };
        {
            let mut toggle = core.realtime().toggle();
            let users = &mut toggle.vad_users[server_slot(self.1)];
            *users = users.saturating_sub(1);
        }
        // A recorder may go while its owner holds other locks: the release runs on its own.
        let _ = std::thread::Builder::new().name("astarot-vad-release".into()).spawn(move || core.release_asr_server());
    }
}

mod caption_plan;
mod permission;
mod own_voice;
pub use own_voice::VoiceEnrollment;
pub use permission::CaptionPermission;
use caption_plan::Resume;

pub(crate) struct Realtime {
    private: Mutex<Option<Arc<own_voice::Private>>>,
    voice_edit: Mutex<()>,
    state: Mutex<State>,
    settings_lock: Mutex<()>,
    toggle: Mutex<Toggle>,
    owners: AtomicU64,
    /// One look at a change of the Device page's choice at a time, for each source (#1510).
    following: [Mutex<()>; 2],
    /// Held by a start from before it places its session until its switch and its answer have told
    /// the outcome. A restart waits for that: a session it lets go before then would be told as a
    /// start that failed.
    settling: [Mutex<()>; 2],
    #[cfg(test)]
    before_outcome: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Realtime {
    pub(crate) fn new(config: &crate::config::Config) -> Realtime {
        own_voice::cleanup(config.environment());
        let settings = config.read(SETTINGS_KEY);
        Realtime {
            private: Mutex::new(Some(Arc::default())),
            voice_edit: Mutex::new(()),
            state: Mutex::new(State {
                grant: permission::load(config.environment()),
                manual_mic_start: false,
                settings,
                generation: [0; 2],
                cancels: Default::default(),
                requested: [false; 2],
                owners: [None, None],
                talk_owner: None,
                server_runs: [None; 2],
                awaiting: [None; 2],
                errors: [None, None],
                closed: false,
                paused: [false; 2],
                refused: [[false; 2]; 2],
            }),
            settings_lock: Mutex::new(()),
            toggle: Mutex::new(Toggle::default()),
            owners: AtomicU64::new(0),
            following: Default::default(),
            settling: Default::default(),
            #[cfg(test)]
            before_outcome: Default::default(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn toggle(&self) -> std::sync::MutexGuard<'_, Toggle> {
        self.toggle.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn settling(&self, source: Source) -> std::sync::MutexGuard<'_, ()> {
        self.settling[index(source)].lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    fn before_outcome(&self) {
        let hook = self.before_outcome.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
    }
}

/// Moves a source's generation on: a start of an older one is stale, and its model list
/// request ends.
fn advance(state: &mut State, i: usize) -> u64 {
    if i == index(Source::Mic) {
        state.talk_owner = None;
    }
    next_generation(state, i)
}

// A returning session needs a new delivery generation too, but its old owner
// must remain cancellable until registration and launch have finished.
fn next_generation(state: &mut State, i: usize) -> u64 {
    state.awaiting[i] = None;
    state.generation[i] += 1;
    std::mem::take(&mut state.cancels[i]).cancel();
    state.generation[i]
}

fn refused(status: u16, code: &str) -> Reply {
    Reply::status(status, json!({ "error_code": code }))
}

/// The pipeline spec of a source.
fn spec(source: Source) -> &'static super::messages::Spec {
    match source {
        Source::Mic => &REALTIME_MIC,
        Source::Speaker => &REALTIME_SPEAKER,
    }
}

/// The input of `source` in the realtime settings.
fn input(settings: &RealtimeAsrSettings, source: Source) -> &RealtimeInput {
    match source {
        Source::Mic => &settings.mic,
        Source::Speaker => &settings.speaker,
    }
}

/// `realtime_endpoint`: the pinned endpoint, `Ok(None)` to resolve the system default.
pub(crate) fn pinned_endpoint(input: &RealtimeInput) -> Result<Option<Endpoint>, &'static str> {
    match &input.endpoint {
        Some(endpoint) => Ok(Some(endpoint.clone())),
        None if input.follow_default => Ok(None),
        None => Err(UiErrorCode::RealtimeEndpointRequired.as_str()),
    }
}

/// Match the PipeWire node lifetime or native WASAPI microphone ID. Only legacy lists
/// without native identities use a unique label (#1510).
pub(super) fn endpoint_of_device(listed: &[(Endpoint, String)], device: &Device) -> Option<Endpoint> {
    if let Some(node) = device.node_name.as_deref().filter(|node| !node.is_empty()) {
        let mut matches = listed.iter().filter(|(endpoint, _)| endpoint.name == node);
        let (found, None) = (matches.next()?, matches.next()) else { return None };
        if device.is_loopback == Some(true) || device.endpoint_id.is_some() {
            let wanted = astarot_audio_routing::graph::node_endpoint(device)?;
            return (found.0 == wanted).then_some(wanted);
        }
        return Some(found.0.clone());
    }
    if device.is_loopback == Some(false) && let Some(id) = &device.endpoint_id {
        let exact = astarot_audio_routing::naming::microphone_identity(id, &device.name);
        if listed.iter().any(|(e, _)| astarot_audio_routing::naming::device_host(&e.name)
            .is_some_and(|host| host.starts_with("Windows WASAPI:"))) {
            return listed.iter().find(|(e, _)| e.name == exact).map(|(e, _)| e.clone());
        }
    }
    let label = device.name.strip_suffix(LOOPBACK_SUFFIX).unwrap_or(&device.name);
    let mut named = listed.iter().filter(|(_, listed)| listed == label);
    match (named.next(), named.next()) {
        (Some((endpoint, _)), None) => Some(endpoint.clone()),
        _ => None,
    }
}

/// What starts a session.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Starter {
    /// A main switch (`_enableRealtimeToggle`): it may start the bundled server, and takes that
    /// server's one model whatever model is saved.
    Switch,
    /// The settings page's start (`startRealtimeASR`): it needs a saved model the server lists,
    /// and a bundled server that already runs.
    Page,
}

impl Core {
    fn realtime(&self) -> &Realtime {
        &self.transcription().realtime
    }

    /// Resolve both inputs from their original paths before deciding whether they share
    /// a server. Listening inherits the saved primary, never the microphone's fallback.
    pub(crate) fn recognition_servers(&self) -> ServerSettings {
        self.resolve_recognition(self.config().read(keys::SPEECH_SERVER_SETTINGS))
    }

    fn resolve_recognition(&self, mut servers: ServerSettings) -> ServerSettings {
        let realtime = self.config().read(SETTINGS_KEY);
        if !realtime.bundled() || (realtime.mic.fallback_model.is_none() && realtime.speaker.fallback_model.is_none()) {
            return servers;
        }
        let row = servers.profile(Profile::Asr);
        let mic = self.recognition_path(Source::Mic, &realtime.mic, &row.model);
        let speaker = self.recognition_path(Source::Speaker, &realtime.speaker, row.listening_model());
        *servers.file_mut(Profile::Asr, "model").unwrap() = mic;
        *servers.file_mut(Profile::Asr, "listening_model").unwrap() = speaker;
        servers
    }

    fn recognition_path(&self, source: Source, input: &RealtimeInput, primary: &str) -> String {
        let Some(id) = &input.fallback_model else { return primary.into() };
        let downloads = &self.ops().downloads;
        let path = |entry: &astarot_ops::downloads::catalog::Model| {
            let file = entry.artifacts.iter().find(|a| a.role == "model")?;
            Some(downloads.destination(entry).join(&file.filename))
        };
        let mut models = downloads.entries().iter().filter(|m| m.target == "asr");
        let original = super::speech::expand_model_path(primary);
        let Some(first) = models.clone().find(|m| path(m).as_ref() == Some(&original)) else { return primary.into() };
        let Some(other) = models.find(|m| m.id == *id) else { return primary.into() };
        let preset = matches!(input.language, InputLanguage::Preset).then(|| self.preset_languages(source));
        let accepts = |id: &str| {
            let languages = astarot_ops::downloads::speechcpp::recognition_languages(id)?;
            let detects = languages.len() > 1;
            Some(match &input.language {
                InputLanguage::Preset => preset_language(preset.as_ref()?, languages, detects).is_some(),
                InputLanguage::Chosen(code) if code == "auto" => detects,
                InputLanguage::Chosen(code) => languages.contains(code),
            })
        };
        if accepts(&first.id) == Some(false) && accepts(&other.id) == Some(true)
            && let Some(file) = path(other)
        {
            return file.to_string_lossy().into_owned();
        }
        primary.into()
    }

    /// The file a live session actually opened. A later settings edit cannot relabel it.
    pub fn active_recognition_model(&self, source: Source) -> Option<(String, bool)> {
        let state = self.realtime().state();
        if !Self::realtime_active(&state, source) { return None; }
        let choice = state.owners[index(source)].as_ref()?.bundled.as_ref()?;
        Some((choice.model.clone(), choice.fallback))
    }

    pub(crate) fn recognition_profile(&self, source: Source) -> Profile {
        self.asr_selection(source).profile
    }

    /// Why the recorder's VAD cannot be turned on, or `None` (decision 13). Silero VAD runs on
    /// the speech.cpp server of realtime recognition: the bundled one needs its recognition
    /// model and its VAD model set; an external one, an address on this computer. Whether the
    /// server runs is known only when a recording starts. A VAD engine of the services (tests)
    /// is always there.
    pub(crate) fn vad_unavailable_reason(&self) -> Option<&'static str> {
        if self.services().transcription.vad.is_some() {
            return None;
        }
        let settings = self.vad_server_settings();
        if settings.bundled() {
            let servers = self.config().read(keys::SPEECH_SERVER_SETTINGS);
            let asr = servers.profile(Profile::Asr);
            return if asr.model.trim().is_empty() {
                Some(UiErrorCode::RealtimeAsrModelMissing.as_str())
            } else if asr.vad_model.trim().is_empty() {
                Some(UiErrorCode::RealtimeVadModelMissing.as_str())
            } else {
                None
            };
        }
        match speechcpp::local_url(&settings.base_url) {
            Some(_) => None,
            None => Some(UiErrorCode::RealtimeBaseUrlInvalid.as_str()),
        }
    }

    /// Decision 88: whether an external server of the settings answers a connection, checked
    /// when a VAD switch is turned on (within a second). `None` when it does, or when the
    /// server is the bundled one (started or told when a recording starts) or the services' VAD.
    pub(crate) fn vad_server_unreachable(&self) -> Option<&'static str> {
        if self.services().transcription.vad.is_some() {
            return None;
        }
        let settings = self.vad_server_settings();
        if settings.bundled() {
            return None;
        }
        let reachable = speechcpp::probe(&settings.base_url, Duration::from_secs(1));
        (!reachable).then_some(UiErrorCode::RealtimeModelsUnavailable.as_str())
    }

    /// `/get/data/vad_available`.
    pub(crate) fn vad_available(&self) -> bool {
        self.vad_unavailable_reason().is_none()
    }

    /// Tells the UI when a save changed whether the VAD can be turned on: the UI reads it at
    /// start-up, and the realtime settings, the servers' settings and an applied download can
    /// change it later.
    pub(crate) fn vad_available_since(&self, before: bool) {
        let now = self.vad_available();
        if now != before {
            self.run(200, "/get/data/vad_available", json!(now));
        }
    }

    /// The VAD a source's recorder cuts with while its switch is on: the services' engine, else
    /// Silero VAD on the speech.cpp server ([`astarot_transcription::server_vad`]). A server that is
    /// not set up, or one the recording cannot use, is told (`/run/vad_unavailable`), and the
    /// energy listener cuts.
    pub(crate) fn recorder_vad(self: &Arc<Self>, source: Source) -> Option<Vad> {
        if let Some(vad) = self.services().transcription.vad.clone() {
            return Some(vad);
        }
        if let Some(reason) = self.vad_unavailable_reason() {
            self.vad_unavailable(source, reason);
            return None;
        }
        let weak = Arc::downgrade(self);
        let profile = self.recognition_profile(source);
        let user = VadUser::new(self, profile);
        let resolve: server_vad::ResolveAuth = Arc::new({
            let weak = weak.clone();
            move || {
                let _holds = &user;
                let core = weak.upgrade().ok_or(Unusable::Code(UiErrorCode::RealtimeSessionFailed))?;
                core.vad_server_url_and_auth(profile).map_err(|code| Unusable::from_code(&code))
            }
        });
        let report: server_vad::Report = Arc::new(move |why: &Unusable| {
            if let Some(core) = weak.upgrade() {
                core.vad_unavailable(source, why.code());
            }
        });
        Some(Vad(Arc::new(ServerVad::new_with_auth(resolve, report, server_vad::PYTHON))))
    }

    /// The speech.cpp server the recorder's VAD uses: the bundled one of its source (`profile`,
    /// #1242), which a recording starts and waits for (decision 84; always since #1396), or the
    /// external one of the settings (with optional Bearer key, ADR-030). Never sends a key to a
    /// bundled server. Called where the VAD opens its session, not on the recording's thread.
    fn vad_server_url_and_auth(&self, profile: Profile) -> Result<(String, Option<String>), String> {
        let settings = self.vad_server_settings();
        let (base, auth_key) = if settings.bundled() {
            let row = self.speech_servers().state()[profile.name()].clone();
            let ready = row["state"] == "ready";
            if ready {
                self.take_launch_server(profile, row["generation"].as_u64().unwrap_or(0));
            }
            if !ready && let Some(code) = self.ensure_asr_server(profile, &|| !self.realtime().state().closed, self.speech_servers().settings_guard()) {
                return Err(code);
            }
            let url = self.speech_servers().hub().binding(profile).map_err(|_| UiErrorCode::SpeechServerNotReady.to_string())?;
            (url, None)
        } else {
            (settings.base_url, read_speech_remote_key(self.config(), REALTIME_ASR_SECRET))
        };
        let url = speechcpp::local_url(&base).ok_or_else(|| UiErrorCode::RealtimeBaseUrlInvalid.to_string())?;
        Ok((url, auth_key))
    }

    /// The realtime settings as saved. Read from the settings, not the realtime state, so that a
    /// recorder's lock is never held while the realtime lock is taken.
    fn vad_server_settings(&self) -> RealtimeAsrSettings {
        self.config().read(SETTINGS_KEY)
    }

    fn vad_unavailable(&self, source: Source, reason: &str) {
        self.step(&format!("{}: the VAD cannot use the speech.cpp server ({reason}); phrases are cut by volume", source.as_str()));
        let error = ErrorReply::new(UiErrorCode::VadUnavailable, json!({ "source": source.as_str() })).details(json!({ "reason": reason }));
        self.notify_error(super::run_endpoint("vad_unavailable"), error);
    }

    /// `_realtimeLanguage`: the language name of a speech.cpp code (Google's column first).
    fn realtime_language(code: &str) -> Option<String> {
        for engine in ["Google", "Whisper"] {
            for (name, countries) in crate::languages::transcription() {
                let found = countries.as_object().into_iter().flat_map(|c| c.values()).any(|row| {
                    row[engine].as_str().is_some_and(|value| value.eq_ignore_ascii_case(code))
                });
                if found {
                    return Some(name.clone());
                }
            }
        }
        None
    }

    /// Language to prepare for microphone speech. Auto detection uses the tab's language
    /// until the recognizer reports the language of a final.
    pub(super) fn mic_speech_language(&self, fallback: Option<&str>) -> Option<String> {
        match self.config().read(SETTINGS_KEY).mic.language {
            InputLanguage::Chosen(code) if code != "auto" => Self::realtime_language(&code),
            InputLanguage::Chosen(_) | InputLanguage::Preset => fallback.map(str::to_owned),
        }
    }

    /// The languages of the preset that a source is translated by: what it listens for while its
    /// input follows the preset.
    pub fn preset_languages(&self, source: Source) -> TabSlots {
        self.heard_languages(spec(source).source())
    }

    /// The languages of a preset, or the preset in use, may have changed: a running session that
    /// follows its preset starts again in the language it has now, as it does on another device
    /// ([`Self::device_choice_changed`]). The recorder of the cloud engines reads them for each
    /// phrase.
    pub(crate) fn preset_languages_changed(&self) {
        for source in [Source::Mic, Source::Speaker] {
            let Some(core) = self.transcription().core().filter(|_| self.preset_moved(source).is_some()) else { continue };
            // The caller may hold a lock of the settings, and a start asks the server.
            if std::thread::Builder::new().name("astarot-realtime-language".into()).spawn(move || core.follow_preset_language(source)).is_err() {
                self.step("[asr] could not start the language change worker");
            }
        }
    }

    /// The running session, if it listens for another language than its preset asks of its model.
    fn preset_moved(&self, source: Source) -> Option<Observed> {
        let (running, preset, bundled) = {
            let state = self.realtime().state();
            let owner = state.owners[index(source)].as_ref().filter(|_| !state.closed && Self::realtime_active(&state, source))?;
            (Observed { owner: owner.id, endpoint: owner.endpoint.clone() }, owner.preset.clone()?, owner.bundled.clone())
        };
        if bundled.is_some_and(|choice| choice.model != self.asr_selection(source).model) {
            return Some(running);
        }
        (preset_language(&self.preset_languages(source), &preset.listed, preset.detects).as_ref() != Some(&preset.heard)).then_some(running)
    }

    fn follow_preset_language(self: &Arc<Self>, source: Source) {
        let _one = self.realtime().following[index(source)].lock().unwrap_or_else(|e| e.into_inner());
        let Some(running) = self.preset_moved(source) else { return };
        // Talk AI holds the microphone: the session it left running stays as it is.
        let Ok(microphone) = self.microphone.recognition(source) else { return };
        self.restart_realtime(source, Some(running), &microphone);
    }

    /// `_realtimeFallbackLanguage`: the language the settings have for this side.
    fn realtime_fallback_language(&self, source: Source) -> Option<String> {
        self.preset_languages(source).first().map(|first| first.language.clone())
    }

    /// Keep admission feedback local to the current microphone run, including while
    /// the ordinary recognizer continues after its optional preview was refused.
    pub fn mic_preview_refusal(&self) -> Option<PreviewMemoryRefusal> {
        let state = self.realtime().state();
        if !Self::realtime_active(&state, Source::Mic) { return None; }
        let owner = state.owners[index(Source::Mic)].as_ref()?;
        *owner.preview_refusal.lock().unwrap()
    }

    fn realtime_active(state: &State, source: Source) -> bool {
        let i = index(source);
        let owner_state = state.owners[i].as_ref().map_or("idle", |owner| owner.session.state());
        state.requested[i] && !matches!(owner_state, "closed" | "failed" | "stopping")
    }

    pub(crate) fn realtime_requested(&self, source: Source) -> bool {
        self.realtime_session_on(source)
    }

    /// Whether a source's realtime session counts as its switch on for the memories (#1971): asked
    /// for, starting or running, and not ended, failed or stopping, as the switch shows it.
    pub(crate) fn realtime_session_on(&self, source: Source) -> bool {
        Self::realtime_active(&self.realtime().state(), source)
    }

    /// The bundled server a source's realtime session listens through, while one is on and its
    /// start found the server: the one the settings named then, as a save since does not move it
    /// (the resource budget, #1971).
    pub(crate) fn realtime_server(&self, source: Source) -> Option<Profile> {
        let state = self.realtime().state();
        let i = index(source);
        let (generation, profile, _) = state.server_runs[i]?;
        (Self::realtime_active(&state, source) && generation == state.generation[i]).then_some(profile)
    }

    /// Whether a source listens, or waits for Settings to close to listen again: proxy
    /// conversation keeps its session meanwhile (#1563).
    pub(crate) fn realtime_listening(&self, source: Source) -> bool {
        let state = self.realtime().state();
        Self::realtime_active(&state, source) || state.paused[index(source)]
    }

    /// The endpoint a source's realtime recognition records, by name, as a start finds it
    /// (`capture_endpoint`): the Device page's choice while it follows it (#1510), else the pinned
    /// one or the system's default. `None` while it is not requested.
    pub(crate) fn realtime_endpoint(&self, source: Source) -> Option<String> {
        let settings = {
            let state = self.realtime().state();
            if !Self::realtime_active(&state, source) {
                return None;
            }
            input(&state.settings, source).clone()
        };
        let platform = (self.services().transcription.capture)(self.config().environment());
        self.capture_endpoint(&settings, source, platform.as_ref()).ok().map(|endpoint| endpoint.name)
    }

    /// Whether a recognition card should wait before offering a model change.
    /// The apply handler still checks the target under the settings lock.
    pub fn recognition_models_busy(&self) -> bool {
        self.realtime_uses_bundled_server() || ASR_SERVERS.iter().any(|&profile| self.speech_servers().is_running(profile))
    }

    /// Clearing Listening's override changes only its own setting.
    pub fn listening_model_busy(&self) -> bool {
        let listening = {
            let state = self.realtime().state();
            state.settings.bundled() && Self::realtime_active(&state, Source::Speaker)
        };
        listening || self.speech_servers().is_running(Profile::AsrListening)
    }

    /// Whether a source listens on the bundled server (a download may not replace its model).
    pub(crate) fn realtime_uses_bundled_server(&self) -> bool {
        let state = self.realtime().state();
        state.settings.bundled() && [Source::Mic, Source::Speaker].into_iter().any(|source| Self::realtime_active(&state, source))
    }

    /// `_invalidateRealtimeLocked`.
    fn invalidate_locked(&self, state: &mut State, source: Source) {
        let i = index(source);
        advance(state, i);
        state.requested[i] = false;
        state.server_runs[i] = None;
        if source == Source::Mic {
            self.cancel_mic_voice();
        }
        if let Some(owner) = &state.owners[i] {
            if let Some(plan) = &owner.plan {
                plan.lock().unwrap_or_else(|e| e.into_inner()).end(&owner.delivery);
            } else {
                owner.delivery.request_stop();
            }
        }
    }

    /// `getRealtimeASRState`.
    pub(crate) fn realtime_state(&self) -> Value {
        let mut result = serde_json::Map::new();
        let mut awaiting = Vec::new();
        let state = self.realtime().state();
        for source in [Source::Mic, Source::Speaker] {
            let i = index(source);
            let mut health = match &state.owners[i] {
                Some(owner) => {
                    let mut health = owner.session.health();
                    health["device"] = json!(owner.device);
                    if let Some(app) = &owner.app {
                        health["target_app"] = json!(app.display_label());
                        health["waiting_for_app"] = json!(owner.session.waiting_for_app());
                    }
                    health
                }
                None => json!({ "source": source.as_str(), "state": "idle", "namespace": null, "error_code": null, "device": null }),
            };
            let terminal = matches!(health["state"].as_str(), Some("closed" | "failed" | "stopping"));
            health["generation"] = json!(state.generation[i]);
            health["requested"] = json!(state.requested[i] && !terminal);
            let error = state.errors[i].clone().map(Value::String).unwrap_or_else(|| health["error_code"].clone());
            health["error_code"] = error;
            // A switch that waits for its server, until its session takes over (#1393).
            health["server_stage"] = Value::Null;
            if let Some((_, Some(profile))) = state.awaiting[i].filter(|(generation, _)| state.owners[i].is_none() && *generation == state.generation[i]) {
                awaiting.push((source, profile));
            }
            result.insert(source.as_str().into(), health);
        }
        drop(state);
        // Read without the state's lock: the servers have their own.
        for (source, profile) in awaiting {
            result[source.as_str()]["server_stage"] = json!(self.speech_servers().wait_stage(&[profile]));
        }
        Value::Object(result)
    }

    pub(crate) fn stamp_realtime_disable(&self, source: Source) {
        let i = index(source);
        let mut state = self.realtime().state();
        // A second Listening press can arrive before the queued start registers
        // its server wait, or during preflight with an external server.
        if (source == Source::Speaker && state.owners[i].is_none())
            || (source == Source::Mic && state.talk_owner.is_some())
            || state.awaiting[i].is_some_and(|(generation, _)| generation == state.generation[i])
        {
            self.invalidate_locked(&mut state, source);
        }
    }

    pub(crate) fn realtime_generation(&self, source: Source) -> u64 {
        self.realtime().state().generation[index(source)]
    }

    pub(crate) fn publish_mic_resume_reply(&self, result: &Value, send: &dyn Fn(&Value)) {
        // Settings can start or lose its session between a resume's handler
        // and its reply (RO-27). Serialize the reply with the switch notices.
        if self.realtime_toggles(Source::Mic) {
            let toggle = self.realtime().toggle();
            send(&json!(toggle.shown[index(Source::Mic)]));
        } else {
            send(result);
        }
    }

    /// Stamps a request before it waits in the queue, so that a fast stop also cancels its
    /// preparation ([`mainloop.py`]).
    ///
    /// [`mainloop.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/mainloop.py
    pub(crate) fn stamp_realtime(&self, endpoint: &str, data: &mut Value) {
        let source = match endpoint {
            "/set/disable/transcription_send" | "/set/disable/transcription_receive" => {
                // Cancel the wait at receipt. The queued handler still performs the stop
                // in order with other requests for this switch.
                let source = if endpoint.ends_with("_send") { Source::Mic } else { Source::Speaker };
                self.stamp_realtime_disable(source);
                return;
            }
            "/set/enable/transcription_send" => Some(Source::Mic),
            "/set/enable/transcription_receive" => Some(Source::Speaker),
            "/run/start_realtime_asr" => {
                if !data.is_object() {
                    return;
                }
                let source = Option::<RealtimeSource>::from_request(data);
                let generation = source.map(|RealtimeSource(s)| self.realtime_generation(s));
                data["_realtime_generation"] = json!(generation);
                return;
            }
            _ => None,
        };
        let Some(source) = source else { return };
        if !data.is_object() {
            *data = json!({});
        }
        data["_realtime_generation"] = json!(self.realtime_generation(source));
    }

    fn get_realtime_settings(&self) -> Reply {
        ok(self.realtime().state().settings.to_stored())
    }

    /// `setRealtimeASRSettings`: a change of the settings ([`RealtimeSettingsChange`]), made of
    /// the settings as they are under the lock every change of them takes, so a field it leaves
    /// out keeps what another change saved meanwhile (AR-07).
    pub(crate) fn set_realtime_settings(self: &Arc<Self>, change: Option<RealtimeSettingsChange>) -> Reply {
        let Some(change) = change else {
            return refused(400, UiErrorCode::RealtimeSettingsInvalid.as_str());
        };
        let vad = self.vad_available();
        {
            let _settings = self.realtime().settings_lock.lock().unwrap_or_else(|e| e.into_inner());
            let saved = self.realtime().state().settings.to_stored();
            let Some(settings) = change.settings(&saved) else {
                return refused(400, UiErrorCode::RealtimeSettingsInvalid.as_str());
            };
            let settings = RealtimeAsrSettings::from_stored(&settings);
            let old_url = self.realtime().state().settings.base_url.clone();
            if settings.base_url != old_url && has_saved_speech_secret(self.config(), REALTIME_ASR_SECRET) {
                return error(UiErrorCode::CredentialReentryRequired, saved);
            }
            if !self.expire_caption_permission(&settings) {
                return refused(409, UiErrorCode::RealtimeSettingsInvalid.as_str());
            }
            {
                let mut state = self.realtime().state();
                let old = &state.settings;
                // The silence and the threshold are sent when a session starts, so a change starts
                // both again.
                let shared = settings.server != old.server
                    || settings.base_url != old.base_url
                    || settings.model != old.model
                    || settings.vocabulary != old.vocabulary
                    || settings.silence_duration_ms != old.silence_duration_ms
                    || settings.vad_threshold_percent != old.vad_threshold_percent;
                let changed = [Source::Mic, Source::Speaker].map(|source| (source, shared || input(&settings, source) != input(old, source)));
                for (source, changed) in changed {
                    if changed {
                        self.invalidate_locked(&mut state, source);
                    }
                }
                state.settings = settings.clone();
            }
            let _ = self.config().write(SETTINGS_KEY, settings);
        }
        self.vad_available_since(vad);
        for source in [Source::Mic, Source::Speaker] {
            self.publish_realtime_toggle(source, None);
        }
        self.get_realtime_settings()
    }

    /// Whether a speaker capture (realtime or recorder) is currently in per-application mode
    /// and waiting for its target application to launch or restart.
    pub fn speaker_app_waiting(&self) -> Option<SpeakerApp> {
        {
            let state = self.realtime().state();
            if Self::realtime_active(&state, Source::Speaker)
                && let Some(owner) = &state.owners[index(Source::Speaker)]
                && let Some(app) = &owner.app
                && owner.session.waiting_for_app()
            {
                return Some(app.clone());
            }
        }
        self.transcription().speaker_app_waiting()
    }

    /// Running applications currently producing audio, for per-app `core.speaker` selection.
    pub(crate) fn selectable_speaker_app_options(&self) -> Reply {
        let platform = (self.services().transcription.capture)(self.config().environment());
        match platform.audio_apps() {
            Ok(apps) => ok(json!(
                apps.into_iter()
                    .map(|app| json!({
                        "executable": app.executable,
                        "label": app.label,
                        "active_streams": app.active_streams,
                    }))
                    .collect::<Vec<_>>()
            )),
            Err(error) => refused(503, error.code()),
        }
    }

    /// `getRealtimeASREndpoints`.
    pub(crate) fn realtime_endpoints(&self, source: Option<RealtimeSource>) -> Reply {
        let Some(RealtimeSource(source)) = source else { return refused(400, UiErrorCode::RealtimeSourceInvalid.as_str()) };
        let platform = (self.services().transcription.capture)(self.config().environment());
        match platform.endpoints(source) {
            Ok(rows) => {
                let rows: Vec<Value> = rows
                    .iter()
                    .map(|(endpoint, label)| json!({ "endpoint": SourceId::from(endpoint).to_json(), "label": label }))
                    .collect();
                ok(json!({ "source": source.as_str(), "endpoints": rows, "error_code": null }))
            }
            Err(error) if error == CaptureCode::RealtimePlatformUnsupported => {
                ok(json!({ "source": source.as_str(), "endpoints": [], "error_code": UiErrorCode::RealtimePlatformUnsupported.as_str() }))
            }
            Err(_) => ok(json!({ "source": source.as_str(), "endpoints": [], "error_code": UiErrorCode::RealtimeGraphUnavailable.as_str() })),
        }
    }

    /// `getRealtimeASRModels`: the models of the server a source uses (`{"source": "speaker"}`,
    /// Mic input's without one), which is Listening's own bundled server while Listening has a
    /// model of its own (#1242).
    pub(crate) fn realtime_models(&self, source: Option<ModelsSource>) -> Reply {
        let Some(ModelsSource(source)) = source else { return refused(400, UiErrorCode::RealtimeSourceInvalid.as_str()) };
        let profile = self.recognition_profile(source);
        let (server, base_url) = {
            let state = self.realtime().state();
            (state.settings.server, state.settings.base_url.clone())
        };
        let mut result = json!({
            "server": server.as_str(),
            "configured_url": base_url,
            "base_url": base_url,
            "server_generation": null,
            "models": [],
            "error_code": null,
        });
        if server == RealtimeServer::Bundled {
            result["server_generation"] = self.speech_servers().state()[profile.name()]["generation"].clone();
            match self.speech_servers().hub().binding(profile) {
                Ok(url) => result["base_url"] = json!(url),
                Err(_) => {
                    result["base_url"] = Value::Null;
                    result["error_code"] = json!(UiErrorCode::SpeechServerNotReady.as_str());
                    return ok(result);
                }
            }
        }
        let base = result["base_url"].as_str().and_then(speechcpp::local_url);
        let auth_key = (server != RealtimeServer::Bundled)
            .then(|| read_speech_remote_key(self.config(), REALTIME_ASR_SECRET))
            .flatten();
        let wait = self.services().transcription.realtime_limits.models;
        let models = base.and_then(|base| {
            speechcpp::survey_with_auth(&self.services().translation.transport, &base, auth_key.as_deref(), wait, None).ok()
        });
        match models {
            Some((models, _)) => result["models"] = Value::Array(models.iter().map(speechcpp::Model::to_json).collect()),
            None => result["error_code"] = json!(UiErrorCode::RealtimeModelsUnavailable.as_str()),
        }
        ok(result)
    }

    /// `stopRealtimeASR`.
    pub(crate) fn stop_realtime(self: &Arc<Self>, source: Option<RealtimeSource>) -> Reply {
        let Some(RealtimeSource(source)) = source else { return refused(400, UiErrorCode::RealtimeSourceInvalid.as_str()) };
        self.invalidate_locked(&mut self.realtime().state(), source);
        self.publish_realtime_toggle(source, None);
        ok(self.realtime_state())
    }

    /// On platforms where the main switch controls a separate recorder,
    /// its OFF still supersedes an automatic return of the microphone.
    pub(crate) fn cancel_mic_return(&self) {
        let mut state = self.realtime().state();
        if state.talk_owner.is_some() {
            self.invalidate_locked(&mut state, Source::Mic);
        }
    }

    /// The recorder takes the source over (`stopRealtimeASR` from `_start*Locked`).
    pub(crate) fn stop_realtime_for_recorder(self: &Arc<Self>, source: Source) {
        self.invalidate_locked(&mut self.realtime().state(), source);
        self.publish_realtime_toggle(source, None);
    }

    /// `_drainRealtimeASR`: waits for the previous session of a source to end.
    pub(crate) fn drain_realtime(&self, source: Source) -> bool {
        let owner = self.realtime().state().owners[index(source)].clone();
        let Some(owner) = owner else { return true };
        let wait = self.services().transcription.realtime_limits.drain;
        let deadline = Instant::now() + wait;
        let session_done = owner.session.close(wait);
        let delivery_done = owner.delivery.close(deadline.saturating_duration_since(Instant::now()));
        if session_done && delivery_done {
            let mut state = self.realtime().state();
            if state.owners[index(source)].as_ref().is_some_and(|o| o.id == owner.id) {
                state.owners[index(source)] = None;
            }
            return true;
        }
        false
    }

    /// `_closeRealtimeASR`.
    pub(crate) fn close_realtime(&self) -> bool {
        {
            let mut state = self.realtime().state();
            state.closed = true;
            for source in [Source::Mic, Source::Speaker] {
                self.invalidate_locked(&mut state, source);
            }
        }
        if let Some(private) = self.realtime().private.lock().unwrap().take() { private.stop(); }
        let mic = self.drain_realtime(Source::Mic);
        let speaker = self.drain_realtime(Source::Speaker);
        mic && speaker
    }

    /// `_noteRealtimePause`.
    pub(crate) fn note_realtime_pause(&self, source: Source, paused: bool) {
        let mut state = self.realtime().state();
        state.paused[index(source)] = paused;
        state.refused[index(source)] = [false; 2];
    }

    /// `_refuseResumeAfterAsrStop`: Settings stopped the bundled server; closing Settings
    /// does not start it again.
    fn refuse_resume_after_asr_stop(&self, profile: Profile) {
        let mut state = self.realtime().state();
        if profile == Profile::Asr && state.settings.bundled() && state.talk_owner.is_some() {
            self.invalidate_locked(&mut state, Source::Mic);
        }
        for i in 0..state.paused.len() {
            state.refused[i][server_slot(profile)] |= state.paused[i];
        }
    }

    /// `_publishRealtimeToggle`: shows the realtime state on the main switch; `reason` says why
    /// a session stopped that nobody asked to stop.
    pub(crate) fn publish_realtime_toggle(&self, source: Source, reason: Option<(u64, String)>) {
        self.publish_realtime_toggle_shown(source, reason);
    }

    /// [`Self::publish_realtime_toggle`], answering what the switch shows once it is told, read
    /// under the same lock: a later change tells the switch again.
    fn publish_realtime_toggle_shown(&self, source: Source, reason: Option<(u64, String)>) -> bool {
        let toggles = self.realtime_toggles(source);
        let (told, shown) = {
            let mut toggle = self.realtime().toggle();
            // A restart tells the switch itself, once its new session has started or failed.
            let told = !toggle.restarting[index(source)] && self.tell_realtime_toggle(&mut toggle, toggles, source, reason);
            (told, toggle.shown[index(source)])
        };
        if told {
            self.release_asr_server();
        }
        shown
    }

    /// Shows the switch of `source` on or off as the state now is, if that changed since it was
    /// last shown, with `reason` for one that turned off. `toggles` is [`Self::realtime_toggles`],
    /// read before the lock. `false` when nothing was looked at: the switches are not shown and
    /// this one is not on.
    fn tell_realtime_toggle(&self, toggle: &mut Toggle, toggles: bool, source: Source, reason: Option<(u64, String)>) -> bool {
        let i = index(source);
        if !toggles && !toggle.shown[i] {
            return false;
        }
        #[cfg(test)]
        if let Some(hook) = toggle.before_notice.take() {
            hook();
        }
        let dir = direction(source);
        let (active, reason) = {
            let state = self.realtime().state();
            let generation = state.generation[i];
            let deferred = toggle.deferred_reason[i].take().filter(|(at, _)| *at == generation);
            // Manual OFF can advance state even while we hold toggle. Never
            // attribute a fresh or deferred failure to the generation we just read.
            let reason = reason.filter(|(at, _)| *at == generation).or(deferred);
            // Even a second stop on an empty worker slot can briefly hold its lock.
            // Keep the indication until exit is confirmed, without authorizing delivery.
            // The ended callback may no longer know why this generation stopped.
            if state.owners[i].as_ref().is_some_and(|owner| owner.session.caption_worker_stopping()) {
                if toggle.shown[i] {
                    toggle.deferred_reason[i] = reason;
                }
                return false;
            }
            (Self::realtime_active(&state, source), reason)
        };
        if active != toggle.shown[i] {
            toggle.shown[i] = active;
            match reason.filter(|_| !active) {
                Some((_, reason)) => self.notify_error(&format!("/set/enable/transcription_{dir}"), not_ready(source, &reason)),
                None => {
                    let state = if active { "enable" } else { "disable" };
                    self.run(200, &format!("/set/{state}/transcription_{dir}"), json!(active));
                }
            }
        }
        true
    }

    /// `_realtimeEnded`: a session's delivery stopped; if it was still wanted, it failed.
    fn realtime_ended(self: &Arc<Self>, source: Source, generation: u64) {
        if !self.realtime_toggles(source) {
            // The engine changed while the session was ending: the switch may still show it on.
            self.publish_realtime_toggle(source, None);
            return;
        }
        let i = index(source);
        let (wanted, code) = {
            let mut state = self.realtime().state();
            let wanted = state.generation[i] == generation && state.requested[i];
            if wanted && state.owners[i].as_ref().is_some_and(|o| o.session.uses_caption_child()) {
                state.manual_mic_start = true;
            }
            let code = state.failure_reason(i);
            (wanted, code)
        };
        if wanted {
            self.transcription().revoke(source);
        }
        let reason = wanted.then(|| (generation, code.unwrap_or_else(|| UiErrorCode::RealtimeSessionFailed.as_str().into())));
        self.publish_realtime_toggle(source, reason);
    }

    /// `_releaseAsrServer`: stops each bundled ASR server a switch started once no source uses it
    /// (#1242: Mic input's and Listening's own on their own).
    fn release_asr_server(&self) {
        // Read before the locks: the settings say which server a source starts on.
        let profiles = [Source::Mic, Source::Speaker].map(|source| self.recognition_profile(source));
        let mut toggle = self.realtime().toggle();
        for profile in ASR_SERVERS {
            let slot = server_slot(profile);
            // A server the launch started stays until a switch takes it over (#1154).
            let Some(AsrHold::Switch(owned)) = toggle.asr_owned[slot] else { continue };
            if toggle.starting > 0 || toggle.vad_users[slot] > 0 {
                continue;
            }
            {
                let state = self.realtime().state();
                // Only the microphone's bundled profile is reserved. A user stop
                // invalidates the return even when the switch already shows OFF.
                if profile == Profile::Asr && state.settings.bundled() && state.talk_owner.is_some() {
                    continue;
                }
                // A source that runs keeps the server its session is on, or the one it starts on.
                let uses = |source: Source| {
                    state.server_runs[index(source)].map_or(profiles[index(source)], |(_, used, _)| used) == profile
                };
                if [Source::Mic, Source::Speaker].iter().any(|s| Self::realtime_active(&state, *s) && uses(*s)) {
                    continue;
                }
            }
            toggle.asr_owned[slot] = None;
            self.speech_servers().hub().stop(profile, Some(owned), None);
        }
    }

    fn finish_server_wait(&self, source: Source, expected: u64) {
        let mut state = self.realtime().state();
        let waiting = &mut state.awaiting[index(source)];
        if waiting.is_some_and(|(generation, _)| generation == expected) {
            *waiting = None;
        }
    }

    fn realtime_start_current(&self, source: Source, expected: u64) -> bool {
        let state = self.realtime().state();
        !state.closed && state.generation[index(source)] == expected
    }

    fn asr_selection(&self, source: Source) -> AsrSelection {
        let saved = self.config().read(keys::SPEECH_SERVER_SETTINGS);
        let row = saved.profile(Profile::Asr);
        let primary = if source == Source::Speaker { row.listening_model() } else { &row.model }.to_owned();
        let settings = self.resolve_recognition(saved);
        let asr = settings.profile(Profile::Asr);
        let (profile, model) = if source == Source::Speaker && asr.listening_apart() {
            (Profile::AsrListening, &asr.listening_model)
        } else {
            (Profile::Asr, &asr.model)
        };
        AsrSelection { profile, model: model.clone(), fallback: *model != primary }
    }

    fn select_asr_server(&self, source: Source, blocked: [bool; 2]) -> Option<(AsrSelection, MutexGuard<'_, ()>)> {
        let guard = self.speech_servers().settings_guard();
        let choice = self.asr_selection(source);
        (!blocked[server_slot(choice.profile)]).then_some((choice, guard))
    }

    /// `_awaitAsrServer`: starts the bundled server of the source's switch (`profile`) and waits
    /// until it is ready.
    fn await_asr_server(&self, source: Source, choice: &AsrSelection, expected: u64, settings: MutexGuard<'_, ()>) -> Option<String> {
        {
            let mut state = self.realtime().state();
            if state.closed || state.generation[index(source)] != expected {
                return Some(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            state.awaiting[index(source)] = Some((expected, Some(choice.profile)));
        }
        let current = || self.realtime_start_current(source, expected) && self.asr_selection(source) == *choice;
        // A launch or a previous preset may have left a different model on this slot.
        // Release only our own unused run. Another input or recorder keeps its server.
        let hub = self.speech_servers().hub();
        if !self.server_matches(choice) {
            if !current() {
                return Some(UiErrorCode::RealtimeStaleStart.to_string());
            }
            let slot = server_slot(choice.profile);
            {
                let mut toggle = self.realtime().toggle();
                let state = self.realtime().state();
                let occupied = state.server_runs.iter().flatten().any(|(_, profile, _)| *profile == choice.profile);
                let held = choice.profile == Profile::Asr && state.talk_owner.is_some();
                if occupied || held || toggle.starting > 1 || toggle.vad_users[slot] > 0 {
                    return Some(SpeechCode::SpeechServerBusy.as_str().into());
                }
                let Some(AsrHold::Launch(run) | AsrHold::Switch(run)) = toggle.asr_owned[slot] else {
                    return Some(SpeechCode::SpeechServerBusy.as_str().into());
                };
                if !hub.stop(choice.profile, Some(run), None) {
                    return Some(SpeechCode::SpeechServerBusy.as_str().into());
                }
                toggle.asr_owned[slot] = None;
            }
            let deadline = Instant::now() + self.services().transcription.realtime_limits.drain;
            while hub.placed(choice.profile).is_some() {
                if !current() || self.shutdown_requested() {
                    return Some(UiErrorCode::RealtimeStaleStart.to_string());
                }
                if Instant::now() >= deadline {
                    return Some(SpeechCode::SpeechServerBusy.as_str().into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        self.ensure_asr_server(choice.profile, &current, settings)
    }

    fn server_matches(&self, choice: &AsrSelection) -> bool {
        self.speech_servers().hub().placed(choice.profile).is_none_or(|placed| {
            std::fs::canonicalize(super::speech::expand_model_path(&choice.model)).ok().as_deref() == Some(std::path::Path::new(&placed.model))
        })
    }

    /// Starts the bundled ASR server `profile` when it is not up and waits until it is ready,
    /// while `current` holds (else `realtime_stale_start`). A server it starts is owned as a
    /// switch's ([`Core::release_asr_server`]): the switches start and stop the servers they need,
    /// and nothing turns that off (#1396, decided on 2026-11-28). A server the launch started
    /// for the switches (#1154) is taken over the same way, so it stops with them too.
    ///
    /// Listening's own server (#1242) that fails for memory while Mic input's runs is refused with
    /// `realtime_asr_models_do_not_fit` (decided on 2026-11-27): the two models do not fit
    /// together, and nothing changes without the user, who may use one model for both.
    ///
    /// A start is stale too once the run is shutting down (#1340): the end of the run does not
    /// wait for a switch whose server still loads its model. (The wait no longer holds the talk
    /// lock: Talk AI and the recognition share the microphone through [`super::microphone`],
    /// #1344.)
    fn ensure_asr_server(&self, profile: Profile, current: &dyn Fn() -> bool, settings: MutexGuard<'_, ()>) -> Option<String> {
        let current = || current() && !self.shutdown_requested();
        if !current() {
            return Some(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let name = profile.name();
        let run = match self.start_asr_server(profile, AsrHold::Switch, settings) {
            Ok((run, true)) => run,
            Ok((run, false)) => {
                self.take_launch_server(profile, run);
                run
            }
            Err(code) => return Some(code),
        };
        let deadline = Instant::now() + ASR_SERVER_WAIT;
        loop {
            if !current() {
                return Some(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            let row = self.speech_servers().state()[name].clone();
            if row["state"] == "failed" {
                let code = row["error_code"].as_str().and_then(SpeechCode::from_wire);
                let beside = self.speech_servers().state()[Profile::Asr.name()]["state"] == "ready";
                if profile == Profile::AsrListening && code == Some(SpeechCode::SpeechServerOutOfMemory) && beside {
                    return Some(UiErrorCode::RealtimeAsrModelsDoNotFit.as_str().into());
                }
                // A model file speech.cpp could not read (#517): its download is marked before the
                // refusal, so the fix that follows finds it to download again.
                if code == Some(SpeechCode::SpeechServerModelUnreadable) {
                    self.unreadable_download(profile, run);
                }
                return Some(code.filter(|code| ASR_START_FAILURES.contains(code)).map_or(UiErrorCode::SpeechServerStartFailed.as_str(), SpeechCode::as_str).into());
            }
            if row["generation"].as_u64() != Some(run) || matches!(row["state"].as_str(), Some("stopped" | "stopping")) {
                return Some(UiErrorCode::SpeechServerNotReady.as_str().into());
            }
            if row["state"] == "ready" {
                return None;
            }
            if Instant::now() >= deadline {
                return Some(UiErrorCode::SpeechServerStartTimeout.as_str().into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Starts the bundled ASR server `profile` when it is not up, held as `hold` says, and
    /// returns the run to wait for and whether this call started it. A run that is up already
    /// (or preparing) is returned as it is.
    fn start_asr_server(&self, profile: Profile, hold: fn(u64) -> AsrHold, _settings: MutexGuard<'_, ()>) -> Result<(u64, bool), String> {
        let name = profile.name();
        let row = self.speech_servers().state()[name].clone();
        if row["state"] == "stopping" {
            return Err(SpeechCode::SpeechServerBusy.as_str().into());
        }
        let up = |row: &Value| matches!(row["state"].as_str(), Some("ready" | "preparing"));
        if up(&row) {
            return Ok((row["generation"].as_u64().unwrap_or(0), false));
        }
        // Listening's own model is there whenever its server is the one to start.
        let settings = self.recognition_servers();
        let asr = settings.profile(Profile::Asr);
        if profile == Profile::Asr && asr.model.trim().is_empty() {
            return Err(UiErrorCode::RealtimeAsrModelMissing.as_str().into());
        }
        if asr.vad_model.trim().is_empty() {
            return Err(UiErrorCode::RealtimeVadModelMissing.as_str().into());
        }
        let Ok(options) = self.speech_servers().start_options(self, profile) else {
            return Err(SpeechCode::SpeechServerModelInvalid.as_str().into());
        };
        let mut toggle = self.realtime().toggle();
        // The other source's switch, or the launch, may have started the server while this one
        // checked the settings (both switches turned on together): read the server again under
        // the lock and wait for that run instead of starting a second one.
        let row = self.speech_servers().state()[name].clone();
        if row["state"] == "stopping" {
            return Err(SpeechCode::SpeechServerBusy.as_str().into());
        }
        let run = row["generation"].as_u64().unwrap_or(0);
        if up(&row) {
            return Ok((run, false));
        }
        if let Err(code) = self.speech_servers().hub().start(profile, options, run) {
            // A missing or broken bundle keeps its own code (#1314, M-3): its fix is to install
            // the app again, not the model or the device the general failure points to.
            return Err(match code {
                SpeechCode::SpeechServerBusy | SpeechCode::SpeechBundleMissingOrInvalid => code.as_str(),
                _ => UiErrorCode::SpeechServerStartFailed.as_str(),
            }.into());
        }
        toggle.asr_owned[server_slot(profile)] = Some(hold(run + 1));
        Ok((run + 1, true))
    }

    /// A switch, or a recording's VAD, that uses run `run` of `profile` takes it over from the
    /// launch (#1154): from then on it stops once no source uses it, as a run a switch started.
    fn take_launch_server(&self, profile: Profile, run: u64) {
        let mut toggle = self.realtime().toggle();
        let slot = &mut toggle.asr_owned[server_slot(profile)];
        if *slot == Some(AsrHold::Launch(run)) {
            *slot = Some(AsrHold::Switch(run));
        }
    }

    /// The bundled ASR servers the launch starts before any switch ([`launch_servers`]), from
    /// the saved settings.
    pub(crate) fn asr_servers_at_launch(&self) -> Vec<Profile> {
        let bundled = self.vad_server_settings().bundled();
        let profiles = [Source::Mic, Source::Speaker].map(|source| self.recognition_profile(source));
        launch_servers(bundled, self.local_recognition(), self.recorder_vad_active(), profiles)
    }

    /// Starts the bundled ASR server `profile` at launch, held until a switch takes it over
    /// (#1154). `Ok(None)`: it was up already, and is left to whoever started it.
    pub(crate) fn start_asr_server_at_launch(&self, profile: Profile) -> Result<Option<u64>, String> {
        self.start_asr_server(profile, AsrHold::Launch, self.speech_servers().settings_guard()).map(|(run, started)| started.then_some(run))
    }

    /// The endpoint a source's captions open. While the source follows the Device page (#1510),
    /// the device the recorder opens there (`AudioDevices::target`): the system default while Auto
    /// Select follows it, else the chosen row's endpoint, or the system default when the page lists
    /// none and no monitor is pinned. Otherwise the input chosen in the realtime
    /// settings. It asks the system for its lists: never called under the state's lock. A failure
    /// is the start's reason (`details.reason`): the capture's own code, or the core's.
    /// A device the running workflow's node holds goes before the input chosen there.
    fn capture_endpoint(&self, input: &RealtimeInput, source: Source, platform: &dyn CapturePlatform) -> Result<Endpoint, String> {
        let choice = self.follows_devices(input, source).then(|| self.audio_devices().saved(source));
        self.capture_endpoint_for(input, source, platform, choice.as_ref())
    }

    /// Whether a source captures the choice of the Device page or of the running workflow's node.
    fn follows_devices(&self, input: &RealtimeInput, source: Source) -> bool {
        input.follow_devices
            || self.audio_devices().node_choice(source).is_some()
            || (source == Source::Speaker && self.audio_devices().speaker_app().is_some())
    }

    /// What a chosen device that is not among the inputs is told as: a choice of the running
    /// workflow's node is not changed on the Device page.
    fn device_missing(&self, source: Source) -> UiErrorCode {
        if self.audio_devices().node_choice(source).is_some() { UiErrorCode::RealtimeNodeDeviceMissing } else { UiErrorCode::RealtimeDeviceMissing }
    }

    fn capture_endpoint_for(
        &self,
        input: &RealtimeInput,
        source: Source,
        platform: &dyn CapturePlatform,
        choice: Option<&Saved>,
    ) -> Result<Endpoint, String> {
        let reason = |error: CaptureError| error.code().to_owned();
        let missing = || self.device_missing(source).to_string();
        if source == Source::Speaker
            && let Some(app) = self.audio_devices().speaker_app()
        {
            return Ok(app_endpoint(&app));
        }
        if let Some(saved) = choice {
            if saved.auto {
                return platform.default_endpoint(source).map_err(reason);
            }
            return match selection::target(&self.audio_devices().snapshot(), source, saved, true) {
                Some(device) if !device.is_no_device() => endpoint_of_device(&platform.endpoints(source).map_err(reason)?, &device)
                    .ok_or_else(missing),
                _ if source == Source::Mic || saved.pinned_monitor() => Err(missing()),
                _ => platform.default_endpoint(source).map_err(reason),
            };
        }
        match pinned_endpoint(input) {
            Ok(Some(endpoint)) => Ok(endpoint),
            Ok(None) => platform.default_endpoint(source).map_err(reason),
            Err(code) => Err(code.into()),
        }
    }

    /// `_prepareRealtimeToggle`, with the list request of the session's `_preflight`: checks a
    /// start against the settings and the server, and lists the server's models for the
    /// session. The list is asked for here, where a stop of the source ends it, before the
    /// session is placed; the session does not ask again (decision 81).
    /// A resume that would start a server stopped in Settings returns `Ok(None)`.
    fn prepare_realtime(&self, source: Source, expected: u64, starter: Starter, blocked: [bool; 2]) -> Result<Option<Prepared>, Refusal> {
        let i = index(source);
        let settings = {
            let mut state = self.realtime().state();
            if state.closed || state.generation[i] != expected {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            state.external(self.config().environment(), source)?;
            let running = state.owners[i].as_ref().is_none_or(|o| !matches!(o.session.state(), "closed" | "failed"));
            if starter == Starter::Page && state.requested[i] && running {
                return Err(UiErrorCode::RealtimeAlreadyStarted.as_str().into());
            }
            if starter == Starter::Switch && state.settings.bundled() {
                state.awaiting[i] = Some((expected, None));
            }
            state.settings.clone()
        };
        // Refusal is an ordinary OFF even if the device disappeared during the pause.
        // Recheck after lookup in case a save changed the selected profile meanwhile.
        if settings.bundled() && blocked.contains(&true) {
            let refused = self.select_asr_server(source, blocked).is_none();
            if !self.realtime_start_current(source, expected) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if refused {
                return Ok(None);
            }
        }
        let platform = (self.services().transcription.capture)(self.config().environment());
        // Fail before loading a model for a missing device.
        // No owner exists yet for the device observer to restart. A stale lookup
        // (even a missing endpoint) must not decide the start for a newer choice.
        // The recorder and Talk AI need the source lock to hand off the microphone.
        // Never hold it across a preflight OS call. Resolve and compare the same saved choice.
        let selected_input = input(&settings, source);
        let devices = self.audio_devices();
        let endpoint = loop {
            let choice = self.follows_devices(selected_input, source).then(|| devices.saved(source));
            if choice.as_ref().is_some_and(|saved| !saved.auto) {
                devices.refresh();
            }
            let found = self.capture_endpoint_for(selected_input, source, platform.as_ref(), choice.as_ref());
            if !self.realtime_start_current(source, expected) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if choice.is_none_or(|before| before == devices.saved(source)) {
                break found?;
            }
        };
        if endpoint.media_class != "App/Audio" && self.carries_own_voice(&endpoint.name) {
            return Err(UiErrorCode::RealtimeEndpointFeedback.as_str().into());
        }
        let wanted = settings.model.as_str();
        if starter == Starter::Page && wanted.trim().is_empty() {
            return Err(UiErrorCode::RealtimeModelInvalid.as_str().into());
        }
        if !self.realtime_start_current(source, expected) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let bundled = settings.bundled();
        // Select the profile after device lookup, under the same lock as the launch
        // options. Registration releases the lock before the wait for model loading.
        let (base_url, selection) = if bundled {
            let Some((choice, guard)) = self.select_asr_server(source, blocked) else { return Ok(None) };
            if starter == Starter::Switch
                && let Some(code) = self.await_asr_server(source, &choice, expected, guard)
            {
                return Err(code.into());
            }
            let url = self.speech_servers().hub().binding(choice.profile).map_err(|_| UiErrorCode::SpeechServerNotReady.to_string())?;
            // A server started before a preset change may still be serving the other input.
            // Never attach to a different file just because the server lists a single model.
            if !self.server_matches(&choice) {
                return Err(SpeechCode::SpeechServerBusy.as_str().into());
            }
            (url, Some(choice))
        } else {
            (settings.base_url.clone(), None)
        };
        let Some(base) = speechcpp::local_url(&base_url) else {
            return Err(if starter == Starter::Page { UiErrorCode::RealtimeBaseUrlInvalid.as_str() } else { UiErrorCode::RealtimeModelsUnavailable.as_str() }.into());
        };
        // A stop, a settings change or another start moves the generation on and ends the
        // request (decision 81).
        let cancel = {
            let state = self.realtime().state();
            if state.closed || state.generation[index(source)] != expected {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            state.cancels[index(source)].clone()
        };
        let limits = self.services().transcription.realtime_limits;
        let auth_key = (!bundled).then(|| read_speech_remote_key(self.config(), REALTIME_ASR_SECRET)).flatten();
        let listed = speechcpp::survey_with_auth(
            &self.services().translation.transport,
            &base,
            auth_key.as_deref(),
            limits.models,
            Some(&cancel),
        );
        if !self.realtime_start_current(source, expected) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let (models, diarizes) = listed.map_err(|_| UiErrorCode::RealtimeModelsUnavailable.to_string())?;
        let mut chosen = models.iter().find(|m| m.id == wanted).cloned();
        if chosen.is_none() && bundled && models.len() == 1 {
            // The bundled server loads exactly one recognizer, and Listening's own server another
            // one than the model saved for both (#1242).
            chosen = models.first().cloned();
        }
        let Some(chosen) = chosen else {
            return Err(if wanted.is_empty() { UiErrorCode::RealtimeModelRequired.as_str() } else { UiErrorCode::RealtimeModelUnavailable.as_str() }.into());
        };
        // The model's languages go with a refusal, so the switch can offer them (#1225).
        let refuse = |code: Code| Refusal { code: code.to_string(), languages: Some(chosen.languages.clone()) };
        let (language, preset) = match &input(&settings, source).language {
            InputLanguage::Chosen(language) if speechcpp::language_supported(&chosen, language) => (language.clone(), None),
            InputLanguage::Chosen(language) => return Err(refuse(if language == "auto" { Code::RealtimeLanguageAutoUnsupported } else { Code::RealtimeLanguageUnsupported })),
            InputLanguage::Preset => {
                let heard = preset_language(&self.preset_languages(source), &chosen.languages, chosen.detects_language).ok_or_else(|| refuse(Code::RealtimeLanguageUnsupported))?;
                (heard.code.clone(), Some(FollowedPreset { heard, listed: chosen.languages.clone(), detects: chosen.detects_language }))
            }
        };
        let options = Options {
            base_url,
            model: chosen,
            language,
            vocabulary: settings.vocabulary.merged_terms(),
            silence_duration_ms: settings.silence_duration_ms,
            vad_threshold_percent: settings.vad_threshold_percent,
            diarizes,
            limits: limits.session,
            diagnostics: Some(self.transcription().diagnostics.clone()),
        };
        Ok(Some(Prepared {
            starter,
            resume: None,
            options,
            auth_key: auth_key.map(AuthKey::new),
            bundled: selection,
            preset,
            recorded: None,
        }))
    }

    /// `_enableRealtimeToggle`. `losses`: how many times mute sync had been lost when the ON came.
    /// Settings' resume is declined after a loss since Mic input last started (#1999), as after a
    /// stop of the bundled server: it starts nothing, and answers what the switch shows once it
    /// is told the state. A start on Settings' page turns its session on before it counts as Mic
    /// input's start, and a resume that comes between finds that session running. The answer is
    /// read under the lock that tells the switch: read apart, a page's start could turn its session
    /// on in between and then fail, and the switch, which still showed off, would hear nothing.
    pub(crate) fn enable_realtime_toggle(self: &Arc<Self>, source: Source, on: TranscriptionOn, losses: u64, microphone: &Ticket<'_>) -> Reply {
        let i = index(source);
        let declined = self.transcription().resume_declined(source, on.settings_resume, losses);
        let (expected, active, blocked) = {
            let mut state = self.realtime().state();
            let expected = match on.generation {
                RealtimeGeneration::Unstamped => state.generation[i],
                RealtimeGeneration::At(generation) => generation,
                RealtimeGeneration::Unreadable => return Reply::error(not_ready(source, UiErrorCode::RealtimeStartInvalid.as_str())),
            };
            if state.closed || expected != state.generation[i] {
                return Reply::error(not_ready(source, UiErrorCode::RealtimeStaleStart.as_str()));
            }
            state.paused[i] = false;
            if source == Source::Mic && state.manual_mic_start {
                if on.settings_resume {
                    drop(state);
                    return ok(json!(self.publish_realtime_toggle_shown(source, None)));
                }
                state.manual_mic_start = false;
            }
            let stopped = std::mem::take(&mut state.refused[i]);
            let blocked = if on.settings_resume { stopped } else { [false; 2] };
            (expected, Self::realtime_active(&state, source), blocked)
        };
        if declined {
            return ok(json!(self.publish_realtime_toggle_shown(source, None)));
        }
        // Preserve settings_resume decline after a bundled server stop (#1396 / realtime_servers)
        // before enforcing engine selection for new starts: a session started via the Settings
        // page can be paused and its server stopped even when no engine is selected, and closing
        // Settings must still decline cleanly with `200 false`.
        if !active && blocked.contains(&true) {
            let bundled = self.realtime().state().settings.bundled();
            if bundled {
                let refused = self.select_asr_server(source, blocked).is_none();
                if !self.realtime_start_current(source, expected) {
                    return Reply::error(not_ready(source, UiErrorCode::RealtimeStaleStart.as_str()));
                }
                if refused {
                    return ok(json!(self.publish_realtime_toggle_shown(source, None)));
                }
            }
        }
        // Keep the same ordering as the non-realtime path: Talk AI conflict, stale generation,
        // and mute-sync / manual-start / stopped-server resume decline come first; starting a new
        // toggle without a selected engine is then refused before opening servers or capture.
        if !active && self.recognition_engine(source).is_none() {
            self.publish_realtime_toggle(source, None);
            return Reply::error(ErrorReply::new(UiErrorCode::TranscriptionEngineNotSelected, json!(false)));
        }
        if !active && self.node_engine_refused(source) {
            self.publish_realtime_toggle(source, None);
            return Reply::error(ErrorReply::new(UiErrorCode::TranscriptionEngineUnavailable, json!(false)));
        }
        // Only a start that turned Mic input on counts as its start (#1999). One that found a
        // session running may have come between a loss's count and the loss's stop of it.
        let turned_on = !active;
        let mut _settling = None;
        if !active {
            self.realtime().toggle().starting += 1;
            let started = match self.prepare_realtime(source, expected, Starter::Switch, blocked) {
                Ok(Some(options)) => {
                    _settling = Some(self.realtime().settling(source));
                    self.start_realtime_session(source, expected, options, microphone).map(Some).map_err(Refusal::from)
                }
                Ok(None) => Ok(None),
                Err(refusal) => Err(refusal),
            };
            self.realtime().toggle().starting -= 1;
            self.finish_server_wait(source, expected);
            self.release_asr_server();
            if let Ok(None) = started {
                return ok(json!(self.publish_realtime_toggle_shown(source, None)));
            }
            if let Err(refusal) = started {
                self.publish_realtime_toggle(source, None);
                // Talk AI took the microphone during the start (its stop of the recognition may
                // have ended a wait first): answered as a start that came while it held it.
                if refusal.code == super::microphone::IN_USE.as_str() || !microphone.current() {
                    return Reply::conflict(super::microphone::IN_USE.as_str());
                }
                return Reply::error(refusal.not_ready(source));
            }
        }
        #[cfg(test)]
        self.realtime().before_outcome();
        let (active, code) = {
            let state = self.realtime().state();
            let code = state.failure_reason(i);
            (Self::realtime_active(&state, source), code)
        };
        self.publish_realtime_toggle(source, None);
        if active {
            if turned_on {
                self.transcription().mic_started(source, losses);
            }
            ok(json!(true))
        } else if !microphone.current() {
            Reply::conflict(super::microphone::IN_USE.as_str())
        } else {
            Reply::error(not_ready(source, &code.unwrap_or_else(|| UiErrorCode::RealtimeSessionFailed.as_str().into())))
        }
    }

    /// `_disableRealtimeToggle`.
    pub(crate) fn disable_realtime_toggle(self: &Arc<Self>, source: Source) -> Reply {
        let stopped = {
            let mut state = self.realtime().state();
            self.invalidate_locked(&mut state, source);
            state.owners[index(source)].as_ref().map(|owner| owner.session.clone())
        };
        let unconfirmed = stopped.is_some_and(|session| !session.caption_worker_gone_within(CONFIRM_STOP));
        self.publish_realtime_toggle(source, None);
        // The microphone switch already treats true as an unconfirmed stop.
        ok(json!(unconfirmed))
    }

    /// The Device page's choice of `source` was saved ([`super::audio_devices::AudioDevices::on_choice`]):
    /// a running session that follows it starts again on the device it names now (#1510, ★2 (b) of
    /// PR #1671). Told under the devices' lock, so it looks on a thread of its own.
    pub(crate) fn device_choice_changed(self: &Arc<Self>, source: Source) {
        let core = Arc::clone(self);
        if std::thread::Builder::new().name("astarot-realtime-follow".into()).spawn(move || core.follow_device_choice(source)).is_err() {
            self.device_follow_failed(source);
        }
    }

    fn device_follow_failed(&self, source: Source) {
        self.step("[asr] could not start the device change worker");
        // The selection has already been saved. Do not keep recording a different input.
        let i = index(source);
        let toggles = self.realtime_toggles(source);
        let code = Code::RealtimeStartFailed.as_str().to_string();
        // Hold the toggle lock across invalidation and notification so the stopped session's
        // `realtime_ended` cannot publish a reasonless OFF before this failure reaches the UI
        // (lock order: `toggle` -> `state`, matching `tell_realtime_toggle`).
        let told = {
            let mut toggle = self.realtime().toggle();
            let reason = {
                let mut state = self.realtime().state();
                if state.closed || !self.follows_devices(input(&state.settings, source), source) || !Self::realtime_active(&state, source) {
                    None
                } else {
                    self.invalidate_locked(&mut state, source);
                    state.errors[i] = Some(code.clone());
                    Some((state.generation[i], code))
                }
            };
            reason.is_some() && !toggle.restarting[i] && self.tell_realtime_toggle(&mut toggle, toggles, source, reason)
        };
        if told {
            self.release_asr_server();
        }
    }

    fn follow_device_choice(self: &Arc<Self>, source: Source) {
        let i = index(source);
        let _one = self.realtime().following[i].lock().unwrap_or_else(|e| e.into_inner());
        let (settings, observed, recorded) = {
            let state = self.realtime().state();
            if state.closed || !Self::realtime_active(&state, source) {
                return;
            }
            let Some(owner) = &state.owners[i] else { return };
            (input(&state.settings, source).clone(), owner.id, owner.endpoint.clone())
        };
        if !self.follows_devices(&settings, source) {
            return;
        }
        let saved = self.audio_devices().saved(source);
        let platform = (self.services().transcription.capture)(self.config().environment());
        let wanted = self.capture_endpoint_for(&settings, source, platform.as_ref(), Some(&saved));
        if wanted.as_ref().is_ok_and(|wanted| *wanted == recorded) {
            return;
        }
        // Talk AI holds the microphone: the session it left running stays as it is.
        let Ok(microphone) = self.microphone.recognition(source) else { return };
        // Keep the pinned (cookie, serial, name) endpoint while capture runs:
        // - If another incarnation appeared under the same node.name, stop instead of migrating.
        // - On Linux, if a manual selection still targeting the recorded node fails to resolve
        //   (`Err`), stop instead of entering `restart_realtime` (whose `prepare_realtime`
        //   refreshes devices and could silently reopen a replacement serial under the same name).
        // - Auto select and explicit switches to a different device still restart as before.
        let switched_to_other_node = selection::pipewire_node_name(source, &saved.id)
            .is_some_and(|node| node != recorded.name);
        let stop_reason = match &wanted {
            Ok(endpoint) if endpoint.name == recorded.name => Some(self.device_missing(source).as_str()),
            Err(code)
                if !saved.auto
                    && self.config().environment().platform == Platform::Linux
                    && !switched_to_other_node =>
            {
                Some(code.as_str())
            }
            _ => None,
        };
        if let Some(code) = stop_reason {
            self.stop_realtime_for_endpoint_loss(source, observed, code);
            return;
        }
        self.restart_realtime(source, None, &microphone);
    }

    fn stop_realtime_for_endpoint_loss(self: &Arc<Self>, source: Source, observed: u64, code: &str) {
        let i = index(source);
        let toggles = self.realtime_toggles(source);
        // Hold the toggle lock across invalidation and notification so the stopped session's
        // `realtime_ended` cannot win `toggle()` first and emit a reasonless `200 /set/disable/...`
        // before `code` is reported (lock order: `toggle` -> `state`, matching `tell_realtime_toggle`).
        let stopped = {
            let mut toggle = self.realtime().toggle();
            let reason = {
                let mut state = self.realtime().state();
                if state.closed
                    || !Self::realtime_active(&state, source)
                    || !state.owners[i].as_ref().is_some_and(|owner| owner.id == observed)
                {
                    None
                } else {
                    self.invalidate_locked(&mut state, source);
                    state.errors[i] = Some(code.to_owned());
                    Some((state.generation[i], code.to_owned()))
                }
            };
            let stopped = reason.is_some();
            if stopped {
                self.tell_realtime_toggle(&mut toggle, toggles, source, reason);
            }
            stopped
        };
        if stopped {
            self.release_asr_server();
        }
    }

    /// Stops a running session and starts it again, as its switch or its page started it, keeping
    /// the bundled server and the switch on meanwhile. A start that fails turns the switch off and
    /// says why, as a session that ended by itself does. A start that went stale says no reason.
    ///
    /// A change of the language gives the session it looked at (`kept`). It restarts no other: one
    /// started since then has read the languages itself. Another device that came up under the
    /// name of the one it records ends the session, as in [`Self::follow_device_choice`].
    fn restart_realtime(self: &Arc<Self>, source: Source, kept: Option<Observed>, microphone: &Ticket<'_>) {
        let i = index(source);
        let settling = self.realtime().settling(source);
        // Safe mode counts the switch as on while the session starts again (#1971): the old session
        // is let go before the new one is prepared and placed.
        let _start = self.budget_realtime_start(source);
        {
            let mut toggle = self.realtime().toggle();
            toggle.starting += 1;
            toggle.restarting[i] = true;
        }
        let expected = {
            let mut state = self.realtime().state();
            let owner = state.owners[i].as_ref().map(|owner| owner.id);
            if state.closed || !Self::realtime_active(&state, source) || kept.as_ref().is_some_and(|kept| owner != Some(kept.owner)) {
                None
            } else {
                self.invalidate_locked(&mut state, source);
                Some(state.generation[i])
            }
        };
        drop(settling);
        let refused = expected.and_then(|expected| {
            let starter = if self.realtime_toggles(source) { Starter::Switch } else { Starter::Page };
            let mut at = expected;
            let result = match self.prepare_realtime(source, expected, starter, [false; 2]) {
                Ok(None) => None,
                Ok(Some(options)) => {
                    let options = Prepared { recorded: kept.map(|kept| kept.endpoint), ..options };
                    self.start_realtime_attempt(source, &mut at, options, microphone).err()
                }
                Err(refusal) => Some(refusal.code),
            };
            self.finish_server_wait(source, expected);
            result.map(|code| (at, code))
        });
        // The outcome is told as the mark is lifted, under the same lock. The session this one
        // replaced ends on a thread of its own at about the same time, and a start that fails at
        // once, on a device that is gone, is as quick: told first, that end would turn the
        // switch off without the reason, and this one would find nothing left to tell.
        // A start that went stale did not fail: a stop, a settings change or another start moved
        // the generation on, and the switch shows what that asked for, with no reason (★1 (a) of
        // PR #1702).
        let reason = refused.filter(|(_, code)| code != UiErrorCode::RealtimeStaleStart.as_str());
        let toggles = self.realtime_toggles(source);
        {
            let mut toggle = self.realtime().toggle();
            toggle.starting -= 1;
            toggle.restarting[i] = false;
            self.tell_realtime_toggle(&mut toggle, toggles, source, reason);
        }
        self.release_asr_server();
    }

    /// `startRealtimeASR`. The model list is asked for before the session is placed (decision
    /// 81): a server that does not answer it, or does not list the saved model or its language,
    /// is answered here (409), where Python's session started and then failed with it.
    pub(crate) fn start_realtime(self: &Arc<Self>, start: Option<RealtimeStart>) -> Reply {
        let Some(RealtimeStart { source, generation }) = start else { return refused(400, UiErrorCode::RealtimeStartInvalid.as_str()) };
        // A Talk AI conversation holds the microphone alone (#1344); nothing waits for it here.
        let microphone = match self.microphone.recognition(source) {
            Ok(ticket) => ticket,
            Err(reason) => return Reply::conflict(reason.as_str()),
        };
        let RealtimeGeneration::At(expected) = generation else {
            return refused(400, UiErrorCode::RealtimeStartInvalid.as_str());
        };
        // Safe mode counts the session as its switch on from here, as the switch's own start does
        // (#1971): the start asks the server for its models, and lets an ended session go, before
        // it places its own.
        let _start = self.budget_realtime_start(source);
        // Where the main switch shows this session, it starts Mic input as an ON does (#1999). A
        // loss of mute sync after this read stops the session, and Settings' resume stays declined.
        let losses = self.transcription().mute_sync_losses();
        let prepared = self
            .prepare_realtime(source, expected, Starter::Page, [false; 2])
            .map_err(|refusal| refusal.code)
            .and_then(|options| options.ok_or_else(|| UiErrorCode::RealtimeStaleStart.to_string()));
        let _settling = self.realtime().settling(source);
        let started = prepared.and_then(|options| self.start_realtime_session(source, expected, options, &microphone));
        #[cfg(test)]
        self.realtime().before_outcome();
        let result = match started {
            Ok(()) => {
                if self.realtime_toggles(source) {
                    self.transcription().mic_started(source, losses);
                }
                ok(self.realtime_state())
            }
            // Talk AI took the microphone during the start: answered as a start that came while
            // it held it, whatever ended the start first.
            Err(_) if !microphone.current() => Reply::conflict(super::microphone::IN_USE.as_str()),
            Err(code) => refused(start_status(&code), &code),
        };
        self.publish_realtime_toggle(source, None);
        result
    }

    /// Check the model before touching the recorder and keep it stable through owner
    /// placement. A superseded start owns no results yet. The recorder's accepted
    /// transcripts keep their publication guards, including translations in flight.
    fn begin_realtime_handoff(&self, source: Source, generation: u64, bundled: Option<&AsrSelection>) -> Result<Option<MutexGuard<'_, ()>>, String> {
        let registration = bundled.map(|_| self.speech_servers().settings_guard());
        let changed = bundled.is_some_and(|choice| self.asr_selection(source) != *choice);
        let i = index(source);
        let mut state = self.realtime().state();
        if state.closed || !state.requested[i] || state.generation[i] != generation {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        if changed {
            advance(&mut state, i);
            state.requested[i] = false;
            state.server_runs[i] = None;
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        drop(state);
        // The recorder stops: realtime takes the source.
        let (transcript_key, energy_key) = flags(source);
        let _ = self.config().write_json(transcript_key, json!(false));
        let _ = self.config().write_json(energy_key, json!(false));
        self.run(200, &format!("/set/disable/check_{}_threshold", source.as_str()), json!(false));
        if !self.transcription().stop_legacy(source) {
            return Err(UiErrorCode::RealtimeLegacyStopFailed.as_str().into());
        }
        if !self.realtime_toggles(source) {
            self.run(200, &format!("/set/disable/transcription_{}", direction(source)), json!(false));
        }

        Ok(registration)
    }

    /// `_startRealtime` with the options [`Self::prepare_realtime`] checked: `Err` is the code
    /// of the 409 (or 400) answer. `microphone` is the start's word that Talk AI did not hold
    /// the microphone: read again where the session is placed ([`super::microphone`]).
    fn start_realtime_session(self: &Arc<Self>, source: Source, mut expected: u64, prepared: Prepared, microphone: &Ticket<'_>) -> Result<(), String> {
        self.start_realtime_attempt(source, &mut expected, prepared, microphone)
    }

    // A restart reports preflight failures against the expected generation.
    // If launch fails after placement, its own invalidation advances it again.
    fn start_realtime_attempt(self: &Arc<Self>, source: Source, at: &mut u64, prepared: Prepared, microphone: &Ticket<'_>) -> Result<(), String> {
        let expected = *at;
        let i = index(source);
        let Prepared { starter, resume, options: prepared, auth_key, bundled, preset, recorded } = prepared;
        let lifecycle = self.audio_devices().lock_source(source);
        let precheck = |state: &State| -> Result<(), String> {
            if state.closed || expected != state.generation[i] || resume.as_ref().is_some_and(|r| !r.guard.current(self)) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if state.requested[i] && state.owners[i].as_ref().is_none_or(|o| !matches!(o.session.state(), "closed" | "failed")) {
                return Err(UiErrorCode::RealtimeAlreadyStarted.as_str().into());
            }
            Ok(())
        };
        // The device is looked up outside the state's lock (the lists ask the system), from the
        // settings read here; settings changed meanwhile make the start stale.
        let settings = {
            let state = self.realtime().state();
            precheck(&state)?;
            input(&state.settings, source).clone()
        };
        let platform = (self.services().transcription.capture)(self.config().environment());
        let speaker_app = (source == Source::Speaker).then(|| self.audio_devices().speaker_app()).flatten();
        let looked_up = match &speaker_app {
            Some(app) => app_endpoint(app),
            None => self.capture_endpoint(&settings, source, platform.as_ref())?,
        };
        if recorded.is_some_and(|recorded| recorded.name == looked_up.name && recorded != looked_up) {
            return Err(self.device_missing(source).to_string());
        }
        if bundled.as_ref().is_some_and(|choice| self.asr_selection(source) != *choice) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let (generation, options, endpoint, detect, language, external) = {
            let mut state = self.realtime().state();
            precheck(&state)?;
            if *input(&state.settings, source) != settings {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            let endpoint = looked_up;
            if resume.as_ref().is_some_and(|r| r.endpoint != endpoint.name || r.bundled != bundled) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if endpoint.media_class != "App/Audio" && self.carries_own_voice(&endpoint.name) {
                return Err(UiErrorCode::RealtimeEndpointFeedback.as_str().into());
            }
            let mut options = prepared;
            let mut server_run = None;
            if let Some(choice) = &bundled {
                let profile = choice.profile;
                let hub = self.speech_servers().hub();
                let run = hub.current_run(profile);
                options.base_url = hub.binding(profile).map_err(|_| UiErrorCode::SpeechServerNotReady.to_string())?;
                if run.is_none() || hub.current_run(profile) != run {
                    return Err(UiErrorCode::SpeechServerNotReady.as_str().into());
                }
                server_run = run.map(|run| (profile, run));
            }
            if speechcpp::local_url(&options.base_url).is_none() {
                return Err(UiErrorCode::RealtimeBaseUrlInvalid.as_str().into());
            }
            let external = state.external(self.config().environment(), source)?;
            if external && (!self.services().transcription.caption_plan || resume.is_some()
                || options.base_url != state.settings.base_url || options.model.id != state.settings.model) {
                return Err(permission::REQUIRED.into());
            }
            let detect = options.language == "auto";
            let language = if detect {
                self.realtime_fallback_language(source)
            } else if let Some(preset) = &preset {
                preset.heard.name.clone()
            } else {
                Some(Self::realtime_language(&options.language).ok_or(UiErrorCode::RealtimeTranslationLanguageUnsupported.as_str())?)
            };
            if source == Source::Mic {
                // A terminal owner's clean-up may run after this ownership advance: its speech
                // goes before it turns stale.
                self.cancel_mic_voice();
            }
            let waiting = state.awaiting[i].is_some_and(|(run, _)| run == expected);
            let generation = if resume.is_some() { next_generation(&mut state, i) } else { advance(&mut state, i) };
            if waiting {
                state.awaiting[i] = Some((generation, None));
            }
            state.requested[i] = true;
            state.server_runs[i] = server_run.map(|(profile, run)| (generation, profile, run));
            state.errors[i] = None;
            (generation, options, endpoint, detect, language, external)
        };
        let mut fail_start = |code: &str| -> String {
            let mut state = self.realtime().state();
            if state.generation[i] == generation {
                self.transcription().revoke(source);
                let returning = state.talk_owner;
                self.invalidate_locked(&mut state, source);
                *at = state.generation[i];
                // A failed return still owes its caller an error unless OFF wins.
                if resume.is_some() {
                    state.talk_owner = returning;
                }
                state.errors[i] = Some(code.to_string());
            }
            code.to_string()
        };
        if !self.drain_realtime(source) {
            return Err(fail_start(UiErrorCode::RealtimePreviousOwnerBusy.as_str()));
        }
        // Read once, at the start and outside the state's lock: the list names the device the way
        // the settings show it.
        let device = match &speaker_app {
            Some(app) => app.display_label().to_owned(),
            None => platform.endpoints(source).ok()
                .and_then(|listed| listed.into_iter().find(|(listed, _)| listed.name == endpoint.name).map(|(_, label)| label))
                .unwrap_or_else(|| endpoint.name.clone()),
        };
        let registration = match self.begin_realtime_handoff(source, generation, bundled.as_ref()) {
            Ok(guard) => guard,
            Err(code) if code == UiErrorCode::RealtimeStaleStart.as_str() => return Err(code),
            Err(code) => return Err(fail_start(&code)),
        };
        let mut state = self.realtime().state();
        if state.closed || state.generation[i] != generation {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        // Under the lock Talk AI's stop takes after its claim: a claim since the start began is
        // seen here, and a later one stops the session placed now.
        if resume.as_ref().is_some_and(|r| !r.guard.current(self)) {
            drop(state);
            return Err(fail_start(UiErrorCode::RealtimeStaleStart.as_str()));
        }
        if !microphone.current() {
            drop(state);
            return Err(fail_start(super::microphone::IN_USE.as_str()));
        }
        let recorded = endpoint.clone();
        let hint = given_hint(&options);
        let boundary = if source == Source::Mic { self.transcription().mic_boundary.clone() } else { Arc::default() };
        let weak = Arc::downgrade(self);
        let replaced = move |old: &str| {
            let Some(core) = weak.upgrade() else { return };
            let namespace = old.to_owned();
            let overlay = weak.clone();
            core.draw_after_captions(Box::new(move || {
                if let Some(core) = overlay.upgrade() {
                    core.discard_overlay_captions(source.as_str(), &namespace);
                }
            }));
            // The UI rejects captions from a different namespace in the same generation.
            // Announce the replacement before reading any events from that connection.
            core.run(200, "/get/data/realtime_asr_state", core.realtime_state());
        };
        let verifier = (source == Source::Mic && !external && self.own_voice_on())
            .then(|| bundled.as_ref().and_then(|choice| self.verifier(choice, &options.vocabulary)))
            .flatten();
        let levels = Arc::downgrade(self);
        let mut session = Session::with_boundary(source, options, endpoint, platform, boundary, replaced)
            .with_level_observer(move |rms| {
                if rms == 0 { return }
                let Some(core) = levels.upgrade() else { return };
                let current = {
                    let state = core.realtime().state();
                    !state.closed && state.requested[i] && state.generation[i] == generation
                };
                if current {
                    core.workflow_audio_level(source, rms);
                }
            });
        if source == Source::Speaker {
            let weak = Arc::downgrade(self);
            session = session.with_sound_events(self.sound_observer(Arc::new(move || {
                weak.upgrade().is_some_and(|core| {
                    let state = core.realtime().state();
                    !state.closed && state.requested[i] && state.generation[i] == generation
                })
            })));
        }
        if let Some(verifier) = verifier {
            session = session.with_verification(verifier);
        }
        let session = match &speaker_app {
            Some(app) => session.with_speaker_app(app.clone()),
            None => session,
        };
        let session = if external {
            session.with_caption_child(self.services().transcription.caption_worker)
        } else if let Some(returning) = &resume {
            let core = Arc::downgrade(self);
            let guard = returning.guard;
            session.with_auth_key(auth_key).with_start_guard(move || core.upgrade().is_some_and(|core| core.check_mic_return(generation, guard)))
        } else {
            session.with_auth_key(auth_key)
        };
        let plan = (source == Source::Mic && self.services().transcription.caption_plan).then(caption_plan::Shared::default);
        let delivery = self.realtime_delivery(source, generation, &session, detect, language, hint, plan.clone());
        let preview_refusal = Arc::new(Mutex::new(None));
        let session = if let Some((_, Profile::Asr, run)) = state.server_runs[i]
            && source == Source::Mic && !external && resume.as_ref().is_none_or(|r| r.captions)
        {
            let weak = Arc::downgrade(self);
            let refusal = preview_refusal.clone();
            session.with_preview(&delivery, move |live| {
                *refusal.lock().unwrap() = None;
                let Some(core) = weak.upgrade() else { return Err("preview_owner_gone") };
                let child = core.speech_servers().hub().start_preview(run).map_err(|code| code.as_str())?;
                drop(core);
                while live() {
                    let health = child.health();
                    if let Some(url) = health.base_url {
                        return Ok((url, Box::new(child)));
                    }
                    if health.state != astarot_speech_server::State::Preparing {
                        let mut reason = refusal.lock().unwrap();
                        if live() { *reason = child.memory_refusal(); }
                        return Err(health.error_code.map_or("preview_not_ready", |code| code.as_str()));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err("preview_cancelled")
            })
        } else {
            session
        };
        let id = self.realtime().owners.fetch_add(1, Ordering::SeqCst);
        state.owners[i] = Some(Owner { preview_refusal, starter, bundled, plan: plan.clone(), id, session: session.clone(), delivery: delivery.clone(), device, endpoint: recorded, app: speaker_app, preset });
        state.awaiting[i] = None;
        drop(state);
        drop(registration);
        drop(lifecycle);
        let started = match plan {
            Some(plan) => plan.lock().unwrap_or_else(|e| e.into_inner()).launch(&session, &delivery, resume.as_ref().is_none_or(|r| r.captions)),
            None => session.start().is_ok() && delivery.start().is_ok(),
        };
        // A mute sync loss or mic change can race launch. The worker checks again
        // around the asynchronous device open, before sending any audio.
        if resume.as_ref().is_some_and(|r| !self.check_mic_return(generation, r.guard)) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        if !started {
            // A stop that came once the lock was let go stopped both first, and they refuse to
            // start (RR-05, #1999): the start went stale, and the owner, which runs nothing,
            // ends at once at the next drain.
            if !self.realtime_start_current(source, generation) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            return Err(fail_start(Code::RealtimeStartFailed.as_str()));
        }
        // A change of the preset that came before the session was placed found none to restart.
        self.preset_languages_changed();
        Ok(())
    }

    /// The delivery of a session: captions to the UI and the VR large log, finals through the
    /// message pipeline (`publish`, `process`, `admit`, `clear_overlay`, `error` of
    /// `_startRealtime`).
    #[allow(clippy::too_many_arguments)]
    fn realtime_delivery(
        self: &Arc<Self>,
        source: Source,
        generation: u64,
        session: &Session,
        detect: bool,
        language: Option<String>,
        hint: String,
        plan: Option<caption_plan::Shared>,
    ) -> Delivery {
        let weak = Arc::downgrade(self);
        let current: Current = {
            let weak = weak.clone();
            Arc::new(move || {
                weak.upgrade().is_some_and(|core| {
                    let state = core.realtime().state();
                    !state.closed && state.requested[index(source)] && state.generation[index(source)] == generation
                })
            })
        };
        let guard = {
            let (weak, session) = (weak.clone(), session.clone());
            Arc::new(move |namespace: &str| -> Current {
                let Some(core) = weak.upgrade() else { return Arc::new(|| false) };
                let guard = core.transcription().publication_guard(source);
                let (weak, session, namespace) = (weak.clone(), session.clone(), namespace.to_owned());
                Arc::new(move || guard() && session.is_current(&namespace)
                    && !(source == Source::Mic && weak.upgrade().is_some_and(|c| c.mic_held_back())))
            })
        };
        let display = {
            let (weak, session, current, guard, plan, language) =
                (weak.clone(), session.clone(), current.clone(), guard.clone(), plan.clone(), language.clone());
            Arc::new(move |row: Display| {
                let Some(core) = weak.upgrade() else { return };
                let admitted = guard(row.namespace());
                let view = CaptionView::capture(&core, source, language.clone());
                let caption = plan.as_ref().map(|p| p.lock().unwrap_or_else(|e| e.into_inner()).ticket(caption_plan::Node::Captions));
                // An explicit stop revokes the route. Drawing preferences do not.
                if !row.streaming() && matches!(row, Display::Preview(_)) && source == Source::Mic && !session.uses_caption_child()
                    && core.caption_current(&view, &caption, &current, &admitted)
                {
                    core.proxy_user_spoke();
                }
                let streaming = row.streaming();
                if streaming || !session.preview_active() || matches!(row, Display::Discard(_)) {
                    let mut payload = row.payload();
                    if streaming { payload["streaming"] = json!(true); }
                    core.publish_caption(source, generation, payload, current.clone(), admitted, &session, &view, caption);
                }
                #[cfg(test)]
                if !streaming { core.received_by("display_done"); }
            })
        };
        let admit = {
            let plan = plan.clone();
            let (weak, current, session) = (weak.clone(), current.clone(), session.clone());
            Arc::new(move |update: &FinalTranscript| -> Admission {
                let core = weak.upgrade();
                let admitted = guard(update.namespace());
                let spoken = if detect && !update.language().is_empty() {
                    Self::realtime_language(update.language()).or_else(|| language.clone())
                } else {
                    language.clone()
                };
                // The settings as the update arrived (`MessageSnapshot.capture` in `admit`), and
                // a final's place in the chatbox order: its caption rows, its translation and its
                // outputs all use them, whatever changes while it waits (decision 80).
                let arrival = core.as_ref().map(|core| {
                    core.admit_realtime(update, spec(source), spoken.as_deref(), session.uses_caption_child())
                });
                // Decide once, before either the VR log or delivery can use this final.
                let protected = source == Source::Mic && core.as_ref().is_some_and(|core| core.own_voice_on());
                let below_threshold = source == Source::Mic
                    && !update.levels().is_empty()
                    && core.as_ref().is_some_and(|core| {
                        let threshold = u32::try_from(core.config().read(keys::MIC_THRESHOLD)).unwrap_or(0);
                        astarot_transcription::realtime::session::sound_ms(update.levels(), threshold) < QUIET_SOUND_MS
                    });
                let quiet = below_threshold && !protected;
                let review = protected && own_voice::requires_review(below_threshold, || {
                    !session.uses_caption_child() && session.verified(update.namespace(), update.item_id(), update.text())
                });
                // Both sinks must belong to the same admission. Take the lock only once.
                let (caption, ticket) = plan.as_ref().map_or((None, None), |p| {
                    let runtime = p.lock().unwrap_or_else(|e| e.into_inner());
                    (Some(runtime.ticket(caption_plan::Node::Captions)), Some(runtime.ticket(caption_plan::Node::FinalText)))
                });
                let publish = {
                    let (weak, current, admitted, session, arrival) =
                        (weak.clone(), current.clone(), admitted.clone(), session.clone(), arrival.clone());
                    Arc::new(move |payload: Value| -> bool {
                        let (Some(core), Some(arrival)) = (weak.upgrade(), arrival.as_ref()) else { return false };
                        #[cfg(test)]
                        let outcome = payload["state"] == "outcome";
                        let shown = core.publish_caption(
                            source, generation, payload, current.clone(), admitted.clone(), &session,
                            &CaptionView::from(&arrival.snapshot, !review), caption.clone(),
                        );
                        #[cfg(test)]
                        if outcome { core.received_by("settled"); }
                        shown
                    })
                };
                if session.uses_caption_child() {
                    // Caption-only admission never holds a line in Quick Chat or reserves
                    // an output, and the delivery worker skips the final queue.
                    return Admission { publish, process: Arc::new(|_, _, _| Ok(None)), admitted, quiet: false, held: false };
                }
                // The voice settings when the final arrived (`snapshot_voice`): its speech is
                // refused if they change before the translation is done.
                let voice_snapshot = if source == Source::Mic { core.as_ref().and_then(|core| core.mic_voice_snapshot()) } else { None };
                // While the user checks each line before it is sent (#1622), a microphone's final
                // waits in the message box, from which it is sent as typed text: it is shown and
                // not processed. With voice verification even quiet lines go to review.
                // The word filter still takes precedence. Both are decided here, once: the
                // pipeline reads the filter again, and a line it no longer took would go out
                // unchecked.
                let check = if source == Source::Mic && !quiet {
                    core.as_ref().and_then(|core| core.mic_line_check(update.text(), review))
                } else {
                    None
                };
                let held = check == Some(MicLineCheck::Held);
                let filtered = check == Some(MicLineCheck::Filtered);
                // A listening final's sound, for proxy conversation (#1561): how long it lasted as
                // loud as the listening threshold, counted as a microphone final's is (#1516). The
                // proxy does not take one with too little voice; the captions are not judged by it.
                let voiced_ms = if source == Source::Speaker && !update.levels().is_empty() {
                    core.as_ref().map(|core| {
                        let threshold = u32::try_from(core.config().read(keys::SPEAKER_THRESHOLD)).unwrap_or(0);
                        u64::from(astarot_transcription::realtime::session::sound_ms(update.levels(), threshold))
                    })
                } else {
                    None
                };
                // And the vocabulary hint the session gave its model, which the proxy screens the
                // final against (#1508, #1561).
                let hint = if source == Source::Speaker { hint.clone() } else { String::new() };
                let process = {
                    let (weak, current, admitted) = (weak.clone(), current.clone(), admitted.clone());
                    let voice_snapshot = std::sync::Mutex::new(voice_snapshot);
                    Arc::new(move |update: &FinalTranscript, valid: astarot_transcription::realtime::delivery::Current, output: astarot_transcription::realtime::delivery::Output| -> Result<Option<Value>, ()> {
                        let (Some(core), Some(arrival)) = (weak.upgrade(), arrival.clone()) else { return Ok(None) };
                        if ticket.as_ref().is_some_and(|t| t.strong_count() == 0) || !(current() && valid() && admitted()) {
                            return Ok(None);
                        }
                        if filtered {
                            let id = format!("{}:{}", update.namespace(), update.item_id());
                            core.word_filter_took(source.as_str(), Some(&id), update.text());
                            return Ok(None);
                        }
                        let (current, admitted) = (current.clone(), admitted.clone());
                        let ticket = ticket.clone();
                        let guard: super::messages::Guard = Arc::new(move || {
                            ticket.as_ref().is_none_or(|t| t.strong_count() != 0) && current() && admitted()
                        });
                        let id = format!("{}:{}", update.namespace(), update.item_id());
                        let arrived = speech_update(update);
                        let received_ns = arrived.received_ns;
                        let mic_voice = voice_snapshot.lock().unwrap().take().map(|snapshot| super::messages::MicVoice { snapshot, update: arrived });
                        let voices = super::messages::Voices { session: update.namespace().to_owned(), speakers: update.speakers().to_vec(), voiced_ms, hint: hint.clone() };
                        let delivery = super::messages::RealtimeOutput { send: &*output, valid };
                        Ok(core.process_realtime(spec(source), update, id, guard, arrival, mic_voice, received_ns, voices, delivery))
                    })
                };
                Admission { publish, process, admitted, quiet, held }
            })
        };
        let on_error = {
            let weak = weak.clone();
            Arc::new(move |code: Code| {
                if let Some(core) = weak.upgrade() {
                    let mut state = core.realtime().state();
                    if state.generation[index(source)] == generation {
                        state.errors[index(source)] = Some(code.to_string());
                    }
                }
            })
        };
        let on_stopped = {
            let plan = plan.clone();
            let (weak, session) = (weak.clone(), session.clone());
            Box::new(move || {
                let Some(core) = weak.upgrade() else { return };
                if let Some(namespace) = session.namespace() {
                    core.discard_overlay_captions(source.as_str(), &namespace);
                }
                if let Some(plan) = plan {
                    plan.lock().unwrap_or_else(|e| e.into_inner()).ended();
                }
                // Delivery can finish before the session has reaped its child.
                // Wait here, outside the controller and plan locks.
                while session.caption_worker_stopping() {
                    std::thread::sleep(Duration::from_millis(10));
                }
                core.realtime_ended(source, generation);
            })
        };
        let delivery = Delivery::new(session.clone(), display, admit, on_error, on_stopped)
            .with_defer_final_publish({
                let weak = weak.clone();
                move |_| {
                    weak.upgrade().is_some_and(|core| {
                        core.active_project()
                            .is_some_and(|p| core.plugin_caption_branch(&p, source.as_str()).is_some())
                    })
                }
            });
        let Some(plan) = plan else { return delivery };
        delivery.with_hidden_held(move |update| {
            let Some(core) = weak.upgrade() else { return };
            let ticket = plan.lock().unwrap_or_else(|e| e.into_inner()).ticket(caption_plan::Node::FinalText);
            if current() && ticket.strong_count() > 0 {
                // Without a caption row there is no outcome to attach. Use the
                // same message-box notification as a held recorder line.
                let id = format!("{}:{}", update.namespace(), update.item_id());
                core.notify("transcription_mic", super::messages::held_line(update.text(), Some(&id)));
            }
        })
    }

    fn caption_current(&self, view: &CaptionView, ticket: &Option<std::sync::Weak<()>>, current: &Current, admitted: &Current) -> bool {
        view.delivery_epoch == self.delivery_epoch()
            && ticket.as_ref().is_none_or(|ticket| ticket.strong_count() > 0) && current() && admitted()
    }

    fn caption_allowed(&self, source: Source, state: &str, snapshot: &CaptionView) -> bool {
        state != "partial" || (snapshot.partial_log_epoch == Some(self.partial_log_epoch())
            && self.output_route(spec(source).caption_route()).on)
    }

    /// The bundled CED-Tiny sound-event classifier inside `_internal` (#386).
    pub const SOUND_EVENTS_MODEL: &str = "build/ced-tiny/model.onnx";

    pub(super) fn sound_observer(self: &Arc<Self>, current: super::messages::Guard) -> astarot_transcription::sound_events::Observer {
        use astarot_i18n::keys::config_page::experimental_features::items::sound_events as labels;
        use astarot_transcription::sound_events::{Observer, Sound};

        let weak = Arc::downgrade(self);
        let enabled = weak.clone();
        let capture = weak.clone();
        let model_path = crate::resources::locate(&self.config().environment().app_dir, Self::SOUND_EVENTS_MODEL);
        Observer::with_model(
            Arc::new(move || enabled.upgrade().is_some_and(|core| core.config().read(keys::EXPERIMENTAL_FEATURES).is_on("sound_events"))),
            Arc::new(move || capture.upgrade().map(|core| core.transcription().sound_epoch(core.delivery_epoch())).unwrap_or_default()),
            Arc::new(move |sound, heard_in| {
                let Some(core) = weak.upgrade() else { return };
                if !core.captions_take(spec(Source::Speaker).source()) {
                    return;
                }
                let (weak, current) = (weak.clone(), current.clone());
                core.draw_after_captions(Box::new(move || {
                    let Some(core) = weak.upgrade() else { return };
                    let valid = || !core.shutdown_requested() && current()
                        && core.transcription().sound_epoch(core.delivery_epoch()) == heard_in
                        && core.config().read(keys::EXPERIMENTAL_FEATURES).is_on("sound_events")
                        && core.captions_take(spec(Source::Speaker).source());
                    if !valid() {
                        return;
                    }
                    let key = match sound {
                        Sound::Applause => labels::APPLAUSE,
                        Sound::Laughter => labels::LAUGHTER,
                        Sound::Knock => labels::KNOCK,
                        Sound::Chime => labels::CHIME,
                        Sound::Music => labels::MUSIC,
                    };
                    let text = key.text_for(&core.config().read(keys::UI_LANGUAGE));
                    // A cue is never an utterance. Keep it out of translation, chat, TTS and the conversation log.
                    core.run(200, "/run/sound_event", json!({ "text": text }));
                    if core.config().read(keys::OVERLAY_LARGE_LOG) {
                        let message = super::messages::OverlayMessage {
                            message: Some(text.to_owned()), direction: "receive", transliteration_message: json!([]),
                            transliteration_translations: json!([]), ..Default::default()
                        };
                        let _ = core.show_overlay_log(false, &message, &|| valid() && core.config().read(keys::OVERLAY_LARGE_LOG));
                    }
                }));
            }),
            model_path,
        )
    }

    /// `publish` of `_startRealtime`: a caption row to the UI and the VR large log, drawn with
    /// the settings its update arrived with. The picture is queued for the caption worker (#861),
    /// so that this loop goes on reading the recognition's updates, and the row goes after it.
    #[allow(clippy::too_many_arguments)]
    fn publish_caption(
        self: &Arc<Self>,
        source: Source,
        generation: u64,
        payload: Value,
        current: Arc<dyn Fn() -> bool + Send + Sync>,
        admitted: Arc<dyn Fn() -> bool + Send + Sync>,
        session: &Session,
        snapshot: &CaptionView,
        caption: Option<std::sync::Weak<()>>,
    ) -> bool {
        let mut shown_payload = payload.clone();
        shown_payload["generation"] = json!(generation);
        if payload["state"] == "outcome" {
            // Settling a shown row outlives mute, stop and expiry.
            self.run(200, "/run/realtime_caption", shown_payload);
            return true;
        }
        let epoch = snapshot.delivery_epoch;
        let valid = || self.caption_current(snapshot, &caption, &current, &admitted);
        if !valid() {
            return false;
        }
        // Switching the route off clears pending partials separately (#1077). Skipping a
        // final here must leave its translation eligible if the route comes back on.
        let route = spec(source).caption_route();
        let state = payload["state"].as_str().unwrap_or("").to_string();
        let connection = payload["namespace"].as_str().unwrap_or("").to_string();
        let item = payload["item_id"].as_str().unwrap_or("").to_string();
        let mut caption_suppressed = payload.get("desktop_caption") == Some(&json!(false));
        let plugin_transformed = payload.get("caption_text").is_some()
            || payload.get("caption_original").is_some()
            || payload.get("caption_translated_text").is_some()
            || payload.get("caption_translations").is_some();
        let guard_branch = (state == "translated" && plugin_transformed)
            .then(|| self.take_realtime_caption_branch(&format!("{connection}:{item}")))
            .flatten();
        if state == "translated"
            && plugin_transformed
            && !caption_suppressed
            && guard_branch.as_ref().and_then(|b| b.delivery_guard()).is_none()
        {
            caption_suppressed = true;
            if let Some(obj) = shown_payload.as_object_mut() {
                for key in [
                    "caption_text",
                    "caption_original",
                    "caption_translated_text",
                    "caption_translations",
                ] {
                    obj.remove(key);
                }
            }
            shown_payload["desktop_caption"] = json!(false);
        }
        // Cleanup cannot remove partials received after it was queued. Keep
        // those updates on the desktop only while the subtitle route is off.
        if snapshot.allow_overlay && self.config().read(keys::OVERLAY_LARGE_LOG) && self.caption_allowed(source, &state, snapshot) {
            let namespace = if payload["streaming"] == true { format!("preview-{connection}") } else { connection.clone() };
            let expires = payload["expires_ns"].as_u64().unwrap_or(0);
            let revision = payload["revision"].as_u64().unwrap_or(0);
            let snapshot = snapshot.clone();
            let partial_of = (state == "partial").then(|| (source.as_str().to_string(), namespace.clone(), item.clone()));
            let (weak, session) = (Arc::downgrade(self), session.clone());
            let (current, admitted) = (current.clone(), admitted.clone());
            let caption = caption.clone();
            let draw_guard_branch = guard_branch.clone();
            let draw_state = state.clone();
            self.queue_overlay_caption(super::overlay::CaptionJob {
                partial_of,
                draw: Box::new(move || {
                    let Some(core) = weak.upgrade() else { return };
                    let effective_state = if caption_suppressed && draw_state == "translated" {
                        "discarded"
                    } else {
                        draw_state.as_str()
                    };
                    let live = core.output_route(route);
                    // Check the plan ticket before drawing a queued partial.
                    if effective_state == "partial" && caption.as_ref().is_some_and(|ticket| ticket.strong_count() == 0) {
                        return;
                    }
                    if effective_state != "discarded" && !live.on {
                        return;
                    }
                    // Hold the original plugin delivery guard across overlay drawing when this
                    // caption came through a caption plugin, so a rewire or disable stops stale
                    // queued draws.
                    let _plugin_guard = if let Some(branch) = &draw_guard_branch {
                        if effective_state == "discarded" {
                            None
                        } else {
                            let Some(guard) = branch.delivery_guard() else {
                                return;
                            };
                            Some(guard)
                        }
                    } else if plugin_transformed && effective_state != "discarded" {
                        return;
                    } else {
                        None
                    };
                    let still = || {
                        core.config().read(keys::OVERLAY_LARGE_LOG)
                            && (effective_state == "discarded" || (epoch == core.delivery_epoch()
                                && (effective_state != "partial" || snapshot.partial_log_epoch == Some(core.partial_log_epoch()))
                                && core.output_route(route).on
                                && current() && admitted() && session.is_current(&connection)
                                && astarot_transcription::realtime::delivery::monotonic_ns(Instant::now()) < expires))
                    };
                    let message = caption_message(source, &payload, &snapshot, live.translate);
                    let shown = core.show_overlay_caption(
                        source.as_str(),
                        &namespace,
                        &item,
                        effective_state,
                        revision,
                        &message,
                        &still,
                    );
                    // A failed caption is told like a failed output of a message (`_runMessageSink`
                    // "overlay_large"); the caption still reaches the UI and the final goes on.
                    if shown.is_err() && payload["streaming"] != true {
                        let id = format!("{namespace}:{item}");
                        core.output_failed("overlay_large", spec(source), Some(&id), &still, &mut Vec::new());
                    }
                }),
            });
        }
        if !valid() {
            return false;
        }
        // Hold the original caption plugin delivery guard across the UI notification so a rewire
        // or disable between `settle` and `/run/realtime_caption` cannot deliver stale plugin text.
        let _notify_guard = if state == "translated" && plugin_transformed && !caption_suppressed {
            match guard_branch.as_ref().and_then(|b| b.delivery_guard()) {
                Some(guard) => Some(guard),
                None => {
                    if let Some(obj) = shown_payload.as_object_mut() {
                        for key in [
                            "caption_text",
                            "caption_original",
                            "caption_translated_text",
                            "caption_translations",
                        ] {
                            obj.remove(key);
                        }
                    }
                    shown_payload["desktop_caption"] = json!(false);
                    None
                }
            }
        } else {
            None
        };
        // The window says which lines there are, and the workflow which of them are captions.
        if shown_payload.get("desktop_caption") != Some(&json!(false)) {
            shown_payload["desktop_caption"] = json!(self.captions_take(spec(source).source()));
        }
        self.run(200, "/run/realtime_caption", shown_payload);
        true
    }

    /// Optional Bearer key for an external realtime ASR server (ADR-013, ADR-030).
    /// Accepts a string (set), `null` / blank string (delete), or paired `{"url", "auth_key"}`
    /// to change URL and key together without hitting `CREDENTIAL_REENTRY_REQUIRED`.
    pub(crate) fn set_realtime_auth_key(
        self: &Arc<Self>,
        request: Result<crate::protocol::input::connections::SpeechRemoteAuthKey, crate::protocol::input::connections::SpeechRemoteAuthKeyError>,
    ) -> Reply {
        use crate::protocol::input::connections::{SpeechRemoteAuthKey, SpeechRemoteAuthKeyError};
        match request {
            Ok(SpeechRemoteAuthKey::UrlAndKey { url: raw_url, key }) => {
                let Some(normalized) = speechcpp::local_url(&raw_url) else {
                    return refused(400, UiErrorCode::RealtimeBaseUrlInvalid.as_str());
                };
                let vad = self.vad_available();
                let (configured, stored) = {
                    let _settings = self.realtime().settings_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let _cred = self.credential_lock.lock().unwrap();
                    let mut settings = self.realtime().state().settings.clone();
                    settings.base_url = normalized.clone();
                    if !self.expire_caption_permission(&settings) {
                        return refused(409, UiErrorCode::RealtimeSettingsInvalid.as_str());
                    }
                    {
                        let mut state = self.realtime().state();
                        for source in [Source::Mic, Source::Speaker] {
                            self.invalidate_locked(&mut state, source);
                        }
                        state.settings = settings.clone();
                    }
                    let _ = self.config().write(SETTINGS_KEY, settings);
                    apply_speech_remote_key(self.config(), REALTIME_ASR_SECRET, key.as_deref())
                };
                self.vad_available_since(vad);
                for source in [Source::Mic, Source::Speaker] {
                    self.publish_realtime_toggle(source, None);
                }
                ok(json!({ "url": normalized, "configured": configured, "stored": stored }))
            }
            Ok(SpeechRemoteAuthKey::KeyOnly(key)) => {
                let (configured, stored) = {
                    let _settings = self.realtime().settings_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let _cred = self.credential_lock.lock().unwrap();
                    let (configured, stored) = apply_speech_remote_key(self.config(), REALTIME_ASR_SECRET, key.as_deref());
                    let mut state = self.realtime().state();
                    if !state.settings.bundled() {
                        for source in [Source::Mic, Source::Speaker] {
                            self.invalidate_locked(&mut state, source);
                        }
                    }
                    (configured, stored)
                };
                for source in [Source::Mic, Source::Speaker] {
                    self.publish_realtime_toggle(source, None);
                }
                ok(json!({ "configured": configured, "stored": stored }))
            }
            Err(SpeechRemoteAuthKeyError::NonStringUrl) => refused(400, UiErrorCode::RealtimeBaseUrlInvalid.as_str()),
            Err(SpeechRemoteAuthKeyError::InvalidShapeOrKey) => refused(400, UiErrorCode::ValidationConfigValueInvalid.as_str()),
        }
    }

    pub(crate) fn delete_realtime_auth_key(self: &Arc<Self>) -> Reply {
        self.set_realtime_auth_key(Ok(crate::protocol::input::connections::SpeechRemoteAuthKey::KeyOnly(None)))
    }

    /// The end of a bundled ASR server (`_speechServerEnded` for "asr", and for Listening's own,
    /// #1242): sessions that used that run stop; a crash is told on the switch.
    pub(crate) fn asr_server_ended(self: &Arc<Self>, profile: Profile, run: Option<u64>, stopped: bool) {
        if stopped {
            self.refuse_resume_after_asr_stop(profile);
        }
        let Some(run) = run else { return };
        let affected = {
            let mut state = self.realtime().state();
            let mut affected = Vec::new();
            for source in [Source::Mic, Source::Speaker] {
                let i = index(source);
                if state.requested[i] && state.server_runs[i] == Some((state.generation[i], profile, run)) {
                    self.invalidate_locked(&mut state, source);
                    affected.push((source, state.generation[i]));
                }
            }
            affected
        };
        if affected.is_empty() {
            return;
        }
        let row = self.speech_servers().state()[profile.name()].clone();
        let reason = (row["state"] == "failed")
            .then(|| row["error_code"].as_str().unwrap_or(UiErrorCode::SpeechServerStartFailed.as_str()).to_string());
        for (source, generation) in affected {
            self.publish_realtime_toggle(source, reason.clone().map(|code| (generation, code)));
        }
    }
}

/// `_realtimeNotReady`: `details.reason` names the missing piece.
fn not_ready(source: Source, reason: &str) -> ErrorReply {
    let code = if source == Source::Mic { UiErrorCode::TranscriptionSendNotReady } else { UiErrorCode::TranscriptionReceiveNotReady };
    ErrorReply::new(code, json!(false)).details(json!({ "reason": reason }))
}

/// Why a start was refused: the code, and, when the model does not take the chosen language,
/// the languages it does take (#1225), so that the switch's answer can offer them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    code: String,
    languages: Option<Vec<String>>,
}

impl From<String> for Refusal {
    fn from(code: String) -> Self {
        Self { code, languages: None }
    }
}

impl From<&str> for Refusal {
    fn from(code: &str) -> Self {
        code.to_string().into()
    }
}

impl Refusal {
    /// The switch's answer: `details.reason`, and `details.languages` when known.
    fn not_ready(&self, source: Source) -> ErrorReply {
        let reply = not_ready(source, &self.code);
        match &self.languages {
            Some(languages) => reply.details(json!({ "reason": self.code, "languages": languages })),
            None => reply,
        }
    }
}

/// The status of a refused start: its row's for a refusal of the core's table (400 for a start the
/// settings do not allow, as `_startRealtime` answered a `ValueError` of the settings), 409 for any
/// other code, such as a server's, the session's or the capture's.
fn start_status(code: &str) -> u16 {
    match UiErrorCode::from_wire(code) {
        Some(known) if known.metadata().family == Family::Refusal => crate::errors::refusal_status(code),
        _ => 409,
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    if b.core.services().transcription.caption_plan {
        let core = Arc::clone(b.core);
        b.routes.on_success("/set/enable/transcription_send", Arc::new(move |data, result, send| {
            if data.get("reason").and_then(Value::as_str) == Some("settings_resume") {
                core.publish_mic_resume_reply(result, send);
            } else {
                send(result);
            }
        }));
    }
    // A session that follows the Device page starts again on its new choice (#1510).
    let following = Arc::downgrade(b.core);
    b.core.audio_devices().on_choice(Arc::new(move |source| {
        if let Some(core) = following.upgrade() {
            core.device_choice_changed(source);
        }
    }));
    let weak = Arc::downgrade(b.core);
    b.core.speech_servers().on_end(Arc::new(move |ended| {
        if ended.profile.recognizes()
            && let Some(core) = weak.upgrade()
        {
            core.asr_server_ended(ended.profile, ended.run, ended.stopped);
        }
    }));
    b.with("/get/data/realtime_asr_settings", OPEN, |core, _| core.get_realtime_settings());
    b.command("/set/data/realtime_asr_settings", OPEN, |core, settings| core.set_realtime_settings(settings));
    b.with("/get/data/realtime_asr_auth_key", OPEN, |core, _| speech_secret_status(core.config(), REALTIME_ASR_SECRET));
    b.command("/set/data/realtime_asr_auth_key", OPEN, |core, request| core.set_realtime_auth_key(request));
    b.with("/delete/data/realtime_asr_auth_key", OPEN, |core, _| core.delete_realtime_auth_key());
    b.command("/get/data/realtime_asr_endpoints", OPEN, |core, source| core.realtime_endpoints(source));
    b.with("/get/data/selectable_speaker_app_options", OPEN, |core, _| core.selectable_speaker_app_options());
    b.command("/get/data/realtime_asr_models", OPEN, |core, source| core.realtime_models(source));
    // The built-in VRChat terms as the app ships them (#792): the settings page lists them to be
    // changed or taken out. They are no secret, but the name holds "vocabulary" and is masked in
    // the log like the rest of the dictionary.
    b.with("/get/data/builtin_vocabulary", OPEN, |_, _| ok(json!({ "terms": speechcpp::vrchat_terms() })));
    b.with("/get/data/realtime_asr_state", OPEN, |core, _| ok(core.realtime_state()));
    b.command("/run/start_realtime_asr", OPEN, |core, start| core.start_realtime(start));
    // Answered as it arrives (`IMMEDIATE_ENDPOINTS`).
    b.command("/run/stop_realtime_asr", OPEN, |core, source| core.stop_realtime(source));
}

/// Only the settings used to draw a row. A preview never captures a
/// message plan, translation engine, voice settings or chatbox order.
#[derive(Clone)]
struct CaptionView {
    allow_overlay: bool,
    delivery_epoch: u64,
    partial_log_epoch: Option<u64>,
    source_language: Option<String>,
    target_languages: Vec<String>,
    translation_enabled: bool,
    overlay_only_translated: bool,
}

impl CaptionView {
    fn capture(core: &Core, source: Source, language: Option<String>) -> Self {
        let epoch = core.partial_log_epoch();
        let _guard = core.language_lock.lock().unwrap();
        let spec = spec(source);
        let inputs = core.delivery_inputs(spec.source());
        let (from, to) = if spec.multi_target { (&inputs.your, &inputs.target) } else { (&inputs.target, &inputs.your) };
        let config = core.config();
        let on = spec.caption_route().is_none_or(|route| inputs.routes.get(route).on) && config.read(keys::OVERLAY_LARGE_LOG);
        Self {
            // Previews have no speaker evidence. Keep them on the desktop.
            allow_overlay: source != Source::Mic || !core.own_voice_on(),
            delivery_epoch: inputs.epoch,
            partial_log_epoch: on.then_some(epoch),
            source_language: language.or_else(|| from.first().map(|first| first.language.clone())),
            target_languages: to.enabled().map(|(_, choice)| choice.language.clone()).collect(),
            translation_enabled: inputs.available && config.read(keys::ENABLE_TRANSLATION),
            overlay_only_translated: config.read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES),
        }
    }

    fn from(snapshot: &Snapshot, allow_overlay: bool) -> Self {
        Self {
            allow_overlay,
            delivery_epoch: snapshot.delivery_epoch,
            partial_log_epoch: snapshot.partial_log_epoch,
            source_language: snapshot.source_language.clone(),
            target_languages: snapshot.target_languages(),
            translation_enabled: snapshot.translation_enabled,
            overlay_only_translated: snapshot.overlay_only_translated,
        }
    }
}

/// The VR large log's view of a caption (`publishRealtimeCaptionOverlay`): the original's
/// language, the names of the translations and "only the translations" come from the snapshot
/// the caption's update arrived with, not from the settings when it is drawn (decision 80).
/// The destinations are the targets for the microphone and the own languages for the speaker.
fn caption_message(source: Source, payload: &Value, snapshot: &CaptionView, translate: bool) -> super::messages::OverlayMessage {
    // The other party's subtitles without their route's translation show the original alone (#1077).
    let translated = !snapshot.translation_enabled || translate;
    let rows = if translated {
        payload
            .get("caption_translations")
            .and_then(Value::as_array)
            .or_else(|| payload["translations"].as_array())
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let original = payload
        .get("caption_original")
        .cloned()
        .or_else(|| {
            payload
                .get("caption_text")
                .and_then(Value::as_str)
                .map(|text| json!({ "message": text, "transliteration": [] }))
        })
        .or_else(|| payload.get("original").cloned())
        .unwrap_or_else(|| json!({ "message": payload["text"], "transliteration": [] }));
    let redraw_until = (payload["state"] == "partial").then(|| {
        // Preserve the original deadline, including time spent in the queue.
        let now = Instant::now();
        let elapsed = astarot_transcription::realtime::delivery::monotonic_ns(now);
        let expires = payload["expires_ns"].as_u64().unwrap_or(0);
        now + Duration::from_nanos(expires.saturating_sub(elapsed))
    });
    super::messages::OverlayMessage {
        log: super::messages::OverlayLog::Large,
        kind: "",
        direction: if source == Source::Speaker { "receive" } else { "send" },
        message: Some(if payload["streaming"] == true && payload["state"] == "partial" {
            format!("… {}", original["message"].as_str().unwrap_or(""))
        } else {
            original["message"].as_str().unwrap_or("").to_string()
        }),
        source_language: snapshot.source_language.clone(),
        translations: rows.iter().map(|row| row["message"].as_str().unwrap_or("").to_string()).collect(),
        languages: Value::Null,
        transliteration_message: original["transliteration"].clone(),
        transliteration_translations: Value::Array(rows.iter().map(|row| row["transliteration"].clone()).collect()),
        // The labels of a final and of its translation (#447); a partial has none.
        speakers: payload["speakers"]
            .as_array()
            .map(|labels| labels.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default(),
        session: payload["namespace"].as_str().map(str::to_string),
        only_translated: snapshot.overlay_only_translated && translated,
        redraw_until,
        target_languages: snapshot.target_languages.clone(),
    }
}

/// A realtime final as speech sees it (`TranscriptUpdate`), on speech's clock.
fn speech_update(update: &FinalTranscript) -> astarot_tts::message_hook::TranscriptUpdate {
    let now = astarot_tts::clock::monotonic_ns();
    let age = i64::try_from(update.received().elapsed().as_nanos()).unwrap_or(i64::MAX);
    astarot_tts::message_hook::TranscriptUpdate {
        source: update.source().to_string(),
        is_final: true,
        state: "final".into(),
        namespace: update.namespace().to_owned(),
        item_id: update.item_id().to_owned(),
        text: update.text().to_owned(),
        revision: i64::try_from(update.revision()).unwrap_or(i64::MAX),
        received_ns: now.saturating_sub(age),
    }
}

/// The vocabulary hint a session gives its model, which proxy conversation screens the session's
/// listening finals against (#1508, #1561): the prompt it sends (`speechcpp::prompt_text`), or
/// every keyword it sends by its written form, as the prompt's 300 characters do not cap them, and
/// nothing when the model takes neither.
fn given_hint(options: &Options) -> String {
    let request = speechcpp::request_options(&options.model.options, &options.vocabulary);
    if let Some(prompt) = request.get("prompt").and_then(Value::as_str) {
        prompt.to_owned()
    } else if request.contains_key("keywords") {
        options.vocabulary.iter().map(|term| speechcpp::written_form(term)).collect::<Vec<_>>().join("、")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod receivers;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_events_follow_the_switch_caption_route_and_current_capture() {
        use crate::common::{Ui, net::eventually};
        use astarot_transcription::sound_events::Sound;
        let ui = Ui::start();
        ui.ready();
        let core = ui.backend.core();
        let observer = core.sound_observer(Arc::new(|| true));
        let send = |observer: &astarot_transcription::sound_events::Observer, sound: Sound| {
            (observer.show)(sound, (observer.epoch)());
            let queued = core.overlay_captions_queued();
            eventually("sound cue processed", || core.overlay_captions_drawn(queued));
        };
        let cues = || ui.on(0, "/run/sound_event");
        assert!(!(observer.enabled)());
        send(&observer, Sound::Knock);
        ui.ok("/set/data/experimental_features", Some(json!({"sound_events": true})));
        assert!((observer.enabled)());
        ui.ok("/set/data/route_switches", Some(json!({"speaker_caption":{"on":false}})));
        send(&observer, Sound::Knock);
        ui.ok("/set/data/route_switches", Some(json!({"speaker_caption":{"on":true}})));
        send(&core.sound_observer(Arc::new(|| false)), Sound::Knock);
        assert!(cues().is_empty());
        core.config().set("UI_LANGUAGE", json!("ja")).unwrap();
        send(&observer, Sound::Knock);
        send(&observer, Sound::Laughter);
        send(&observer, Sound::Music);
        let texts: Vec<_> = cues().into_iter().map(|e| e["result"]["text"].as_str().unwrap_or("").to_owned()).collect();
        assert_eq!(texts, ["[ノック]", "[笑い声]", "[音楽]"]);
        let old = (observer.epoch)();
        ui.ok("/set/data/experimental_features", Some(json!({"sound_events": false})));
        ui.ok("/set/data/experimental_features", Some(json!({"sound_events": true})));
        assert_ne!(old, (observer.epoch)());
        (observer.show)(Sound::Knock, old);
        let old = (observer.epoch)();
        core.transcription().revoke(Source::Speaker);
        (observer.show)(Sound::Knock, old);
        let queued = core.overlay_captions_queued();
        eventually("stale cues processed", || core.overlay_captions_drawn(queued));
        assert_eq!(cues().len(), 3);
        ui.ok("/set/data/experimental_features", Some(json!({"sound_events": false})));
        send(&observer, Sound::Knock);
        assert_eq!(cues().len(), 3);
        assert!(ui.on(0, "/run/transcription_receive_speaker_message").is_empty());
        ui.stop();
    }

    #[test]
    fn a_stale_on_cannot_allow_settings_to_resume_the_mic_after_a_permission_change() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        let mic = Source::Mic;
        let i = index(mic);
        let queued = TranscriptionOn {
            settings_resume: false,
            generation: RealtimeGeneration::At(core.realtime().state().generation[i]),
            mute_sync_losses: None,
        };
        assert!(core.set_caption_permission(&core.caption_permission(), false));
        let current = RealtimeGeneration::At(core.realtime().state().generation[i]);
        assert_eq!(core.set_enable_transcription(mic, queued), Reply::error(not_ready(mic, UiErrorCode::RealtimeStaleStart.as_str())));
        assert!(core.realtime().state().manual_mic_start);
        let resume = TranscriptionOn { settings_resume: true, generation: current, ..queued };
        assert_eq!(core.set_enable_transcription(mic, resume), ok(json!(false)));
        assert!(core.realtime().state().manual_mic_start);
        assert!(!core.realtime().state().requested[i]);
    }

    #[test]
    fn a_late_settings_resume_cannot_reverse_the_pages_newer_notice() {
        for planned in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let services = super::super::Services::default().with(|s| s.transcription.caption_plan = planned);
            let core = super::super::test_support::core(dir.path(), services);
            let routes = super::super::routes(&core);
            core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
            let resume = TranscriptionOn { settings_resume: true, generation: RealtimeGeneration::Unstamped, mute_sync_losses: Some(1) };
            for running in [true, false] {
                let stale = core.set_enable_transcription(Source::Mic, resume);
                assert_eq!(stale.result, json!(!running));
                // Pause the worker between the handler and the answer. The page
                // starts (then fails) on its own key and publishes first.
                core.realtime().state().requested[0] = running;
                core.publish_realtime_toggle(Source::Mic, None);
                let replies = std::cell::RefCell::new(Vec::new());
                routes.publish(Some("/set/enable/transcription_send"), stale.status,
                    &json!({"reason":"settings_resume"}), &stale.result,
                    |value| replies.borrow_mut().push(value.clone()));
                assert_eq!(replies.into_inner(), [json!(if planned { running } else { !running })]);
                assert_eq!(core.realtime().state().requested[0], running);
            }
        }
    }

    // #1999: a start on Settings' page turns its session on (`requested`) before it counts as Mic
    // input's start (`mic_started`), so Settings' resume that comes between, on its own lock key,
    // is declined with the count from before. It answered `false`, and the window then showed
    // Mic input off while its session ran: the page's start told the switch nothing more, as it
    // had shown on already. Nothing outside stops the page's start there, so the test sets the
    // state it leaves, and sends the resume with the count of a loss since Mic input last started.
    // The answer is what the switch shows, read under the lock that tells it: read apart, the
    // page's start could turn its session on in between and fail later, and the switch, which
    // still showed off, heard nothing of it. A restart on the Device page's choice keeps the
    // switch on until its new session has started or failed, and tells the outcome itself.
    #[test]
    fn a_declined_resume_answers_what_the_switch_shows() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        assert!(core.realtime_toggles(Source::Mic));
        let resume = TranscriptionOn { settings_resume: true, generation: RealtimeGeneration::Unstamped, mute_sync_losses: Some(1) };
        let generation = core.realtime().state().generation[0];

        // No session runs: the resume starts nothing and answers off.
        assert_eq!(core.set_enable_transcription(Source::Mic, resume).result, json!(false));
        assert_eq!(core.realtime().state().generation[0], generation, "the resume started a session");

        // The page's session runs: the resume still starts nothing, and answers on.
        core.realtime().state().requested[0] = true;
        assert_eq!(core.set_enable_transcription(Source::Mic, resume).result, json!(true), "the switch said off while the session ran");
        assert_eq!(core.realtime().state().generation[0], generation, "the resume started a session");

        // A restart has stopped the old session and not placed the new one yet: the switch stays
        // on, and so does the answer.
        core.realtime().state().requested[0] = false;
        core.realtime().toggle().restarting[0] = true;
        assert_eq!(core.set_enable_transcription(Source::Mic, resume).result, json!(true), "the answer said off while the switch showed on");
        assert!(core.realtime().toggle().shown[0]);
        core.realtime().toggle().restarting[0] = false;
    }

    // #1971: a realtime session's start turns the recorder's switch setting off while the session
    // runs, and the switch shows on: the memories count the session as the switch on.
    #[test]
    fn a_realtime_session_counts_as_its_switch_on() {
        let dir = tempfile::tempdir().unwrap();
        let machine = super::super::resource_budget::Machine { gpu: Some(8 << 30), ram: Some(32 << 30) };
        let core = super::super::test_support::core_on(dir.path(), machine);
        let on = || super::super::test_support::resource_outlook(&core).on;
        assert_eq!(on()[1..3], [false, false]);
        core.realtime().state().requested[0] = true;
        assert_eq!(on()[1..3], [true, false], "Mic input's session");
        core.realtime().state().requested = [false, true];
        assert_eq!(on()[1..3], [false, true], "Listening's session");
        core.realtime().state().requested[1] = false;
        // A session that has ended, failed or is stopping is not counted: the switch shows off,
        // though the session is still asked for until its source is stopped.
        let session = place_session(&core, Source::Mic);
        assert_eq!(on()[1], true, "a session placed and starting");
        assert!(session.close(std::time::Duration::from_secs(3)));
        assert!(core.realtime().state().requested[0]);
        assert_eq!(on()[1], false, "a session that has ended");
        assert!(!core.realtime_listening(Source::Mic));
        assert!(!core.realtime_requested(Source::Mic));
        assert!(!core.realtime_uses_bundled_server());
        core.stop_realtime(Some(RealtimeSource(Source::Mic)));
    }

    // #1971: Settings' start and the restart on a device change ask for the devices and the
    // server's models, and let the previous session go, before they place their own session: the
    // memories count the session as its switch on meanwhile, as the switch's own start does. The
    // test holds each start where it asks for the devices.
    #[test]
    fn a_session_counts_as_its_switch_on_while_it_is_started() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let machine = super::super::resource_budget::Machine { gpu: Some(8 << 30), ram: Some(32 << 30) };
        let held = Arc::new(AtomicBool::new(false));
        let (asked, asked_rx) = std::sync::mpsc::channel();
        let (let_go, let_go_rx) = std::sync::mpsc::channel::<()>();
        let let_go_rx = Mutex::new(let_go_rx);
        let mut services = super::super::Services { machine_memory: Arc::new(move || machine), ..super::super::Services::default() };
        let hold = Arc::clone(&held);
        services.transcription.capture = Arc::new(move |_| {
            if hold.swap(false, Ordering::SeqCst) {
                asked.send(()).unwrap();
                let _ = let_go_rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
            }
            Arc::new(astarot_test_fakes::transcription_capture::FakeCapture::new()) as Arc<dyn CapturePlatform>
        });
        let core = super::super::test_support::core(dir.path(), services);
        // On, and listening through the bundled server whatever the engine.
        let on = || {
            let on = super::super::test_support::resource_outlook(&core).on[1];
            assert_eq!(core.realtime_session_counted(Source::Mic), on, "a session's switch on listens through the server");
            on
        };
        assert!(!on());

        // Settings' start, refused once it goes on: no server is there to ask.
        let generation = core.realtime().state().generation[0];
        held.store(true, Ordering::SeqCst);
        let start = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.start_realtime(Some(RealtimeStart { source: Source::Mic, generation: RealtimeGeneration::At(generation) })).status
        });
        asked_rx.recv_timeout(Duration::from_secs(10)).expect("the start asked for the devices");
        assert!(on(), "Settings' start while it is prepared");
        let_go.send(()).unwrap();
        assert_ne!(start.join().unwrap(), 200, "a start with no server");
        assert!(!on(), "a start that was refused");

        // The restart lets the running session go first, and fails too.
        let _session = place_session(&core, Source::Mic);
        assert!(on());
        held.store(true, Ordering::SeqCst);
        let restart = std::thread::spawn({
            let core = Arc::clone(&core);
            move || {
                let microphone = core.microphone.recognition(Source::Mic).unwrap();
                core.restart_realtime(Source::Mic, None, &microphone);
            }
        });
        asked_rx.recv_timeout(Duration::from_secs(10)).expect("the restart asked for the devices");
        assert!(!core.realtime().state().requested[0], "the restart let the old session go");
        assert!(on(), "a restart while it is prepared");
        let_go.send(()).unwrap();
        restart.join().unwrap();
        assert!(!on(), "a restart that failed");
        core.stop_realtime(Some(RealtimeSource(Source::Mic)));

        // The main switch, where it starts a session instead of the recorder.
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        assert!(core.realtime_toggles(Source::Mic));
        held.store(true, Ordering::SeqCst);
        let switch = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.set_enable_transcription(Source::Mic, TranscriptionOn { settings_resume: false, generation: RealtimeGeneration::Unstamped, mute_sync_losses: None }).status
        });
        asked_rx.recv_timeout(Duration::from_secs(10)).expect("the switch's start asked for the devices");
        assert!(on(), "the switch's start of a session while it is prepared");
        let_go.send(()).unwrap();
        switch.join().unwrap();
        assert!(!on(), "a switch's start that failed");
    }

    // #1971: the memories count the bundled server a session listens through, which a save of the
    // settings since does not move: Listening's own, its model taken away since, keeps the two
    // sources apart.
    #[test]
    fn a_session_counts_the_server_it_listens_through() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core_on(dir.path(), super::super::resource_budget::Machine { gpu: Some(8 << 30), ram: Some(32 << 30) });
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        let apart = || super::super::test_support::resource_outlook(&core).recognition_apart;
        assert_eq!(core.realtime_server(Source::Speaker), None);
        assert!(!apart(), "no model of its own saved: Mic input's server");
        let _session = place_session(&core, Source::Speaker);
        assert_eq!(core.realtime_server(Source::Speaker), None, "a session whose start found no server yet");
        let run = |generation: u64| core.realtime().state().server_runs[1] = Some((generation, Profile::AsrListening, 7));
        let generation = core.realtime().state().generation[1];
        run(generation);
        assert_eq!(core.realtime_server(Source::Speaker), Some(Profile::AsrListening));
        assert!(apart(), "on Listening's own server");
        run(generation - 1);
        assert_eq!(core.realtime_server(Source::Speaker), None, "the run of an earlier start");
        run(generation);
        core.realtime().state().requested[1] = false;
        assert_eq!(core.realtime_server(Source::Speaker), None, "a session that ended");
        assert!(!apart());
    }

    // #1999: a switch ON that found Mic input's session running started nothing. Coming between a
    // loss's count and the loss's stop of the session, it answered on, and the loss then stopped
    // the session: it does not count as Mic input's start, so Settings' resume stays declined. The
    // test sets the state of a running session and sends the ON with the count of the loss.
    #[test]
    fn a_switch_on_that_found_the_session_running_does_not_count_as_a_start() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        assert!(core.realtime_toggles(Source::Mic));
        let generation = core.realtime().state().generation[0];
        core.realtime().state().requested[0] = true;
        let on = TranscriptionOn { settings_resume: false, generation: RealtimeGeneration::Unstamped, mute_sync_losses: Some(1) };
        assert_eq!(core.set_enable_transcription(Source::Mic, on).result, json!(true));
        assert_eq!(core.realtime().state().generation[0], generation, "the ON started a session");
        assert!(core.transcription().resume_declined(Source::Mic, true, 1), "the ON that found the session running counted as a start");
        core.realtime().state().requested[0] = false;
    }

    #[test]
    fn the_hint_a_session_gives_is_the_one_its_model_takes() {
        // #1508, #1561: proxy conversation screens a listening final against the vocabulary its
        // session gave the model. A model that takes neither a prompt nor keywords is given none.
        let options = |takes: &[&str], terms: &[&str]| Options {
            base_url: String::new(),
            model: speechcpp::Model {
                id: "m".into(),
                languages: vec!["ja".into()],
                accepts_language: true,
                detects_language: false,
                options: takes.iter().map(|name| name.to_string()).collect(),
            },
            language: "ja".into(),
            vocabulary: terms.iter().map(|term| term.to_string()).collect(),
            silence_duration_ms: None,
            vad_threshold_percent: None,
            diarizes: false,
            limits: astarot_transcription::realtime::session::Limits::default(),
            diagnostics: None,
        };
        assert_eq!(given_hint(&options(&["prompt"], &["猫=ねこ", "集会"])), "VRChat用語: 猫、集会");
        assert_eq!(given_hint(&options(&["keywords"], &["猫=ねこ", "集会"])), "猫、集会");
        assert_eq!(given_hint(&options(&["language"], &["猫=ねこ", "集会"])), "");
        assert_eq!(given_hint(&options(&["prompt"], &[])), "");
        assert_eq!(given_hint(&options(&["keywords"], &[])), "");
        // The prompt stops at 300 characters; every keyword is sent.
        let many: Vec<String> = (0..120).map(|i| format!("用語{i:03}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(!given_hint(&options(&["prompt"], &many)).contains("用語119"));
        assert!(given_hint(&options(&["keywords"], &many)).contains("用語119"));
    }

    #[test]
    fn a_same_name_microphone_must_have_the_selected_identity() {
        let mut device = Device {
            name: "Headset".into(), node_name: Some("usb".into()), object_serial: Some(11),
            endpoint_id: Some("7:11:usb".into()), ..Device::default()
        };
        let listed = |cookie, serial, name: &str| [(Endpoint {
            cookie, serial, name: name.into(), media_class: "Audio/Source".into()
        }, "Headset".into())];
        assert!(endpoint_of_device(&listed(7, 11, "usb"), &device).is_some());
        assert_eq!(endpoint_of_device(&listed(7, 12, "usb"), &device), None);
        assert_eq!(endpoint_of_device(&listed(8, 11, "usb"), &device), None);
        // Duplicate node.name entries are ambiguous and must not bind.
        let dup = [listed(7, 11, "usb")[0].clone(), listed(7, 12, "usb")[0].clone()];
        assert_eq!(endpoint_of_device(&dup, &device), None);
        device.node_name = None;
        device.is_loopback = Some(false);
        device.endpoint_id = Some("{a}".into());
        let windows = |id| listed(1, 0, &astarot_audio_routing::naming::microphone_identity(id, "Headset"));
        assert!(endpoint_of_device(&windows("{a}"), &device).is_some());
        assert_eq!(endpoint_of_device(&windows("{b}"), &device), None);
    }

    #[test]
    fn a_same_name_sink_on_another_server_or_with_a_new_serial_is_not_the_chosen_monitor() {
        let device = Device {
            node_name: Some("alsa:usb".into()), object_serial: Some(11), is_loopback: Some(true),
            endpoint_id: Some("7:11:alsa:usb".into()), ..Device::default()
        };
        let listed = |cookie, serial| [(Endpoint { cookie, serial, name: "alsa:usb".into(), media_class: "Audio/Sink".into() }, "USB".into())];
        assert_eq!(endpoint_of_device(&listed(7, 11), &device), Some(listed(7, 11)[0].0.clone()));
        assert_eq!(endpoint_of_device(&listed(7, 12), &device), None);
        assert_eq!(endpoint_of_device(&listed(8, 11), &device), None);
    }

    #[test]
    fn a_device_page_row_finds_its_endpoint_by_node_on_linux_and_by_name_on_windows() {
        // #1510: the captions open the device the Device page chose. A Linux row names its PipeWire
        // node; a Windows row is listed under the endpoint's name, a speaker's with " [Loopback]".
        let endpoint = |name: &str, class: &str| Endpoint { cookie: 7, serial: 1, name: name.into(), media_class: class.into() };
        let linux = vec![
            (endpoint("alsa_input.usb", "Audio/Source"), "USB Microphone".to_string()),
            (endpoint("alsa_input.pci", "Audio/Source"), "Built-in Audio".to_string()),
        ];
        let row = Device { name: "USB Microphone".into(), node_name: Some("alsa_input.usb".into()), ..Device::default() };
        assert_eq!(endpoint_of_device(&linux, &row), Some(linux[0].0.clone()));
        let gone = Device { node_name: Some("alsa_input.gone".into()), ..row.clone() };
        assert_eq!(endpoint_of_device(&linux, &gone), None, "a node is never guessed from its name");
        let windows = vec![
            (endpoint("[\"Windows WASAPI\", \"Headset\"]", "Audio/Sink"), "Headset".to_string()),
            (endpoint("[\"Windows WASAPI\", \"Speakers\"]", "Audio/Sink"), "Speakers".to_string()),
        ];
        let speaker = Device { name: format!("Headset{LOOPBACK_SUFFIX}"), endpoint_id: Some("{0.0.0}".into()), ..Device::default() };
        assert_eq!(endpoint_of_device(&windows, &speaker), Some(windows[0].0.clone()));
        let twice = vec![windows[0].clone(), (endpoint("other", "Audio/Sink"), "Headset".to_string())];
        assert_eq!(endpoint_of_device(&twice, &speaker), None, "two endpoints under one name are not told apart");
        assert_eq!(endpoint_of_device(&windows, &Device { name: "Monitor".into(), ..Device::default() }), None);
    }

    /// Japanese to English and German (slot 2 off), as a final might have arrived with.
    fn arrived_with(multi_target: bool, only_translated: bool) -> Snapshot {
        use crate::config::{SettingValue, TargetLanguages};
        let slot = |language: &str, enable: bool| json!({ "language": language, "country": "", "enable": enable });
        // Three slots each, as a tab's target languages have them.
        let slots = |slots: Value| TargetLanguages::from_stored(&json!({ "1": slots })).tab("1").clone();
        Snapshot {
            language_revision: 0,
            delivery_epoch: 0,
            partial_log_epoch: Some(0),
            tab: "1".into(),
            source_language: Some("Japanese".into()),
            your: slots(json!({ "1": slot("Japanese", true), "2": slot("French", true), "3": slot("Korean", false) })),
            target: slots(json!({ "1": slot("English", true), "2": slot("Korean", false), "3": slot("German", true) })),
            translation_enabled: true,
            engine: "DeepL_API".into(),
            weight: String::new(),
            hiragana: false,
            romaji: false,
            send_only_translated: false,
            overlay_only_translated: only_translated,
            format_parts: crate::config::SettingValue::from_stored(&Value::Null),
            multi_target,
            history_generation: 0,
            custom_instructions: None,
        }
    }

    #[test]
    fn a_partial_admitted_while_off_stays_off_when_published_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        core.config().write(keys::OVERLAY_LARGE_LOG, true).unwrap();
        let route = |on: bool| core.config().set("ROUTE_SWITCHES", json!({"speaker_caption": {"on": on}})).unwrap();
        route(false);
        let arrival = CaptionView::capture(&core, Source::Speaker, None);
        route(true);
        assert!(!core.caption_allowed(Source::Speaker, "partial", &arrival));
        assert!(core.caption_allowed(Source::Speaker, "final", &arrival));
        assert!(core.caption_allowed(Source::Speaker, "translated", &arrival));
        let next = CaptionView::capture(&core, Source::Speaker, None);
        assert!(core.caption_allowed(Source::Speaker, "partial", &next));
        route(false);
        assert!(!core.caption_allowed(Source::Speaker, "partial", &next));
    }

    #[test]
    fn only_partials_keep_the_original_deadline_for_later_redraws() {
        let snapshot = arrived_with(false, false);
        let deadline = Instant::now() + Duration::from_secs(60);
        let expires = astarot_transcription::realtime::delivery::monotonic_ns(deadline);
        for state in ["partial", "final", "translated"] {
            let payload = json!({ "state": state, "expires_ns": expires, "text": "hello" });
            let message = caption_message(Source::Speaker, &payload, &CaptionView::from(&snapshot, true), true);
            assert_eq!(message.redraw_until, (state == "partial").then_some(deadline));
        }
    }

    #[test]
    fn a_caption_is_drawn_with_the_settings_its_utterance_arrived_with() {
        // Decision 80: the large log names the translations by the destinations the final was
        // translated to, so that none is dropped or named after a language chosen later.
        let translated = json!({
            "state": "translated",
            "original": { "message": "こんにちは", "transliteration": [] },
            "translations": [{ "message": "Hello", "transliteration": [] }, { "message": "Hallo", "transliteration": [] }],
            "speakers": [],
        });
        let mic = caption_message(Source::Mic, &translated, &CaptionView::from(&arrived_with(true, false), true), true);
        assert_eq!(mic.target_languages, ["English", "German"]);
        assert_eq!((mic.source_language.as_deref(), mic.only_translated, mic.direction), (Some("Japanese"), false, "send"));
        assert_eq!(mic.translations, ["Hello", "Hallo"]);

        // The speaker's destinations are the own languages; "only the translations" is the one
        // the utterance arrived with.
        let speaker = caption_message(Source::Speaker, &translated, &CaptionView::from(&arrived_with(false, true), true), true);
        assert_eq!(speaker.target_languages, ["Japanese", "French"]);
        assert!(speaker.only_translated && speaker.direction == "receive");

        // A final shown before its translation has the recognised text only.
        let final_ = json!({ "state": "final", "text": "こんにちは", "translations": [] });
        let shown = caption_message(Source::Mic, &final_, &CaptionView::from(&arrived_with(true, false), true), true);
        assert_eq!((shown.message.as_deref(), shown.translations.len()), (Some("こんにちは"), 0));
    }

    // #1154: the launch starts what the switches would start now, each server once, Mic input's
    // first, and nothing for an external server.
    #[test]
    fn the_launch_starts_the_servers_the_switches_would_start() {
        let apart = [Profile::Asr, Profile::AsrListening];
        let shared = [Profile::Asr, Profile::Asr];
        // Realtime recognition (Linux, or the local engine on Windows) uses a server whatever the VAD.
        assert_eq!(launch_servers(true, [true; 2], [false, false], apart), apart);
        assert_eq!(launch_servers(true, [true; 2], [false, false], shared), [Profile::Asr]);
        // Another engine on Windows uses one only for a recording's VAD (decision 84).
        assert_eq!(launch_servers(true, [false; 2], [false, false], apart), []);
        assert_eq!(launch_servers(true, [false; 2], [false, true], apart), [Profile::AsrListening]);
        assert_eq!(launch_servers(true, [false; 2], [true, true], shared), [Profile::Asr]);
        // An external server is the user's to start.
        assert_eq!(launch_servers(false, [true; 2], [true, true], apart), []);
    }

    #[test]
    fn asr_servers_at_launch_skips_unselected_and_refused_engines_and_inactive_vad() {
        use crate::controller::messages::plan::runtimes::OWN_RUNTIME;
        use crate::controller::test_support::core_for;

        let configure_apart = |core: &Arc<Core>| {
            let mut servers = core.config().read(keys::SPEECH_SERVER_SETTINGS);
            *servers.file_mut(Profile::Asr, "model").unwrap() = "mic.gguf".into();
            *servers.file_mut(Profile::Asr, "vad_model").unwrap() = "vad.gguf".into();
            *servers.file_mut(Profile::Asr, "listening_model").unwrap() = "listen.gguf".into();
            core.config().write(keys::SPEECH_SERVER_SETTINGS, servers).unwrap();
        };

        let dir = tempfile::tempdir().unwrap();
        let linux = core_for(dir.path(), Platform::Linux);
        configure_apart(&linux);
        linux.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, None).unwrap();
        linux.config().write(keys::MIC_ENABLE_VAD, true).unwrap();
        linux.config().write(keys::SPEAKER_ENABLE_VAD, true).unwrap();
        assert_eq!(linux.asr_servers_at_launch(), Vec::<Profile>::new());

        linux.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("SpeechCpp".into())).unwrap();
        assert_eq!(linux.asr_servers_at_launch(), vec![Profile::Asr, Profile::AsrListening]);

        let mut plan = linux.default_project().duplicate("Refused mic".into());
        for (id, kind) in [("asr.mic", "core.asr.groq"), ("asr.speaker", "core.asr.speechcpp")] {
            let node = plan.graph.nodes.iter_mut().find(|node| node.id == id).unwrap();
            (node.kind, node.version) = (kind.into(), OWN_RUNTIME);
        }
        let saved = linux.save_project(plan).unwrap();
        assert!(linux.select_project(saved, linux.delivery_epoch()));
        assert_eq!(linux.asr_servers_at_launch(), vec![Profile::AsrListening]);

        let win_dir = tempfile::tempdir().unwrap();
        let windows = core_for(win_dir.path(), Platform::Windows);
        configure_apart(&windows);
        windows.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, None).unwrap();
        windows.config().write(keys::MIC_ENABLE_VAD, true).unwrap();
        windows.config().write(keys::SPEAKER_ENABLE_VAD, true).unwrap();
        assert_eq!(windows.asr_servers_at_launch(), Vec::<Profile>::new());

        windows.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("OpenAI_Whisper".into())).unwrap();
        windows.config().write(keys::SPEAKER_ENABLE_VAD, false).unwrap();
        assert_eq!(windows.asr_servers_at_launch(), vec![Profile::Asr]);

        let mut win_plan = windows.default_project().duplicate("Speaker local".into());
        for (id, kind) in [("asr.mic", "core.asr.openai"), ("asr.speaker", "core.asr.speechcpp")] {
            let node = win_plan.graph.nodes.iter_mut().find(|node| node.id == id).unwrap();
            (node.kind, node.version) = (kind.into(), OWN_RUNTIME);
        }
        let saved_win = windows.save_project(win_plan).unwrap();
        assert!(windows.select_project(saved_win, windows.delivery_epoch()));
        windows.config().write(keys::MIC_ENABLE_VAD, false).unwrap();
        assert_eq!(windows.asr_servers_at_launch(), vec![Profile::AsrListening]);
    }

    struct Silent;

    impl crate::dispatch::Output for Silent {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    #[test]
    fn a_failed_device_worker_stops_the_source_that_would_keep_the_old_input() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let _session = place_session(&core, Source::Mic);
        assert!(input(&core.realtime().state().settings, Source::Mic).follow_devices);
        core.device_follow_failed(Source::Mic);
        assert!(!core.realtime_session_on(Source::Mic));
        assert_eq!(core.realtime().state().errors[0].as_deref(), Some(Code::RealtimeStartFailed.as_str()));
    }

    #[test]
    fn endpoint_loss_stop_reports_reason_before_ended_callback_can_clear_toggle() {
        check_endpoint_loss(LossOrder::Immediate);
    }

    #[test]
    fn endpoint_loss_survives_a_concurrent_stop_holding_the_empty_worker_slot() {
        check_endpoint_loss(LossOrder::Ended);
    }

    #[test]
    fn a_later_manual_stop_discards_the_deferred_endpoint_loss() {
        check_endpoint_loss(LossOrder::ManualStop);
    }

    #[test]
    fn a_restart_without_an_owner_reports_the_deferred_endpoint_loss_once() {
        check_endpoint_loss(LossOrder::Restart);
    }

    #[test]
    fn manual_stop_before_deferral_supersedes_endpoint_loss() {
        check_endpoint_loss(LossOrder::BeforeDeferral);
    }

    // Windows listens through realtime recognition with the local engine alone.
    #[test]
    fn leaving_the_local_engine_turns_the_switch_off_when_its_session_ends_later() {
        let dir = tempfile::tempdir().unwrap();
        let (core, out) = recorded_core(dir.path(), crate::config::Platform::Windows);
        // The stop reaches the core through the reference this puts in place.
        let _ = super::super::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        let session = place_session(&core, Source::Mic);
        let generation = core.realtime().state().generation[index(Source::Mic)];
        {
            let mut toggle = core.realtime().toggle();
            toggle.shown[index(Source::Mic)] = true;
            toggle.asr_owned[server_slot(Profile::Asr)] = Some(AsrHold::Switch(0));
        }
        let told = || out.0.lock().unwrap().iter().filter(|(_, endpoint, _)| endpoint.as_deref() == Some("/set/disable/transcription_send")).count();

        session.hold_worker_slot(|| {
            std::thread::scope(|scope| {
                scope.spawn(|| core.update_transcription_engine(Some(json!("Groq_Whisper"))));
            });
            assert_eq!(told(), 0, "the stop is not confirmed yet");
        });
        assert!(!core.realtime_session_on(Source::Mic));

        core.realtime_ended(Source::Mic, generation);
        assert_eq!(told(), 1);
        assert!(!core.realtime().toggle().shown[index(Source::Mic)]);
        assert!(core.realtime().toggle().asr_owned[server_slot(Profile::Asr)].is_none(), "the bundled server is let go");
        core.realtime_ended(Source::Mic, generation);
        assert_eq!(told(), 1, "told once");
    }

    enum LossOrder {
        BeforeDeferral,
        Immediate,
        Ended,
        Restart,
        ManualStop,
    }

    struct Record(Mutex<Vec<(u16, Option<String>, Value)>>);

    impl crate::dispatch::Output for Record {
        fn answer(&self, status: u16, endpoint: Option<&str>, result: &Value) {
            self.0.lock().unwrap().push((status, endpoint.map(str::to_owned), result.clone()));
        }
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    fn recorded_core(dir: &std::path::Path, platform: crate::config::Platform) -> (Arc<Core>, Arc<Record>) {
        let out = Arc::new(Record(Mutex::new(Vec::new())));
        let env = crate::config::Environment {
            version: "0.0.0".into(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.join("app"),
            data_dir: dir.join("data"),
            platform,
            compute_devices: vec![crate::config::Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = crate::config::Config::open_with(env, crate::config::secrets::MemoryStore::new());
        let core = Core::new(config, Arc::new(crate::log::Log::disabled()), out.clone(), super::super::Services::default());
        (core, out)
    }

    fn check_endpoint_loss(order: LossOrder) {
        let dir = tempfile::tempdir().unwrap();
        let (core, out) = recorded_core(dir.path(), crate::config::Platform::Linux);
        let session = place_session(&core, Source::Mic);
        assert!(!session.uses_caption_child());
        let old_gen = core.realtime().state().generation[0];
        core.realtime().toggle().shown[0] = true;

        let lose = || core.stop_realtime_for_endpoint_loss(Source::Mic, 0, UiErrorCode::RealtimeDeviceMissing.as_str());
        if matches!(order, LossOrder::Immediate) {
            lose();
        } else {
            // Delivery can call request_stop again as it wakes. Freeze that thread
            // inside Worker::stop, before the follow thread checks pending().
            session.hold_worker_slot(|| {
                std::thread::scope(|scope| {
                    if matches!(order, LossOrder::BeforeDeferral) {
                        // Loss holds toggle but has released state. OFF can invalidate
                        // immediately, then has to wait for toggle to publish.
                        let (ready, start) = std::sync::mpsc::channel();
                        let observed = core.clone();
                        core.realtime().toggle().before_notice = Some(Box::new(move || {
                            let lost = observed.realtime().state().generation[0];
                            ready.send(()).unwrap();
                            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                            while observed.realtime().state().generation[0] == lost {
                                assert!(std::time::Instant::now() < deadline, "manual OFF blocked at generation {lost}");
                                std::thread::yield_now();
                            }
                            assert!(!observed.realtime_session_on(Source::Mic));
                        }));
                        scope.spawn(lose);
                        start.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
                        core.disable_realtime_toggle(Source::Mic);
                    } else {
                        scope.spawn(lose);
                    }
                });
                assert!(!core.realtime_session_on(Source::Mic));
                assert!(core.realtime().toggle().shown[0]);
                assert!(out.0.lock().unwrap().is_empty());
                if matches!(order, LossOrder::ManualStop) {
                    core.disable_realtime_toggle(Source::Mic);
                }
            });
        }
        if matches!(order, LossOrder::Restart) {
            let ticket = core.microphone.recognition(Source::Mic).unwrap();
            core.restart_realtime(Source::Mic, None, &ticket);
            assert!(!core.realtime().toggle().shown[0]);
        }
        core.realtime_ended(Source::Mic, old_gen);
        // A second publisher must not repeat the notice.
        core.publish_realtime_toggle(Source::Mic, None);

        let lines = out.0.lock().unwrap();
        if matches!(order, LossOrder::ManualStop | LossOrder::BeforeDeferral) {
            assert_eq!(&*lines, &[(200, Some("/set/disable/transcription_send".into()), json!(false))]);
            return;
        }
        assert_eq!(
            lines.iter().filter(|(status, ep, val)| {
                *status == 400
                    && ep.as_deref() == Some("/set/enable/transcription_send")
                    && val["details"]["reason"] == UiErrorCode::RealtimeDeviceMissing.as_str()
            }).count(),
            1,
            "expected one 400 realtime_device_missing notice, got: {lines:?}"
        );
        assert!(
            !lines.iter().any(|(status, ep, _)| *status == 200 && ep.as_deref() == Some("/set/disable/transcription_send")),
            "reasonless 200 disable must not be emitted on endpoint loss: {lines:?}"
        );
    }

    // The start's own look at the preset found it changed since the languages were read, and the
    // restart let the session go before the ON was answered: it was told as a start that failed.
    #[test]
    fn a_start_is_answered_as_on_when_its_language_was_changed_meanwhile() {
        use crate::common::{Setup, Ui, fake_capture::FakeCapture, net::eventually};
        use std::sync::atomic::AtomicBool;
        for page in [false, true] {
            let asr = astarot_test_fakes::asr::FakeAsr::start();
            *asr.behaviour.models.lock().unwrap() = json!({ "data": [astarot_test_fakes::asr::recognition_model("haas-ja", &["ja", "ko"], false, &[])] });
            let capture = FakeCapture::new();
            capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
            capture.set_default(Source::Mic, Some("alsa.mic"));
            let saved = json!({ "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "base_url": asr.base(), "model": "haas-ja",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true },
                "speaker": { "language": "auto", "endpoint": null, "follow_default": true },
                "vocabulary": { "builtin": false, "terms": [] } } });
            let mut setup = Setup { saved: Some(saved), platform: crate::config::Platform::Linux, ..Setup::default() };
            // The restart gets no further than its lookup of the microphone before the answer.
            let (hold, held) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(())));
            let (devices, holds, gate) = (capture.factory(), Arc::clone(&hold), Arc::clone(&held));
            setup.services.transcription.capture = Arc::new(move |env| {
                if holds.load(Ordering::SeqCst) {
                    drop(gate.lock());
                }
                devices(env)
            });
            let ui = Ui::with(setup);
            ui.ready();
            let core = Arc::clone(ui.backend.core());
            let changed = Arc::clone(&core);
            let answered = held.lock().unwrap();
            *core.realtime().before_outcome.lock().unwrap() = Some(Box::new(move || {
                let mut yours = changed.config().get("SELECTED_YOUR_LANGUAGES");
                yours["1"]["1"] = json!({ "language": "Korean", "country": "South Korea", "enable": true });
                changed.config().set("SELECTED_YOUR_LANGUAGES", yours).unwrap();
                hold.store(true, Ordering::SeqCst);
                changed.preset_languages_changed();
                // Time for the restart to let the session go, if it does not wait for the answer.
                let deadline = Instant::now() + Duration::from_millis(500);
                while changed.realtime_session_on(Source::Mic) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }));
            let on = "/set/enable/transcription_send";
            let mark = ui.lines().len();
            if page {
                let state = ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
                assert_eq!(state["mic"]["requested"], true, "{state}");
            } else {
                assert_eq!(ui.ok(on, None), true);
            }
            drop(answered);
            eventually("the session listens for Korean", || {
                asr.languages.lock().unwrap().last().is_some_and(|language| language == "ko") && capture.running(Source::Mic) == 1
            });
            assert!(ui.on(mark, "/set/disable/transcription_send").is_empty(), "the switch stayed on");
            assert!(core.realtime().toggle().shown[0]);
            ui.stop();
        }
    }

    #[test]
    fn a_language_restart_leaves_a_session_started_since_it_looked() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let _session = place_session(&core, Source::Mic);
        let (owner, endpoint, generation) = {
            let state = core.realtime().state();
            let owner = state.owners[0].as_ref().unwrap();
            (owner.id, owner.endpoint.clone(), state.generation[0])
        };
        let ticket = core.microphone.recognition(Source::Mic).unwrap();
        core.restart_realtime(Source::Mic, Some(Observed { owner: owner + 1, endpoint: endpoint.clone() }), &ticket);
        assert!(core.realtime_session_on(Source::Mic));
        assert_eq!(core.realtime().state().generation[0], generation);
        // The one it looked at starts again: here there is no server for it.
        core.restart_realtime(Source::Mic, Some(Observed { owner, endpoint }), &ticket);
        assert!(!core.realtime_session_on(Source::Mic));
    }

    #[test]
    fn a_restart_reports_a_stop_even_when_it_finds_no_active_owner() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        // Stop won before the restart checked the state. Its notice was suppressed.
        core.realtime().toggle().shown[0] = true;
        let ticket = core.microphone.recognition(Source::Mic).unwrap();
        core.restart_realtime(Source::Mic, None, &ticket);
        assert!(!core.realtime().toggle().shown[0]);
    }

    #[test]
    fn a_model_change_before_handoff_keeps_the_recorder_and_its_pending_translations() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let source = Source::Mic;
        let i = index(source);
        core.config().write(keys::ENABLE_TRANSCRIPTION_SEND, true).unwrap();
        let accepted = core.transcription().publication_guard(source);
        let choice = core.asr_selection(source);
        let generation = {
            let mut state = core.realtime().state();
            let generation = advance(&mut state, i);
            state.requested[i] = true;
            state.server_runs[i] = Some((generation, choice.profile, 1));
            generation
        };
        let mut settings = core.config().read(keys::SPEECH_SERVER_SETTINGS);
        *settings.file_mut(Profile::Asr, "model").unwrap() = "/models/other.gguf".into();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, settings).unwrap();
        assert_eq!(core.begin_realtime_handoff(source, generation, Some(&choice)).unwrap_err(), UiErrorCode::RealtimeStaleStart.as_str());
        assert!(core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));
        assert!(accepted());
        let state = core.realtime().state();
        assert!(!state.requested[i]);
        assert!(state.server_runs[i].is_none());
        assert_ne!(state.generation[i], generation);
        drop(state);

        // A retry using the saved model can take over without revoking the result.
        let retry = {
            let mut state = core.realtime().state();
            state.requested[i] = true;
            advance(&mut state, i)
        };
        let current = core.asr_selection(source);
        let _registration = core.begin_realtime_handoff(source, retry, Some(&current)).unwrap();
        assert!(!core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));
        assert!(accepted());
    }

    #[test]
    fn a_pending_talk_return_keeps_only_the_mic_server_until_explicit_stop() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        {
            let mut state = core.realtime().state();
            state.settings.server = RealtimeServer::Bundled;
            state.talk_owner = Some(7);
        }
        // A switch holds each server's first generation. Neither source is active.
        {
            let mut toggle = core.realtime().toggle();
            toggle.asr_owned = [Some(AsrHold::Switch(0)), Some(AsrHold::Switch(0))];
            toggle.shown[index(Source::Mic)] = true;
        }
        // The handover tells the switch OFF, then the old delivery can end later.
        core.publish_realtime_toggle(Source::Mic, None);
        assert!(!core.realtime().toggle().shown[index(Source::Mic)]);
        let held = || core.realtime().toggle().asr_owned.map(|hold| hold.is_some());
        assert_eq!(held(), [true, false]);
        core.release_asr_server();
        assert_eq!(held(), [true, false]);
        core.asr_server_ended(Profile::Asr, None, true);
        assert!(core.realtime().state().talk_owner.is_none());
        core.release_asr_server();
        assert_eq!(held(), [false, false]);
    }

    #[test]
    fn listening_off_invalidates_a_start_still_in_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let mic = core.realtime().state().generation[index(Source::Mic)];
        let mut start = Value::Null;
        core.stamp_realtime("/set/enable/transcription_receive", &mut start);
        let expected = start["_realtime_generation"].as_u64().unwrap();
        core.stamp_realtime("/set/disable/transcription_receive", &mut Value::Null);
        assert!(!core.realtime_start_current(Source::Speaker, expected));
        assert!(core.realtime_start_current(Source::Mic, mic));
    }

    #[test]
    fn off_cancels_a_resume_waiting_for_the_settings_lock() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let expected = {
            let mut state = core.realtime().state();
            state.settings.server = RealtimeServer::Bundled;
            state.generation[index(Source::Mic)]
        };
        let held = core.speech_servers().settings_guard();
        let start = std::thread::spawn({
            let core = core.clone();
            move || core.prepare_realtime(Source::Mic, expected, Starter::Switch, [false, true]).err()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while core.speech_servers().settings_waiting() == 0 {
            assert!(Instant::now() < deadline && !start.is_finished());
            std::thread::yield_now();
        }
        core.stamp_realtime("/set/disable/transcription_send", &mut Value::Null);
        let cancelled = !core.realtime_start_current(Source::Mic, expected);
        drop(held);
        assert!(cancelled);
        assert_eq!(start.join().unwrap().unwrap().code, UiErrorCode::RealtimeStaleStart.as_str());
        assert_eq!(core.speech_servers().state()["asr"]["generation"], 0);
    }

    #[test]
    fn listening_rechecks_the_stopped_server_after_a_concurrent_model_save() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let held = core.speech_servers().settings_guard();
        let mut settings = core.config().read(keys::SPEECH_SERVER_SETTINGS);
        *settings.file_mut(Profile::Asr, "model").unwrap() = "/models/mic.gguf".into();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, settings.clone()).unwrap();
        assert_eq!(core.recognition_profile(Source::Speaker), Profile::Asr);
        let resume = std::thread::spawn({
            let core = core.clone();
            move || core.select_asr_server(Source::Speaker, [false, true]).is_none()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while core.speech_servers().settings_waiting() == 0 {
            assert!(Instant::now() < deadline && !resume.is_finished());
            std::thread::yield_now();
        }
        *settings.file_mut(Profile::Asr, "listening_model").unwrap() = "/models/listening.gguf".into();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, settings).unwrap();
        drop(held);
        assert!(resume.join().unwrap());
        assert_eq!(core.select_asr_server(Source::Speaker, [true, false]).unwrap().0.profile, Profile::AsrListening);
    }

    /// A core that is made and never started, with its settings in `dir`.
    fn core(dir: &std::path::Path) -> Arc<Core> {
        use crate::config::{Config, Environment, Platform};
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
        Core::new(config, Arc::new(crate::log::Log::disabled()), Arc::new(Silent), super::super::Services::default())
    }

    #[test]
    fn the_active_route_belongs_to_the_session_and_disappears_on_stop() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let source = Source::Mic;
        let session = place_session(&core, source);
        assert_eq!(core.active_recognition_model(source), None);
        let route = AsrSelection { profile: Profile::Asr, model: "chosen.gguf".into(), fallback: true };
        core.realtime().state().owners[index(source)].as_mut().unwrap().bundled = Some(route);
        assert_eq!(core.active_recognition_model(source), Some(("chosen.gguf".into(), true)));
        assert_eq!(core.active_recognition_model(Source::Speaker), None);
        assert!(session.close(Duration::from_secs(3)));
        assert_eq!(core.active_recognition_model(source), None);
    }

    #[test]
    fn only_an_explicit_compatible_fallback_changes_the_server_for_that_input() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let downloads = &core.ops().downloads;
        let model = |prefix: &str| {
            let entry = downloads.entries().iter().find(|m| m.target == "asr" && m.id.starts_with(prefix)).unwrap();
            let file = entry.artifacts.iter().find(|a| a.role == "model").unwrap();
            (entry.id.clone(), downloads.destination(entry).join(&file.filename).to_string_lossy().into_owned())
        };
        let (_, primary) = model("reazonspeech");
        let (id, fallback) = model("qwen3-asr");
        let mut servers = core.config().read(keys::SPEECH_SERVER_SETTINGS);
        *servers.file_mut(Profile::Asr, "model").unwrap() = primary.clone();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, servers).unwrap();
        let mut settings = core.config().read(SETTINGS_KEY);
        settings.server = RealtimeServer::Bundled;
        settings.mic.language = InputLanguage::Chosen("en".into());
        settings.speaker.language = InputLanguage::Chosen("en".into());
        let save = |settings: &RealtimeAsrSettings| core.config().write(SETTINGS_KEY, settings.clone()).unwrap();
        save(&settings);
        assert_eq!(core.asr_selection(Source::Mic).model, primary);
        settings.mic.fallback_model = Some(id.clone());
        save(&settings);
        assert_eq!(core.asr_selection(Source::Mic).model, fallback);
        assert!(core.asr_selection(Source::Mic).fallback);
        assert_eq!(core.asr_selection(Source::Speaker).model, primary);
        assert_eq!(core.recognition_profile(Source::Speaker), Profile::AsrListening);
        settings.speaker.fallback_model = Some(id);
        settings.speaker.language = InputLanguage::Chosen("auto".into());
        save(&settings);
        assert_eq!(core.recognition_profile(Source::Speaker), Profile::Asr);
        settings.mic.language = InputLanguage::Chosen("ja".into());
        save(&settings);
        assert_eq!(core.asr_selection(Source::Mic).model, primary);
        assert_eq!(core.asr_selection(Source::Speaker).model, fallback);
        settings.speaker.language = InputLanguage::Chosen("xx".into());
        save(&settings);
        assert_eq!(core.asr_selection(Source::Speaker).model, primary);
        settings.speaker.language = InputLanguage::Chosen("en".into());
        settings.server = RealtimeServer::External;
        save(&settings);
        assert_eq!(core.asr_selection(Source::Speaker).model, primary);
    }

    /// What a start of `source`'s realtime session does under the state's lock, before it lets
    /// the lock go: the session asked for and placed as the source's owner, not started.
    fn place_session(core: &Arc<Core>, source: Source) -> Session {
        place_with_plan(core, source, None)
    }

    fn place_with_plan(core: &Arc<Core>, source: Source, plan: Option<caption_plan::Shared>) -> Session {
        let i = index(source);
        let mut state = core.realtime().state();
        let generation = advance(&mut state, i);
        state.requested[i] = true;
        let options = Options {
            base_url: "http://127.0.0.1:9".into(),
            model: speechcpp::Model {
                id: "model".into(),
                languages: vec!["ja".into()],
                accepts_language: true,
                detects_language: false,
                options: Vec::new(),
            },
            language: "ja".into(),
            vocabulary: Vec::new(),
            silence_duration_ms: None,
            vad_threshold_percent: None,
            diarizes: false,
            limits: Default::default(),
            diagnostics: None,
        };
        let endpoint = Endpoint { cookie: 1, serial: 1, name: "mic".into(), media_class: "Audio/Source".into() };
        let platform = Arc::new(astarot_test_fakes::transcription_capture::FakeCapture::new());
        let session = Session::new(source, options, endpoint.clone(), platform);
        let delivery = core.realtime_delivery(source, generation, &session, false, None, String::new(), plan.clone());
        let owner = Owner { preview_refusal: Default::default(), starter: Starter::Switch, bundled: None, plan, id: 0, session: session.clone(), delivery, device: "mic".into(), endpoint, app: None, preset: None };
        state.owners[i] = Some(owner);
        session
    }

    #[test]
    fn a_stop_is_confirmed_once_another_look_at_the_worker_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let session = place_session(&core, Source::Mic);
        let generation = || core.realtime().state().generation[index(Source::Mic)];
        let before = generation();
        let (busy, started) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| session.hold_worker_slot(|| {
                busy.send(()).unwrap();
                // Until the stop has taken effect and can only be waiting to confirm it.
                while generation() == before {
                    std::thread::yield_now();
                }
            }));
            started.recv().unwrap();
            assert_eq!(core.disable_realtime_toggle(Source::Mic), ok(json!(false)));
        });

        // A worker that cannot be looked at for longer stays unconfirmed.
        let session = place_session(&core, Source::Mic);
        session.hold_worker_slot(|| std::thread::scope(|scope| {
            scope.spawn(|| assert_eq!(core.disable_realtime_toggle(Source::Mic), ok(json!(true))));
        }));
    }

    #[test]
    fn preview_feedback_expires_with_the_microphone_owner() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let mic = place_session(&core, Source::Mic);
        let reason = core.realtime().state().owners[index(Source::Mic)].as_ref().unwrap().preview_refusal.clone();
        *reason.lock().unwrap() = Some(PreviewMemoryRefusal::Unavailable);
        assert_eq!(core.mic_preview_refusal(), Some(PreviewMemoryRefusal::Unavailable));
        assert!(mic.close(std::time::Duration::from_secs(3)));
        assert_eq!(core.mic_preview_refusal(), None);
        let next = place_session(&core, Source::Mic);
        *reason.lock().unwrap() = Some(PreviewMemoryRefusal::Insufficient);
        assert_eq!(core.mic_preview_refusal(), None);
        assert!(next.close(std::time::Duration::from_secs(3)));
    }

    #[test]
    fn an_ended_listening_session_releases_the_model_while_the_mic_stays_on() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let mic = place_session(&core, Source::Mic);
        let listening = place_session(&core, Source::Speaker);
        assert!(core.listening_model_busy());
        assert!(listening.close(std::time::Duration::from_secs(3)));
        assert!(core.realtime().state().requested[index(Source::Speaker)]);
        assert!(core.recognition_models_busy());
        assert!(!core.listening_model_busy());
        assert!(mic.close(std::time::Duration::from_secs(3)));
    }

    // RR-05 (#1999): a start places its session and delivery as the source's owner under the
    // state's lock, lets the lock go, then starts them. A stop that lands in between stops the
    // owner first: the session refuses to start, and the start gives up before it starts the
    // delivery. Nothing outside can pause a start there, so the test plays that order with the
    // core's own owner, stop and drain. Every later start of the source (the switch, the settings
    // page, the recorder, Talk AI) drains it first. The drain waited for the delivery's threads,
    // which never ran, and failed after its 3 s, until the app restarted.
    #[test]
    fn a_stop_between_placing_a_session_and_starting_it_leaves_the_source_free_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let source = Source::Mic;
        let i = index(source);
        // What the start does under the state's lock, before it lets the lock go.
        let session = place_session(&core, source);
        // The stop: the main window's `/run/stop_realtime_asr` for the source.
        core.stop_realtime(Some(RealtimeSource(source)));
        // The start goes on: its session refuses to start, so it does not start the delivery.
        assert_eq!(session.start(), Err(Code::RealtimeSessionSingleUse));
        // The next start drains the source first: nothing of that owner runs to wait for.
        assert!(core.drain_realtime(source), "the source's next start finds its previous owner busy");
        assert!(core.realtime().state().owners[i].is_none(), "the owner that never started is kept");
        assert_eq!(core.realtime_state()[source.as_str()]["state"], "idle");
    }

    #[test]
    fn a_late_return_check_cannot_cancel_a_newer_microphone_owner() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let source = Source::Mic;
        place_with_plan(&core, source, Some(caption_plan::Shared::default()));
        let generation = core.realtime().state().generation[index(source)];
        let guard = caption_plan::ReturnGuard::capture(&core);
        assert!(core.check_mic_return(generation, guard));
        core.stop_realtime(Some(RealtimeSource(source)));
        assert!(core.drain_realtime(source));
        place_with_plan(&core, source, Some(caption_plan::Shared::default()));
        assert!(!core.check_mic_return(generation, caption_plan::ReturnGuard { losses: guard.losses + 1, ..guard }));
        assert!(core.realtime_requested(source));
        assert!(core.close_realtime());
    }

    #[test]
    fn a_stop_before_plan_launch_revokes_the_placed_owner_and_drains_both_workers() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let plan = caption_plan::Shared::default();
        let session = place_with_plan(&core, Source::Mic, Some(plan.clone()));
        let owner = core.realtime().state().owners[index(Source::Mic)].clone().unwrap();
        core.stop_realtime(Some(RealtimeSource(Source::Mic)));
        assert!(!plan.lock().unwrap().launch(&session, &owner.delivery, true));
        assert!(core.drain_realtime(Source::Mic));
        assert!(core.realtime().state().owners[index(Source::Mic)].is_none());
    }
}
