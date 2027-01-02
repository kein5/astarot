//! The Text to speech (TTS) page of the settings: what is read aloud and where it plays, the
//! engine that reads Japanese and the servers of speech.cpp, the engines one installs, the models
//! that read on this PC, the way to the voice route, and under "More settings" the monitor and the
//! microphone's speech.
//!
//! Saving speech settings:
//!
//! - Voice and decoder preferences belong to `VOICE_SETTINGS`. A change sends only the fields it
//!   changes, each a string, and the core answers with the whole object it saved. One change is
//!   on its way at a time; the rows take no other change meanwhile. A refusal is said under the
//!   form, in the words of its code.
//! - A choice is saved when it is made, a text on Enter and when the keyboard leaves its field,
//!   and the monitor's volume when its slider is let go. Escape puts the saved text back.
//! - Choosing another engine forgets the voice chosen for the engine before. Turning the
//!   conversion on also stops mixing the direct input with speech, in the same change.
//! - An installed engine is checked, and its voices listed, only when the user asks: with
//!   "Check again", or by choosing the engine. Opening the page reaches no engine.
//! - A model of speech.cpp is downloaded only from its review, after the consent
//!   ([`ModelDownloads`]).
//!
//! Showing the page plays nothing, changes no route and downloads nothing: it reads the saved
//! settings, the output devices and the state of the bundled servers, all from the core.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, EngineVoice, Platform, TARGET_SLOTS, TabSlots, keys};
use astarot_core::controller::voice::{CODEC_DECODER_TARGET, IRODORI_FAST_24K_ID, is_irodori_v5_model};
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{TtsModelQuery, TtsRole, VoiceOutputDevicesQuery, VoiceSettingsChange};
use astarot_core::voice_settings::valid_voice_caption;
use astarot_i18n::errors::{self, ErrorContext};
use astarot_i18n::keys::config_page::tts as page_text;
use astarot_i18n::keys::cpui::settings::tts as own_text;
use astarot_i18n::keys::{model_downloads as download_text, realtime as realtime_text, source_models, speech_servers, voice, voice_ui};
use astarot_i18n::keys::voice_ui::voicevox as voicevox_text;
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, setting_group_with_hint, setting_row_with_focus, status_readout};
use serde_json::{Map, Value, json};

use astarot_i18n::keys::cpui::settings::translation as feedback;
use crate::core_link::voice_settings::TtsPatch;
use crate::core_link::{CoreLink, RequestSlot};
use crate::engine_voices::{self, TermsButton, VoiceCheck, code_words};
use crate::model_downloads::{ModelDownloads, RowAction};
use crate::runtime_setup::RuntimeSetup;
use crate::setting_rows::{
    Again, ChoiceRow, Destination, RemoteSecret, RemoteSecretRow, SliderRow, Sliders, SwitchRow, TextSpec, Texts, Writes,
    again_button, choice_row, example_placeholder, land, listed_choice_row, page_pointer, refusal_words, remote_secret_row,
    said_under, show_plaintext_lan_warning, show_remote_command_hint, slider_row, switch_row, text_field, working_choice_row,
};
use crate::settings_frame::{PageId, PageUi, sections};

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const MODE: &str = "tts.mode";
    pub const TARGET_SLOT: &str = "tts.target_slot";
    pub const OUTPUT_DEVICE: &str = "tts.output_device";
    pub const SPEED: &str = "tts.speed";
    pub const VOLUME: &str = "tts.volume";
    pub const PITCH: &str = "tts.pitch";
    pub const INTONATION: &str = "tts.intonation";
    pub const ENGINE: &str = "tts.engine";
    pub const VOICEVOX_DEVICE: &str = "tts.voicevox_device";
    pub const VOICEVOX_VOICE: &str = "tts.voicevox_voice";
    pub const JAPANESE_SERVER: &str = "tts.japanese_server";
    pub const JAPANESE_MODEL: &str = "tts.japanese_model";
    pub const CODEC_DECODER: &str = "tts.codec_decoder";
    pub const IRODORI_CPU_PRECISION: &str = "tts.irodori_cpu_precision";
    pub const IRODORI_CPU_THREADS: &str = "tts.irodori_cpu_threads";
    pub const IRODORI_CPU_LOW_MEMORY: &str = "tts.irodori_cpu_low_memory";
    pub const VOICE_CAPTION: &str = "tts.voice_caption";
    pub const JAPANESE_VOICE: &str = "tts.japanese_voice";
    pub const MULTILINGUAL_SERVER: &str = "tts.multilingual_server";
    pub const MULTILINGUAL_MODEL: &str = "tts.multilingual_model";
    pub const MULTILINGUAL_VOICE: &str = "tts.multilingual_voice";
    pub const ENGINE_URL: &str = "tts.engine_url";
    pub const ENGINE_VOICE: &str = "tts.engine_voice";
    pub const JAPANESE_URL: &str = "tts.japanese_url";
    pub const MULTILINGUAL_URL: &str = "tts.multilingual_url";
    pub const JAPANESE_AUTH_KEY: &str = "tts.japanese_auth_key";
    pub const MULTILINGUAL_AUTH_KEY: &str = "tts.multilingual_auth_key";
    pub const JAPANESE_CHECK: &str = "tts.japanese_check";
    pub const MULTILINGUAL_CHECK: &str = "tts.multilingual_check";
    pub const SERVERS: &str = "tts.servers";
    pub const START_AT_LAUNCH: &str = "tts.start_at_launch";
    pub const DOWNLOADS: &str = "tts.downloads";
    pub const MONITOR: &str = "tts.monitor";
    pub const MONITOR_DEVICE: &str = "tts.monitor_device";
    pub const MONITOR_VOLUME: &str = "tts.monitor_volume";
    pub const MIC_MODE: &str = "tts.mic_mode";
    pub const DIRECT_POLICY: &str = "tts.direct_policy";
    pub const CONVERSION: &str = "tts.conversion";
}

/// The engine that reads with speech.cpp, the engine the choice falls back to.
pub const SPEECHCPP: &str = "speechcpp";
/// In-app `irodori-cpu` (ADR-031): Linux CPU-only Irodori-TTS v5 worker.
pub const IRODORI_CPU: &str = "irodori_cpu";
/// In-app VOICEVOX (ADR-019): offered when the package ships its worker (`vc_runtime_catalog`
/// includes `"voicevox"`), or while it is the saved choice.
pub const VOICEVOX_CORE: &str = "voicevox_core";
/// The runtime id of in-app VOICEVOX in `vc_runtime_catalog` (`native/voice-conversion/src/runtime.rs`).
pub const VOICEVOX_RUNTIME: &str = "voicevox";
/// The model catalog target of in-app VOICEVOX voice packs (`native/model-catalog/src/voicevox.rs`).
pub const VOICEVOX_TARGET: &str = "voicevox";

/// A terms or license page linked from an installed engine's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineLink {
    pub label: Key,
    pub url: &'static str,
}

/// An engine the user installs and runs (ADR-008): its id, its name, the field of its address,
/// the address it listens on by default, and its pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstalledEngine {
    pub id: &'static str,
    pub name: &'static str,
    pub url_field: &'static str,
    pub example: &'static str,
    pub site: &'static str,
    pub terms: &'static [EngineLink],
}

/// The installed engines, in the order the shipping page lists them (`TTS_ENGINES`).
pub const INSTALLED_ENGINES: [InstalledEngine; 4] = [
    InstalledEngine {
        id: "voicevox",
        name: "VOICEVOX",
        url_field: "voicevox_url",
        example: "http://127.0.0.1:50021",
        site: "https://voicevox.hiroshiba.jp/",
        terms: &[EngineLink { label: voice_ui::engine::TERMS, url: "https://voicevox.hiroshiba.jp/term/" }],
    },
    InstalledEngine {
        id: "coeiroink",
        name: "COEIROINK",
        url_field: "coeiroink_url",
        example: "http://127.0.0.1:50032",
        site: "https://coeiroink.com/",
        terms: &[EngineLink { label: voice_ui::engine::TERMS, url: "https://coeiroink.com/terms" }],
    },
    InstalledEngine {
        id: "aivis",
        name: "AivisSpeech",
        url_field: "aivis_url",
        example: "http://127.0.0.1:10101",
        site: "https://aivis-project.com/",
        terms: &[
            EngineLink { label: voice_ui::engine::MODEL_LICENSE_ACML, url: "https://github.com/Aivis-Project/ACML" },
            EngineLink { label: voice_ui::engine::ENGINE_LICENSE, url: "https://github.com/Aivis-Project/AivisSpeech-Engine/blob/master/LICENSE" },
        ],
    },
    InstalledEngine {
        id: "sharevox",
        name: "SHAREVOX",
        url_field: "sharevox_url",
        example: "http://127.0.0.1:50025",
        site: "https://www.sharevox.app/",
        terms: &[EngineLink { label: voice_ui::engine::TERMS, url: "https://www.sharevox.app/terms" }],
    },
];

/// The installed engine an id names; none for speech.cpp and in-app VOICEVOX.
pub fn installed_engine(id: &str) -> Option<InstalledEngine> {
    INSTALLED_ENGINES.into_iter().find(|engine| engine.id == id)
}

/// The name of an engine that reads Japanese aloud, as the page lists it.
pub(crate) fn engine_words(id: &str) -> String {
    match id {
        SPEECHCPP => voice_ui::engine::SPEECHCPP.to_string(),
        IRODORI_CPU => voice_ui::engine::IRODORI_CPU.to_string(),
        VOICEVOX_CORE => voice_ui::engine::VOICEVOX_CORE.to_string(),
        "voicevox" => voice_ui::engine::VOICEVOX_EXTERNAL.to_string(),
        id => installed_engine(id).map_or(id, |engine| engine.name).to_owned(),
    }
}

/// The four controls share their ranges across engines. Keep the engine prefix on
/// each write, including when a node uses a different engine from the page.
pub(crate) struct ReadingControl {
    pub id: &'static str,
    pub label: Key,
    pub min: i64,
    pub max: i64,
    pub value: i64,
    field: String,
}

impl ReadingControl {
    pub fn decimal(ticks: i64) -> String {
        // Keep the spelling of defaults ("1.0" and "0.0") for file_voice.
        let value = format!("{:.2}", ticks as f64 / 100.);
        value.strip_suffix('0').unwrap_or(&value).to_owned()
    }

    pub fn patch(&self, ticks: i64) -> Value {
        json!({(self.field.clone()): Self::decimal(ticks)})
    }
}

fn adjustable(engine: &str) -> bool {
    matches!(engine, VOICEVOX_CORE | "voicevox" | "aivis" | "sharevox" | "coeiroink")
}

pub(crate) fn reading_controls(engine: &str, voice: &Value) -> impl Iterator<Item = ReadingControl> {
    use voice_ui::engine::audio_query as labels;
    [
        (rows::SPEED, labels::SPEED, "speed", 50, 200, 100),
        (rows::VOLUME, labels::VOLUME, "volume", 0, 200, 100),
        (rows::PITCH, labels::PITCH, "pitch", -15, 15, 0),
        (rows::INTONATION, labels::INTONATION, "intonation", 0, 200, 100),
    ].into_iter().filter(move |_| adjustable(engine)).map(move |(id, label, name, min, max, default)| {
        let field = format!("{engine}_{name}");
        let value = voice[&field].as_str().and_then(|s| s.parse::<f64>().ok())
            .map(|v| (v * 100.).round() as i64).unwrap_or(default);
        ReadingControl { id, label, min, max, value, field }
    })
}

/// The fields of the voice chosen for an engine: a choice of another engine empties them.
const VOICE_FIELDS: [&str; 3] = ["engine_voice_id", "engine_voice_speaker", "engine_voice_style"];

/// The fields that change when the engine is chosen: the engine, and the voice of the engine
/// before, which is forgotten.
pub fn engine_change(engine: &str) -> Value {
    let mut fields = Map::new();
    fields.insert("japanese_engine".into(), json!(engine));
    for field in VOICE_FIELDS {
        fields.insert(field.into(), json!(""));
    }
    Value::Object(fields)
}

/// The voice saved for the engine in use.
fn saved_engine_voice(voice: &Value) -> EngineVoice {
    let [id, speaker, style] = VOICE_FIELDS.map(|field| voice.get(field).and_then(Value::as_str).unwrap_or_default().to_owned());
    EngineVoice { id, speaker, style }
}

/// The fields that change when a voice of the engine is chosen.
fn engine_voice_change(voice: &EngineVoice) -> Value {
    json!({ "engine_voice_id": voice.id, "engine_voice_speaker": voice.speaker, "engine_voice_style": voice.style })
}

/// The fields that change when the conversion is chosen. Turned on, it also stops mixing the
/// direct input with speech, which the core refuses together with the conversion.
pub fn conversion_change(conversion: &str, direct_policy: &str) -> Value {
    if conversion == "on" && direct_policy == "mix" {
        json!({ "conversion": "on", "direct_policy": "suppress" })
    } else {
        json!({ "conversion": conversion })
    }
}

/// A voice name as it is saved: an empty field is no reference recording (`none`). `None` when
/// the core would refuse it: longer than 128 characters, or with a control character.
pub fn voice_to_save(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.chars().count() > 128 || typed.chars().any(char::is_control) {
        return None;
    }
    Some(if typed.is_empty() { "none".to_owned() } else { typed.to_owned() })
}

/// A saved voice name as its field shows it: no reference recording is an empty field.
pub fn voice_shown(saved: &str) -> &str {
    if saved == "none" { "" } else { saved }
}

/// The output devices the monitor may play on, as the core checks them: not one of the app's
/// own virtual devices under any of its names, and not the output speech plays on. On the
/// managed route speech plays on the route itself, so the external output saved before stays a
/// place for the monitor.
pub fn monitor_devices<'a>(devices: &'a [(String, String)], output: &str, routing: &str) -> Vec<&'a (String, String)> {
    devices
        .iter()
        .filter(|(id, _)| !id.starts_with("vrct.") && !astarot_app_identity::audio_route::is_route_name(id))
        .filter(|(id, _)| routing == "managed" || id != output)
        .collect()
}

/// Whether speech has to have an output device: something is read aloud, and the route is not
/// the managed one, which brings its own.
pub fn output_required(voice: &Value) -> bool {
    let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    (of("mode") != "off" || of("mic_mode") != "off") && of("routing") != "managed" && of("output_device").is_empty()
}

/// Where on the page a change of the voice's settings was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Changed {
    Mode,
    Slot,
    Output,
    #[default]
    Engines,
    More,
}

/// The page over a [`CoreLink`].
pub struct TtsPage {
    writes: Writes,
    texts: Texts,
    sliders: Sliders,
    reading_engine: String,
    downloads: ModelDownloads,
    runtimes: RuntimeSetup,
    /// Which catalog groups under local models are unfolded.
    japanese_open: bool,
    multilingual_open: bool,
    codec_decoder_open: bool,
    voicevox_open: bool,
    voicevox_auto_opened: bool,
    /// The change of the settings on its way, and why the last one was refused.
    voice_refusal: Option<String>,
    /// Where the change that `voice_refusal` is about was made: it is said there.
    voice_changed: Changed,
    /// The output devices the core listed, and why it could not list them.
    devices: RequestSlot,
    device_list: Option<Vec<(String, String)>>,
    device_error: Option<String>,
    /// The state of the bundled speech.cpp servers.
    servers: RequestSlot,
    server_state: Option<Value>,
    /// The model options (including listed voices) read from ready bundled speech.cpp servers.
    model_options: [RequestSlot; 2],
    model_options_data: [Option<Value>; 2],
    model_options_asked: [Option<(u64, String)>; 2],
    /// External speech.cpp URL/key re-entry tracking, optional Bearer keys, and explicit checks.
    external_destinations: [Destination; 2],
    external_secrets: [RemoteSecret; 2],
    external_check: [RequestSlot; 2],
    external_check_result: [Option<Result<String, String>>; 2],
    /// The last check of an installed engine or in-app VOICEVOX, and its answer.
    engine_check: VoiceCheck,
    /// Last observed `(runtime_installed, downloaded_vvm_ids)` for in-app VOICEVOX auto-recheck.
    voicevox_inventory: Option<(bool, Vec<String>)>,
    /// An engine whose check waits for a change of its address being saved: "Check again" was
    /// pressed as the address was changed.
    check_after_save: Option<&'static str>,
    options_sent: u64,
    /// Whether the page's reads were sent since it was shown.
    asked: bool,
    /// What the rows of the download list answered in this frame, for the review/apply after them.
    pressed: RowAction,
    /// The last instant passed to [`Self::poll`], used for apply requests sent from `show_engines`.
    last_now: Option<Instant>,
    /// A URL clicked in `show_engines` (for example a VOICEVOX character's terms), opened in `show_rest`.
    pending_url: Option<String>,
    /// A link that could not be opened, said with its address.
    link_failed: Option<String>,
    was_ready: bool,
}

impl Default for TtsPage {
    fn default() -> Self {
        Self {
            writes: Writes::default(),
            texts: Texts::default(),
            sliders: Sliders::default(),
            reading_engine: String::new(),
            downloads: ModelDownloads::default().with_proposal_key(crate::bundled_asr_proposal::TTS_DIALOG_KEY),
            runtimes: RuntimeSetup::default(),
            japanese_open: true,
            multilingual_open: true,
            codec_decoder_open: false,
            voicevox_open: false,
            voicevox_auto_opened: false,
            voice_refusal: None,
            voice_changed: Changed::default(),
            devices: RequestSlot::default(),
            device_list: None,
            device_error: None,
            servers: RequestSlot::default(),
            server_state: None,
            model_options: [RequestSlot::default(), RequestSlot::default()],
            model_options_data: [None, None],
            model_options_asked: [None, None],
            external_destinations: [Destination::default(), Destination::default()],
            external_secrets: [RemoteSecret::default(), RemoteSecret::default()],
            external_check: [RequestSlot::default(), RequestSlot::default()],
            external_check_result: [None, None],
            engine_check: VoiceCheck::default(),
            voicevox_inventory: None,
            check_after_save: None,
            options_sent: 0,
            asked: false,
            pressed: RowAction::default(),
            last_now: None,
            pending_url: None,
            link_failed: None,
            was_ready: false,
        }
    }
}

impl TtsPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The downloads of the page's models.
    pub fn downloads_mut(&mut self) -> &mut ModelDownloads {
        &mut self.downloads
    }

    /// The runtimes polled on this page (used to detect and set up in-app VOICEVOX).
    pub fn runtimes_mut(&mut self) -> &mut RuntimeSetup {
        &mut self.runtimes
    }

    /// Sets the engine check answer directly, for offscreen UI tests without a core.
    #[doc(hidden)]
    pub fn set_engine_result_for_test(&mut self, engine: &str, url: &str, result: Value) {
        self.engine_check.set_for_test(engine, url, result);
    }

    /// Sets a speech.cpp role's model options answer directly, for offscreen UI tests without a core.
    #[doc(hidden)]
    pub fn set_model_options_for_test(&mut self, role: &str, state: Value, options: Value) {
        let index = if role == "multilingual" { 1 } else { 0 };
        let key = state.get(role).and_then(|row| {
            let generation = row.get("generation").and_then(Value::as_u64).unwrap_or(0);
            let base_url = row.get("base_url").and_then(Value::as_str).unwrap_or_default().to_owned();
            (!base_url.is_empty()).then_some((generation, base_url))
        });
        self.server_state = Some(state);
        self.model_options_asked[index] = key;
        self.model_options_data[index] = Some(options);
    }

    /// Continues driving an in-flight download, apply or VOICEVOX runtime setup even while the user views another page.
    pub fn poll_background(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        let dl_active = self.downloads.has_workflow();
        let rt_active = self.runtimes.has_workflow();
        if !dl_active && !rt_active {
            return None;
        }
        self.last_now = Some(now);
        let dl_wait = if dl_active { self.downloads.poll_with(link, Some(config), now) } else { None };
        let rt_wait = if rt_active { self.runtimes.poll(link, now) } else { None };
        min_wait(dl_wait, rt_wait)
    }

    /// Whether a change of the settings waits for the core's answer.
    pub fn is_saving(&self) -> bool {
        self.writes.is_pending("tts.voice")
    }

    /// At the end of the app: whether a change sent from the page still waits for the core's
    /// answer. The app waits for it before it stops the core.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        // Also a switch of the page's own rows, such as starting the server at start.
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// The last answer of an engine's check.
    pub fn engine_result(&self) -> Option<&Value> {
        self.engine_check.last()
    }

    /// Once a frame while the page is shown: sends the page's reads once it is shown, and takes
    /// the answers. Returns how long until the next look.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        let live = link.is_ready().then(|| link.backend().core().speech_servers().state());
        self.poll_with_servers(link, config, now, live)
    }

    /// Like [`Self::poll`], using `live_state` in place of `core.speech_servers().state()`, for
    /// tests that exercise ready/stopped bundled speech server transitions without spawning a
    /// speech.cpp binary.
    #[doc(hidden)]
    pub fn poll_with_server_state_for_test(&mut self, link: &CoreLink, config: &Config, now: Instant, live_state: Value) -> Option<Duration> {
        self.poll_with_servers(link, config, now, Some(live_state))
    }

    fn poll_with_servers(&mut self, link: &CoreLink, config: &Config, now: Instant, live_servers: Option<Value>) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            self.downloads.reset_for_link();
            self.runtimes.reset_for_link();
            *self = Self {
                was_ready: ready,
                writes: self.writes.disconnected(),
                downloads: std::mem::take(&mut self.downloads),
                runtimes: std::mem::take(&mut self.runtimes),
                ..Self::default()
            };
        }
        if !ready {
            return None;
        }
        self.last_now = Some(now);
        if !self.asked {
            self.asked = true;
            self.read_devices(link);
            self.read_servers(link);
            for role in [Role::Japanese, Role::Multilingual] {
                self.external_secrets[role.index()].read(link, role.auth_key_endpoint());
            }
            // Shown again: a model or runtime may have been installed from another page meanwhile.
            self.downloads.read_state_again();
            self.runtimes.read_state_again();
            self.voicevox_inventory = None;
            self.model_options_asked = [None, None];
        }
        self.writes.poll(link);
        for role in [Role::Japanese, Role::Multilingual] {
            let idx = role.index();
            self.external_secrets[idx].poll(link);
            if self.writes.take_ended(role.url_row()) {
                let sent = self.external_destinations[idx].sent.take();
                self.external_destinations[idx].candidate = sent.filter(|_| {
                    self.writes.refusal_code(role.url_row()) == Some(crate::setting_rows::CREDENTIAL_REENTRY_REQUIRED)
                });
            }
            if self.writes.take_ended(role.auth_key_row()) {
                let pair = self.external_destinations[idx].paired.take();
                if self.writes.refusal(role.auth_key_row()).is_none() && self.external_destinations[idx].candidate == pair {
                    self.external_destinations[idx].candidate = None;
                }
                self.external_secrets[idx].read(link, role.auth_key_endpoint());
            }
            if let Some(reply) = self.external_check[idx].poll(link) {
                self.external_check_result[idx] = Some(match reply.outcome {
                    Ok(value) => {
                        if value["error_code"].is_null() {
                            let model = value["options"]["model"].as_str().unwrap_or("speech.cpp").to_owned();
                            Ok(model)
                        } else {
                            Err(own_text::EXTERNAL_TTS_FAILED.to_string())
                        }
                    }
                    Err(error) => Err(refusal_words(&error, &reply.endpoint)),
                });
            }
        }
        if self.writes.take_ended("tts.voice") || self.writes.refusal("tts.voice").is_some() {
            self.voice_refusal = voice_refusal(&self.writes);
        }
        if let Some(reply) = self.devices.poll(link) {
            match reply.outcome {
                Ok(answer) => {
                    self.device_list = Some(output_list(&answer));
                    self.device_error = answer.get("error").and_then(Value::as_str).filter(|code| !code.is_empty()).map(|code| code_words(code));
                }
                Err(error) => {
                    self.device_list = Some(Vec::new());
                    self.device_error = Some(voice_words(&error, &reply.endpoint));
                }
            }
        }
        if let Some(reply) = self.servers.poll(link) {
            self.server_state = reply.outcome.ok();
        } else if !self.servers.is_pending() && self.server_state.is_some()
            && let Some(live) = live_servers
            && self.server_state.as_ref() != Some(&live)
        {
            // Keep bundled server state current while staying on the page so stopping or restarting
            // a server immediately updates the readout and clears stale voice lists.
            self.server_state = Some(live);
        }
        self.engine_check.poll(link);
        for index in 0..2 {
            if let Some(reply) = self.model_options[index].poll(link) {
                self.model_options_data[index] = reply.outcome.ok();
            }
        }
        let dl_wait = self.downloads.poll_with(link, Some(config), now);
        let rt_wait = self.runtimes.poll(link, now);
        let saved_voice = config.get("VOICE_SETTINGS");
        let mut voice = saved_voice.clone();
        self.writes.apply_patch("tts.voice", &mut voice);
        let engine = engine_of(&voice);
        // In-app VOICEVOX reads local files only (no network, no worker start): check when entering
        // the page with it and whenever its runtime or downloaded voice packs change.
        if engine == VOICEVOX_CORE {
            let mut packs: Vec<String> = self.downloads.downloaded_models(VOICEVOX_TARGET).into_iter().map(|m| m.id.clone()).collect();
            packs.sort();
            let inventory = (self.runtimes.is_installed(VOICEVOX_RUNTIME), packs);
            if self.voicevox_inventory.as_ref() != Some(&inventory) {
                self.voicevox_inventory = Some(inventory);
                self.check_in_app_voicevox(link);
            }
        } else {
            self.voicevox_inventory = None;
        }
        // Query `/get/data/tts_model_options` only for bundled speech.cpp servers already running.
        // Never auto-query while a `tts.voice` save is unsettled or while the persisted setting
        // still points to an external server, because the core reads persisted settings and would
        // otherwise connect to the external URL without explicit user action.
        let saved_engine = engine_of(&saved_voice);
        let voice_settled = !self.writes.has_unsettled("tts.voice");
        for role in [Role::Japanese, Role::Multilingual] {
            let ready_server = self.server_state.as_ref().and_then(|state| {
                let row = state.get(role.profile())?;
                if row.get("state").and_then(Value::as_str) != Some("ready") {
                    return None;
                }
                let generation = row.get("generation").and_then(Value::as_u64).unwrap_or(0);
                let base_url = row.get("base_url").and_then(Value::as_str).unwrap_or_default().to_owned();
                (!base_url.is_empty()).then_some((generation, base_url))
            });
            let Some(key) = ready_server else {
                // Server stopped or not ready: discard stale options so the field falls back to text input.
                self.model_options_data[role.index()] = None;
                self.model_options_asked[role.index()] = None;
                continue;
            };
            if self.model_options_data[role.index()].as_ref().is_some_and(|row| {
                row.get("server_generation").and_then(Value::as_u64) != Some(key.0)
                    || row.get("base_url").and_then(Value::as_str) != Some(key.1.as_str())
            }) {
                self.model_options_data[role.index()] = None;
            }
            if !voice_settled {
                continue;
            }
            if role == Role::Japanese && saved_engine != SPEECHCPP {
                continue;
            }
            if saved_voice.get(role.server_field()).and_then(Value::as_str) != Some("bundled") {
                continue;
            }
            if self.model_options_asked[role.index()].as_ref() != Some(&key) {
                self.model_options_asked[role.index()] = Some(key);
                self.read_model_options(link, role);
            }
        }
        let wait = min_wait(dl_wait, rt_wait);
        let waiting = self.writes.is_pending("tts.voice")
            || self.writes.is_pending(rows::JAPANESE_URL)
            || self.writes.is_pending(rows::MULTILINGUAL_URL)
            || self.writes.is_pending(rows::JAPANESE_AUTH_KEY)
            || self.writes.is_pending(rows::MULTILINGUAL_AUTH_KEY)
            || self.devices.is_pending()
            || self.servers.is_pending()
            || self.engine_check.is_pending()
            || self.model_options.iter().any(RequestSlot::is_pending)
            || self.external_check.iter().any(RequestSlot::is_pending)
            || self.external_secrets.iter().any(RemoteSecret::is_pending);
        match (wait, waiting) {
            (Some(wait), _) => Some(wait),
            (None, true) => Some(Duration::from_millis(100)),
            (None, false) => None,
        }
    }

    /// The page is no longer shown: what was typed and not saved is saved now, as when the
    /// keyboard leaves its field, and the page reads again when it is shown next. Its host calls
    /// this for every frame that draws another page.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        let mut voice = config.get("VOICE_SETTINGS");
        self.writes.apply_patch("tts.voice", &mut voice);
        let mut fields = Map::new();
        self.external_destinations = [Destination::default(), Destination::default()];
        for (id, typed) in self.texts.take_left() {
            if let Some((field, value)) = text_change(id, &typed, &voice) {
                fields.insert(field.into(), json!(value));
            }
        }
        if !fields.is_empty()
            && let Some(link) = link
        {
            self.send_voice(link, Value::Object(fields), Changed::default());
        }
        self.sliders.clear();
        self.asked = false;
    }

    fn read_devices(&mut self, link: &CoreLink) {
        self.devices.send_command(
            link,
            CoreCommand::GetVoiceOutputDevices(VoiceOutputDevicesQuery { talk_ai: false }),
        );
    }

    fn read_servers(&mut self, link: &CoreLink) {
        self.servers.send_command(link, CoreCommand::GetSpeechServerState);
    }

    /// Checks in-app VOICEVOX (worker, runtime and downloaded voice packs). Reads local disk only.
    fn check_in_app_voicevox(&mut self, link: &CoreLink) {
        self.engine_check.ask(link, VOICEVOX_CORE, "");
    }

    /// Queries `/get/data/tts_model_options` for a ready bundled speech.cpp server.
    fn read_model_options(&mut self, link: &CoreLink, role: Role) {
        self.options_sent += 1;
        let tts_role = match role {
            Role::Japanese => TtsRole::Japanese,
            Role::Multilingual => TtsRole::Multilingual,
        };
        let query = TtsModelQuery {
            role: tts_role,
            request_id: Some(format!("cpui-tts-opt-{}", self.options_sent)),
        };
        self.model_options[role.index()].send_command(link, CoreCommand::GetTtsModelOptions(Some(query)));
    }

    /// Whether this build offers in-app VOICEVOX (the core lists its runtime only when the worker ships).
    fn in_app_voicevox_offered(&self) -> bool {
        self.runtimes.has(VOICEVOX_RUNTIME)
    }

    /// Sends a change of the settings: only the fields it changes. Later edits wait behind the first patch.
    fn send_voice(&mut self, link: &CoreLink, fields: Value, changed: Changed) -> bool {
        if !link.is_ready() {
            return false;
        }
        self.voice_changed = changed;
        let Some(patch) = TtsPatch::new(fields) else {
            self.voice_refusal = Some(code_words("VOICE_SETTINGS_INVALID"));
            return false;
        };
        self.voice_refusal = None;
        patch.write(link, &mut self.writes)
    }

    /// What the core refused of the last change, where it was made at `place`.
    fn refused_at(&self, place: Changed) -> Option<String> {
        self.voice_refusal.clone().filter(|_| self.voice_changed == place)
    }

    /// Draws what is read aloud, where it plays and the engine that reads Japanese: the rows the
    /// virtual microphone's row follows.
    pub fn show_main(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let mut voice = config.get("VOICE_SETTINGS");
        self.writes.apply_patch("tts.voice", &mut voice);
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let ready = link.is_some_and(CoreLink::is_ready);
        let off = !ready;
        let mut change: Option<(Changed, Value)> = None;
        let (mode_refused, slot_refused, output_refused) =
            (self.refused_at(Changed::Mode), self.refused_at(Changed::Slot), self.refused_at(Changed::Output));

        page.section(ui, sections::TTS_MAIN, |ui, page| {
            let tts_hint = own_text::DESCRIPTION.to_string();
            setting_group_with_hint(ui, theme, &astarot_i18n::keys::cpui::TTS_GROUP.to_string(), Some(&tts_hint), |ui| {
                let modes = [("off", voice::OFF), ("original", voice::WIRED)].map(|(id, name)| (id.to_owned(), name.to_string()));
                let mode = source_switch(&of("mode"));
                if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { blocked: None, id: rows::MODE, label: voice::MODE, description: None, value: mode, options: &modes, disabled: off, refusal: mode_refused.as_deref() }) {
                    change = Some((Changed::Mode, json!({ "mode": chosen })));
                }
                // Multiple translations share a port. Keep the selected destination independent of wiring.
                let enabled = mode != "off" || of("mic_mode") != "off";
                let tab = config.read(keys::SELECTED_TAB_NO);
                let targets = config.read(keys::SELECTED_TARGET_LANGUAGES);
                let slots = translation_slots(targets.tab(&tab));
                let slot = of("target_slot");
                if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { blocked: (!enabled).then_some(voice::ENABLE_INPUT), id: rows::TARGET_SLOT, label: voice::TARGET_SLOT, description: None, value: &slot, options: &slots, disabled: off || !enabled, refusal: slot_refused.as_deref() }) {
                    change = Some((Changed::Slot, json!({ "target_slot": chosen })));
                }
                if let Some(fields) = self.show_output(ui, theme, page, &voice, link, off) {
                    change = Some((Changed::Output, fields));
                }
                said_under(ui, theme, None, output_refused.as_deref());
                // A refusal says it already.
                if output_refused.is_none() && output_required(&voice) {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Warning} message={&voice_ui::OUTPUT_REQUIRED.to_string()} />
                    });
                }
            });
        });

        if let (Some((changed, fields)), Some(link)) = (change, link)
            && self.send_voice(link, fields, changed)
        {
            ui.request_repaint();
        }
    }

    /// Draws the engine that reads Japanese and the servers of speech.cpp with their voices: the
    /// rows that follow the virtual microphone's row.
    pub fn show_engines(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let mut voice = config.get("VOICE_SETTINGS");
        self.writes.apply_patch("tts.voice", &mut voice);
        let ready = link.is_some_and(CoreLink::is_ready);
        let off = !ready;
        let mut change: Option<Value> = None;

        page.section(ui, sections::TTS_ENGINE, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(speech_servers::JAPANESE).to_string()}>
                    {
                        let engine = engine_of(&voice);
                        let is_linux = config.environment().platform == Platform::Linux;
                        let in_app_offered = self.in_app_voicevox_offered();
                        let mut engines: Vec<(String, String)> = vec![(SPEECHCPP.to_owned(), voice_ui::engine::SPEECHCPP.to_string())];
                        if in_app_offered || engine == VOICEVOX_CORE {
                            engines.push((VOICEVOX_CORE.to_owned(), voice_ui::engine::VOICEVOX_CORE.to_string()));
                        }
                        engines.extend(INSTALLED_ENGINES.iter().map(|item| {
                            let label = if item.id == "voicevox" {
                                voice_ui::engine::VOICEVOX_EXTERNAL.to_string()
                            } else {
                                item.name.to_owned()
                            };
                            (item.id.to_owned(), label)
                        }));
                        if is_linux || engine == IRODORI_CPU {
                            engines.push((IRODORI_CPU.to_owned(), voice_ui::engine::IRODORI_CPU.to_string()));
                        }
                        let description = if engine == VOICEVOX_CORE {
                            voice_ui::engine::DESCRIPTION_VOICEVOX_CORE
                        } else if engine == IRODORI_CPU {
                            voice_ui::engine::DESCRIPTION_IRODORI_CPU
                        } else if installed_engine(&engine).is_some() {
                            voice_ui::engine::DESCRIPTION
                        } else {
                            voice_ui::engine::DESCRIPTION_SPEECHCPP
                        };
                        let row = ChoiceRow { blocked: None, id: rows::ENGINE, label: voice_ui::engine::LABEL, description: Some(description), value: &engine, options: &engines, disabled: off, refusal: None };
                        if let Some(chosen) = choice_row(ui, theme, page, row) {
                            change = Some(engine_change(&chosen));
                            // The engine chosen is checked at once, as the shipping page does: the user
                            // asked for it.
                            if let Some(link) = link {
                                if chosen == VOICEVOX_CORE {
                                    self.check_in_app_voicevox(link);
                                } else if let Some(installed) = installed_engine(&chosen) {
                                    let url = voice.get(installed.url_field).and_then(Value::as_str).unwrap_or(installed.example).to_owned();
                                    self.engine_check.ask(link, installed.id, &url);
                                }
                            }
                        }
                        // In-app VOICEVOX: status, compute device (Windows), voice list and ADR-019 credits/terms.
                        if engine == VOICEVOX_CORE
                            && let Some(fields) = self.show_in_app_voicevox(ui, theme, page, &voice, link, off)
                        {
                            change = Some(fields);
                        }
                        if self.reading_engine != engine {
                            for id in [rows::SPEED, rows::VOLUME, rows::PITCH, rows::INTONATION] {
                                self.sliders.forget(id);
                            }
                            self.reading_engine.clone_from(&engine);
                        }
                        for control in reading_controls(&engine, &voice) {
                            let row = SliderRow {
                                blocked: None, id: control.id, label: control.label, description: None,
                                value: control.value, min: control.min, max: control.max, step: 1,
                                said: &ReadingControl::decimal, disabled: off, refusal: None,
                            };
                            if let Some(ticks) = slider_row(ui, theme, page, &mut self.sliders, row) {
                                change = Some(control.patch(ticks));
                            }
                        }
                        // In-app irodori-cpu (Linux only, ADR-031): Irodori-TTS v5 model, codec decoder,
                        // precision, CPU threads, low-memory mode, voice and caption.
                        if engine == IRODORI_CPU
                            && let Some(fields) = self.show_irodori_cpu(ui, theme, page, config, link, &voice, off, is_linux)
                        {
                            change = Some(fields);
                        }
                        // The Japanese server of speech.cpp matters only while speech.cpp reads Japanese.
                        if engine == SPEECHCPP {
                            if let Some(fields) = self.show_server(ui, theme, page, config, link, &voice, off, Role::Japanese) {
                                change = Some(fields);
                            }
                        }
                    }
                </setting_group>
                <setting_group title={&tr!(speech_servers::MULTILINGUAL).to_string()}>
                    {
                        if let Some(fields) = self.show_server(ui, theme, page, config, link, &voice, off, Role::Multilingual) {
                            change = Some(fields);
                        }
                    }
                </setting_group>
            });
            said_under(ui, theme, None, self.refused_at(Changed::Engines).as_deref());
        });

        if let (Some(fields), Some(link)) = (change, link)
            && self.send_voice(link, fields, Changed::Engines)
        {
            ui.request_repaint();
        }
    }

    /// The output device, with the button that lists the devices again. Answers the change.
    fn show_output(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, link: Option<&CoreLink>, off: bool) -> Option<Value> {
        let saved = voice.get("output_device").and_then(Value::as_str).unwrap_or_default().to_owned();
        // The managed route brings its own output.
        let managed = voice.get("routing").and_then(Value::as_str) == Some("managed");
        let options = device_options(self.device_list.as_deref().unwrap_or_default(), &saved, voice::SELECT_OUTPUT);
        let disabled = off || managed || self.device_list.is_none();
        let row = ChoiceRow {
            blocked: (self.device_list.is_none() && self.device_error.is_none()).then_some(feedback::LOADING),
            id: rows::OUTPUT_DEVICE,
            label: voice::OUTPUT_DEVICE,
            description: Some(voice_ui::OUTPUT_HINT),
            value: &saved,
            options: &options,
            disabled,
            refusal: self.device_error.as_deref(),
        };
        let again = Again { words: voice::REFRESH, disabled: link.is_none_or(|link| !link.is_ready()) || self.devices.is_pending() };
        let (chosen, refresh) = listed_choice_row(ui, theme, page, row, again);
        if refresh && let Some(link) = link {
            self.read_devices(link);
            ui.request_repaint();
        }
        chosen.map(|chosen| json!({ "output_device": chosen }))
    }

    /// The server of a role of speech.cpp, its model (when bundled), and its voice. Answers the change.
    #[allow(clippy::too_many_arguments)]
    fn show_server(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, voice: &Value, off: bool, role: Role) -> Option<Value> {
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let server = if of(role.server_field()) == "external" { "external" } else { "bundled" }.to_owned();
        let servers = [("bundled", speech_servers::BUNDLED), ("external", speech_servers::EXTERNAL)].map(|(id, name)| (id.to_owned(), name.to_string()));
        let mut change = None;
        let row = ChoiceRow { blocked: None, id: role.server_row(), label: role.server_label(), description: None, value: &server, options: &servers, disabled: off, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ (role.server_field()): chosen }));
        }
        // When using the bundled server, let the user choose among downloaded catalog models for this profile.
        let model = if model_row_visible(role.model_row(), voice) {
            self.show_profile_model(ui, theme, page, config, link, role)
        } else {
            None
        };
        let pdd = matches!(model.as_deref(), Some("irodori-v5-pdd4-q8" | "irodori-v5-pdd2-q8"));
        if pdd {
            let decoders = [
                ("original", own_text::DECODER_ORIGINAL),
                ("w384-48k", own_text::DECODER_W384),
                ("w768-48k", own_text::DECODER_W768),
            ].map(|(id, label)| (id.to_owned(), label.to_string()));
            let row = ChoiceRow {
                blocked: None,
                id: rows::CODEC_DECODER,
                label: own_text::CODEC_DECODER,
                description: Some(own_text::CODEC_DECODER_DESC),
                value: voice["japanese_codec_decoder"].as_str().unwrap_or("original"),
                options: &decoders,
                disabled: off,
                refusal: None,
            };
            if let Some(chosen) = choice_row(ui, theme, page, row) {
                change = Some(json!({ "japanese_codec_decoder": chosen }));
            }
        }
        // The voice: from the ready bundled server's listed voices when known, otherwise text input.
        let saved = of(role.voice_field());
        let shown = voice_shown(&saved);
        let listed_voices = self.listed_model_voices(role, &server);
        if !listed_voices.is_empty() {
            // The text field is not drawn while the list is shown: drop its stale typed text.
            self.texts.forget(role.voice_row());
            let mut options = Vec::with_capacity(listed_voices.len() + 1);
            if !listed_voices.iter().any(|(id, _)| id == &saved) {
                let display = if saved == "none" || saved.is_empty() {
                    voice_ui::VOICE_NONE.to_string()
                } else {
                    saved.clone()
                };
                options.push((saved.clone(), tr!(voice_ui::VOICE_NOT_LISTED, name = display).to_string()));
            }
            options.extend(listed_voices);
            let row = ChoiceRow {
                blocked: None,
                id: role.voice_row(),
                label: role.voice_label(),
                description: None,
                value: &saved,
                options: &options,
                disabled: off,
                refusal: None,
            };
            if let Some(chosen) = choice_row(ui, theme, page, row) {
                change = Some(json!({ (role.voice_field()): chosen }));
            }
        } else {
            let takes_caption = pdd || model.as_deref() == Some("irodori-v5-q8");
            let hint = if takes_caption { own_text::REFERENCE_HINT } else { voice_ui::VOICE_LIST_HINT };
            // An empty voice is no reference recording in both roles. The multilingual default
            // name is not shown: clearing the field saves "none", so the name would promise a
            // voice that is not in use.
            if let Some(typed) = self.edit_text(ui, theme, page, role.voice_row(), role.voice_label(), &hint.to_string(), shown, off, Some(voice_ui::VOICE_NONE.to_string())) {
                match voice_to_save(&typed) {
                    Some(name) if name != saved => {
                        self.texts.sent(role.voice_row());
                        change = Some(json!({ (role.voice_field()): name }));
                    }
                    Some(_) => self.texts.sent(role.voice_row()),
                    None => self.texts.set_problem(role.voice_row(), Some(own_text::VOICE_INVALID.to_string())),
                }
            }
        }
        let takes_caption = pdd || model.as_deref() == Some("irodori-v5-q8");
        if role == Role::Japanese {
            if takes_caption && shown.is_empty() {
                let caption = of("japanese_voice_caption");
                if let Some(typed) = self.edit_text(ui, theme, page, rows::VOICE_CAPTION, own_text::VOICE_CAPTION, &own_text::VOICE_CAPTION_DESC.to_string(), &caption, off, Some(example_placeholder(&voice_ui::VOICE_CAPTION_EXAMPLE.to_string()))) {
                    if valid_voice_caption(typed.trim()) {
                        self.texts.sent(rows::VOICE_CAPTION);
                        if typed.trim() != caption {
                            change = Some(json!({ "japanese_voice_caption": typed.trim() }));
                        }
                    } else {
                        self.texts.set_problem(rows::VOICE_CAPTION, Some(own_text::VOICE_CAPTION_INVALID.to_string()));
                    }
                }
            } else {
                self.texts.forget(rows::VOICE_CAPTION);
            }
        }
        change
    }

    /// Draws the rest of the page after the virtual microphone's row: the installed engines and
    /// the external servers, the models on this PC, the way to the voice route, and "More
    /// settings". Answers the page the user asked to go to.
    #[allow(clippy::too_many_arguments)]
    pub fn show_rest(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) -> Option<PageId> {
        let mut voice = config.get("VOICE_SETTINGS");
        self.writes.apply_patch("tts.voice", &mut voice);
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let ready = link.is_some_and(CoreLink::is_ready);
        let off = !ready;
        let engine = engine_of(&voice);
        let mut change: Option<Value> = None;
        let mut open: Option<&'static str> = None;
        let mut go_to = None;

        // What the user runs: an installed engine, and the servers of speech.cpp started apart.
        let installed = installed_engine(&engine);
        let japanese_external = engine == SPEECHCPP && of("japanese_server") == "external";
        let multilingual_external = of("multilingual_server") == "external";
        if installed.is_some() || japanese_external || multilingual_external {
            page.section(ui, sections::TTS_EXTERNAL, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(page_text::external_section::LABEL).to_string()}>
                        {
                            describe(ui, theme, &page_text::external_section::DESC.to_string());
                            if let Some(installed) = installed {
                                let (fields, link_asked) = self.show_installed(ui, theme, page, &voice, link, off, installed);
                                change = change.take().or(fields);
                                open = open.or(link_asked);
                            }
                            for (role, shown) in [(Role::Japanese, japanese_external), (Role::Multilingual, multilingual_external)] {
                                if shown {
                                    self.show_external_speechcpp_role(ui, theme, page, &voice, link, off, role);
                                }
                            }
                            if japanese_external || multilingual_external {
                                show_remote_command_hint(ui, theme, "speech serve --host 0.0.0.0 --port 8080 --model <tts.gguf>");
                            }
                        }
                    </setting_group>
                });
            });
        }

        let in_app_offered = self.in_app_voicevox_offered();
        if engine == VOICEVOX_CORE && !self.voicevox_auto_opened && self.downloads.downloaded_models(VOICEVOX_TARGET).is_empty() {
            self.voicevox_open = true;
            self.voicevox_auto_opened = true;
        }
        page.section(ui, sections::TTS_LOCAL, |ui, page| {
            // Put in-app VOICEVOX setup first when it is the chosen engine so users land directly on
            // its runtime and voice packs; keep speech.cpp first otherwise.
            if in_app_offered && engine == VOICEVOX_CORE {
                self.show_in_app_voicevox_setup(ui, theme, page, config, link, urls, now);
            }
            ui.key("tts-local-speechcpp", |ui| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(page_text::local_section::LABEL).to_string()}>
                        {
                            describe(ui, theme, &page_text::local_section::DESC.to_string());
                            self.show_servers(ui, theme, page, link, engine == SPEECHCPP);
                            let on = config.get("START_SPEECH_SERVERS_AT_LAUNCH").as_bool() == Some(true);
                            let row = SwitchRow { id: rows::START_AT_LAUNCH, label: speech_servers::START_AT_LAUNCH, description: Some(speech_servers::START_AT_LAUNCH_HELP), on, name: "start_speech_servers_at_launch", blocked: None };
                            switch_row(ui, theme, page, &mut self.writes, link, row);
                            page.section(ui, sections::TTS_DOWNLOADS, |ui, page| {
                                self.downloads.wait_for_list(ui, page, rows::DOWNLOADS, ready);
                                segal_cpui::view!(ui, theme, {
                                    <col class="w-full gap-xs">
                                        {
                                            describe(ui, theme, &download_text::HELP.to_string());
                                            if let Some(refusal) = self.downloads.refusal() {
                                                segal_cpui::view!(ui, theme, {
                                                    <status_readout tone={ReadoutTone::Failed} message={&refusal} />
                                                });
                                            }
                                            self.downloads.use_devices(config);
                                            let mut action = RowAction::default();
                                            if self.downloads.models().is_empty() {
                                                action.merge(self.downloads.show_rows(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), None));
                                            } else {
                                                action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "japanese", &mut self.japanese_open));
                                                action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "multilingual", &mut self.multilingual_open));
                                                if config.environment().platform == Platform::Linux || engine == IRODORI_CPU {
                                                    action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), CODEC_DECODER_TARGET, &mut self.codec_decoder_open));
                                                }
                                            }
                                            self.downloads.register_scroll_anchors(page);
                                            self.pressed.merge(action);
                                        }
                                    </col>
                                });
                            });
                        }
                    </setting_group>
                });
            });
            if in_app_offered && engine != VOICEVOX_CORE {
                self.show_in_app_voicevox_setup(ui, theme, page, config, link, urls, now);
            }
        });

        // The route the voice takes, set on the Device page.
        page.section(ui, sections::TTS_ROUTE, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(voice::ROUTING).to_string()}>
                    {
                        let route = if of("routing") == "managed" { voice::ROUTING_MANAGED } else { voice::ROUTING_EXTERNAL };
                        let current = tr!(voice_ui::ROUTE_CURRENT, route = route.to_string()).to_string();
                        if page_pointer(ui, theme, page, &voice::ROUTING.to_string(), Some(&current), &voice_ui::EDIT_ROUTE.to_string()) {
                            go_to = Some(PageId::Device);
                        }
                    }
                </setting_group>
            });
        });

        page.advanced(ui, |ui, page| {
            page.section(ui, sections::TTS_MONITOR, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(voice_ui::MONITOR_HEADING).to_string()}>
                        {
                            describe(ui, theme, &voice::MONITOR_HINT.to_string());
                            if let Some(fields) = self.show_monitor(ui, theme, page, &voice, off) {
                                change = Some(fields);
                            }
                        }
                    </setting_group>
                });
            });
            page.section(ui, sections::TTS_MIC, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(voice::MIC_MODE).to_string()}>
                        {
                            if let Some(fields) = self.show_mic(ui, theme, page, &voice, off) {
                                change = Some(fields);
                            }
                            said_under(ui, theme, None, self.refused_at(Changed::More).as_deref());
                        }
                    </setting_group>
                });
            });
        });

        if let Some(url) = &self.link_failed {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={&tr!(download_text::LINK_ERROR).to_string()} />
            });
            // i18n-exempt: a URL to copy
            segal_cpui::view!(ui, theme, {
                <text class="font-mono w-full text-description select-text">{url}</text>
            });
        }
        if let Some(url) = open.map(str::to_owned).or_else(|| self.pending_url.take()) {
            self.link_failed = urls.open(&url).is_err().then_some(url);
            ui.request_repaint();
        }
        if let (Some(fields), Some(link)) = (change, link)
            && self.send_voice(link, fields, Changed::More)
        {
            ui.request_repaint();
        }
        let pressed = std::mem::take(&mut self.pressed);
        self.downloads.after_rows(ui, theme, Some(config), link, urls, now, pressed);
        go_to
    }

    /// In-app `irodori-cpu` (Linux only, ADR-031): Irodori-TTS v5 model selector, codec decoder
    /// (including `fast-24k`), computation precision, CPU threads, low-memory mode, voice and caption.
    #[allow(clippy::too_many_arguments)]
    fn show_irodori_cpu(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        voice: &Value,
        off: bool,
        is_linux: bool,
    ) -> Option<Value> {
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut change = None;
        if !is_linux {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&own_text::IRODORI_CPU_LINUX_ONLY.to_string()} />
            });
        }
        let model = self.show_profile_model_filtered(ui, theme, page, config, link, Role::Japanese, true);
        let pdd = matches!(model.as_deref(), Some("irodori-v5-pdd4-q8" | "irodori-v5-pdd2-q8"));
        let mut decoders = vec![("original".to_owned(), own_text::DECODER_ORIGINAL.to_string())];
        if pdd {
            decoders.push(("w384-48k".to_owned(), own_text::DECODER_W384.to_string()));
            decoders.push(("w768-48k".to_owned(), own_text::DECODER_W768.to_string()));
        }
        decoders.push(("fast-24k".to_owned(), own_text::DECODER_FAST_24K.to_string()));
        let saved_decoder = voice["japanese_codec_decoder"].as_str().unwrap_or("original");
        let row = ChoiceRow {
            blocked: None,
            id: rows::CODEC_DECODER,
            label: own_text::CODEC_DECODER,
            description: Some(own_text::CODEC_DECODER_DESC),
            value: saved_decoder,
            options: &decoders,
            disabled: off,
            refusal: None,
        };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "japanese_codec_decoder": chosen }));
        }
        if saved_decoder == "fast-24k" && !self.downloads.is_downloaded(IRODORI_FAST_24K_ID) {
            self.codec_decoder_open = true;
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&own_text::IRODORI_CPU_FAST_24K_NOTE.to_string()} />
            });
        }
        let precisions = [
            ("int8", own_text::IRODORI_CPU_PRECISION_INT8),
            ("bf16", own_text::IRODORI_CPU_PRECISION_BF16),
            ("f32", own_text::IRODORI_CPU_PRECISION_F32),
        ]
        .map(|(id, label)| (id.to_owned(), label.to_string()));
        let saved_precision = voice["irodori_cpu_precision"].as_str().unwrap_or("int8");
        let row = ChoiceRow {
            blocked: None,
            id: rows::IRODORI_CPU_PRECISION,
            label: own_text::IRODORI_CPU_PRECISION,
            description: Some(own_text::IRODORI_CPU_PRECISION_DESC),
            value: saved_precision,
            options: &precisions,
            disabled: off,
            refusal: None,
        };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "irodori_cpu_precision": chosen }));
        }
        let saved_threads = voice["irodori_cpu_threads"].as_str().unwrap_or("auto");
        let mut thread_options: Vec<(String, String)> = vec![("auto".to_owned(), own_text::IRODORI_CPU_THREADS_AUTO.to_string())];
        for n in ["2", "4", "6", "8", "12", "16"] {
            thread_options.push((n.to_owned(), n.to_owned()));
        }
        if !thread_options.iter().any(|(id, _)| id == saved_threads) {
            thread_options.push((saved_threads.to_owned(), saved_threads.to_owned()));
        }
        let row = ChoiceRow {
            blocked: None,
            id: rows::IRODORI_CPU_THREADS,
            label: own_text::IRODORI_CPU_THREADS,
            description: Some(own_text::IRODORI_CPU_THREADS_DESC),
            value: saved_threads,
            options: &thread_options,
            disabled: off,
            refusal: None,
        };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "irodori_cpu_threads": chosen }));
        }
        let low_mem_options = [
            ("off", voice::OFF),
            ("on", astarot_i18n::keys::node_graph::STATUS_ON),
        ]
        .map(|(id, label)| (id.to_owned(), label.to_string()));
        let saved_low_mem = if voice["irodori_cpu_low_memory"].as_str() == Some("on") { "on" } else { "off" };
        let row = ChoiceRow {
            blocked: None,
            id: rows::IRODORI_CPU_LOW_MEMORY,
            label: own_text::IRODORI_CPU_LOW_MEMORY,
            description: Some(own_text::IRODORI_CPU_LOW_MEMORY_DESC),
            value: saved_low_mem,
            options: &low_mem_options,
            disabled: off,
            refusal: None,
        };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "irodori_cpu_low_memory": chosen }));
        }
        let saved_voice = of("japanese_voice");
        let shown = voice_shown(&saved_voice);
        if let Some(typed) = self.edit_text(
            ui,
            theme,
            page,
            rows::JAPANESE_VOICE,
            voice::JAPANESE_VOICE,
            &own_text::REFERENCE_HINT.to_string(),
            shown,
            off,
            Some(voice_ui::VOICE_NONE.to_string()),
        ) {
            match voice_to_save(&typed) {
                Some(name) if name != saved_voice => {
                    self.texts.sent(rows::JAPANESE_VOICE);
                    change = Some(json!({ "japanese_voice": name }));
                }
                Some(_) => self.texts.sent(rows::JAPANESE_VOICE),
                None => self.texts.set_problem(rows::JAPANESE_VOICE, Some(own_text::VOICE_INVALID.to_string())),
            }
        }
        let takes_caption = pdd || model.as_deref() == Some("irodori-v5-q8");
        if takes_caption && shown.is_empty() {
            let caption = of("japanese_voice_caption");
            if let Some(typed) = self.edit_text(
                ui,
                theme,
                page,
                rows::VOICE_CAPTION,
                own_text::VOICE_CAPTION,
                &own_text::VOICE_CAPTION_DESC.to_string(),
                &caption,
                off,
                Some(example_placeholder(&voice_ui::VOICE_CAPTION_EXAMPLE.to_string())),
            ) {
                if valid_voice_caption(typed.trim()) {
                    self.texts.sent(rows::VOICE_CAPTION);
                    if typed.trim() != caption {
                        change = Some(json!({ "japanese_voice_caption": typed.trim() }));
                    }
                } else {
                    self.texts.set_problem(rows::VOICE_CAPTION, Some(own_text::VOICE_CAPTION_INVALID.to_string()));
                }
            }
        } else {
            self.texts.forget(rows::VOICE_CAPTION);
        }
        change
    }

    /// The downloaded speech.cpp model chosen for a bundled TTS profile (`japanese` or
    /// `multilingual`), applied through `/run/check_model_download` and `/run/apply_model_download`.
    fn show_profile_model(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, role: Role) -> Option<String> {
        self.show_profile_model_filtered(ui, theme, page, config, link, role, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn show_profile_model_filtered(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        role: Role,
        irodori_v5_only: bool,
    ) -> Option<String> {
        let target = role.profile();
        let saved_path = config
            .get("SPEECH_SERVER_SETTINGS")
            .get("profiles")
            .and_then(|profiles| profiles.get(target))
            .and_then(|profile| profile.get("model"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let pick = self.downloads.recommendations(Some(config)).voice.filter(|pick| pick.model.target == target);
        let mut downloaded = self.downloads.model_options(target, pick);
        if irodori_v5_only {
            downloaded.retain(|(id, _)| is_irodori_v5_model(id));
        }
        let matched = self.downloads.find_by_path(target, &saved_path).map(|model| model.id.clone());
        let mut options: Vec<(String, String)> = Vec::new();
        let value = if let Some(id) = &matched {
            id.clone()
        } else if saved_path.trim().is_empty() {
            options.push((String::new(), source_models::UNSET.to_string()));
            String::new()
        } else {
            options.push((saved_path.clone(), realtime_text::LISTENING_OWN_FILE.to_string()));
            saved_path.clone()
        };
        options.extend(downloaded.iter().cloned());
        let ready = link.is_some_and(CoreLink::is_ready);
        let busy_message = link.filter(|link| link.backend().core().model_target_busy(target))
            .map(|_| crate::model_downloads::error_words("model_target_busy"));
        let disabled = !ready || self.downloads.is_busy() || downloaded.is_empty() || busy_message.is_some();
        let description = if downloaded.is_empty() && !self.downloads.models().is_empty() { own_text::MODEL_NONE } else { own_text::MODEL_DESC };
        let row = ChoiceRow {
            blocked: None,
            id: role.model_row(),
            label: role.model_label(),
            description: Some(description),
            value: &value,
            options: &options,
            disabled,
            refusal: busy_message.as_deref(),
        };
        let chosen = working_choice_row(ui, theme, page, row, self.downloads.field_work(target).as_ref());
        if let Some(reason) = pick.and_then(|pick| pick.selected_reason(&value)) {
            describe(ui, theme, &reason);
        }
        if let Some(chosen) = chosen
            && downloaded.iter().any(|(id, _)| *id == chosen)
            && let Some(link) = link
        {
            let now = self.last_now.unwrap_or_else(Instant::now);
            self.downloads.use_model(link, &chosen, false, config, now);
            ui.request_repaint();
        }
        matched
    }

    /// An installed engine: its pages, its address with the button that checks it, what the
    /// check found, and its voice. Answers the change and the page to open.
    #[allow(clippy::too_many_arguments)]
    fn show_installed(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, link: Option<&CoreLink>, off: bool, engine: InstalledEngine) -> (Option<Value>, Option<&'static str>) {
        let mut open = None;
        segal_cpui::view!(ui, theme, {
            <col class="gap-xs">
                {
                    let site = tr!(voice_ui::engine::SITE, engine = engine.name).to_string();
                    let button = ui.button(&site).icon_end(cpui::IconName::ExternalLink).small().outline().response();
                    page.tab_stop(&button);
                    if button.clicked() {
                        open = Some(engine.site);
                    }
                    for link in engine.terms {
                        let words = link.label.to_string();
                        let button = ui.button(&words).icon_end(cpui::IconName::ExternalLink).small().outline().aria_label(&[engine.name, words.as_str()].join(": ")).response();
                        page.tab_stop(&button);
                        if button.clicked() {
                            open = Some(link.url);
                        }
                    }
                }
            </col>
        });
        let mut change = self.show_url(ui, theme, page, voice, off, rows::ENGINE_URL, engine.url_field, voice_ui::engine::URL, engine.example);
        let saved_engine_url = voice.get(engine.url_field).and_then(Value::as_str).unwrap_or(engine.example);
        show_plaintext_lan_warning(ui, theme, saved_engine_url);

        // The check: at the saved address, only when it is asked for.
        let checking = self.engine_check.is_pending();
        // The answer of a check of this engine at the address saved now: after a change of the
        // address, the voices of the address before are not offered.
        let saved_url = voice.get(engine.url_field).and_then(Value::as_str).unwrap_or(engine.example).to_owned();
        let result = self.engine_check.answer(engine.id, &saved_url).cloned();
        let ready = link.is_some_and(CoreLink::is_ready);
        let words = voice_ui::engine::RECHECK.to_string();
        let disabled = !ready || checking;
        let mut recheck = false;
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    let button = ui.button(&words).small().outline().disabled(disabled).aria_label(&[engine.name, words.as_str()].join(": ")).response();
                    if !disabled {
                        page.tab_stop(&button);
                    }
                    recheck = button.clicked() && !disabled;
                    let (tone, said) = engine_voices::installed_readout(engine, result.as_ref(), checking);
                    if checking {
                        segal_cpui::loading_readout(ui, theme, &said, 0);
                    } else {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={tone} message={&said} />
                        });
                    }
                }
            </col>
        });
        // "Check again" pressed as the address was changed checks the new address once it is
        // saved; a refused address is said, and nothing is checked.
        if recheck && (change.is_some() || self.writes.is_pending("tts.voice")) {
            self.check_after_save = Some(engine.id);
        } else if recheck && let Some(link) = link {
            self.engine_check.ask(link, engine.id, &saved_url);
            ui.request_repaint();
        }
        if self.check_after_save == Some(engine.id) && change.is_none() && !self.writes.is_pending("tts.voice") {
            self.check_after_save = None;
            if self.voice_refusal.is_none()
                && let Some(link) = link
            {
                self.engine_check.ask(link, engine.id, &saved_url);
                ui.request_repaint();
            }
        }

        // The voice, among the ones the check listed. The saved one stays while the engine is
        // off or has changed its list.
        let saved = saved_engine_voice(voice);
        let voices = engine_voices::voices(result.as_ref());
        let options = engine_voices::options(engine.id, voices, Some(&saved));
        let shown = engine_voices::shown_id(engine.id, voices, &saved);
        let row = ChoiceRow { blocked: (options.len() < 2).then_some(feedback::CHECK_VOICES), id: rows::ENGINE_VOICE, label: voice_ui::engine::VOICE, description: None, value: &shown, options: &options, disabled: off || options.len() < 2, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(engine_voice_change(&engine_voices::chosen(voices, &chosen)));
        }
        // Reached, but without a voice: that the list could not be read is said apart.
        match result.as_ref().and_then(engine_voices::no_voices) {
            Some((ReadoutTone::Info, words)) => describe(ui, theme, &words.to_string()),
            Some((tone, words)) => {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={tone} message={&words.to_string()} />
                });
            }
            None => {}
        }
        // Keep the external engine's credit and terms reminder in sight under its voice (ADR-008, #614).
        if let Some(credit) = engine_voices::engine_credit(engine.id) {
            describe(ui, theme, &credit);
        }
        (change, open)
    }

    /// In-app VOICEVOX (ADR-019): readiness status, Windows GPU/CPU choice, voice selector from
    /// downloaded voice packs, and the selected character's credit, terms link and restrictions.
    fn show_in_app_voicevox(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        voice: &Value,
        link: Option<&CoreLink>,
        off: bool,
    ) -> Option<Value> {
        let mut change = None;
        let checking = self.engine_check.is_pending();
        let result = self.engine_check.answer(VOICEVOX_CORE, "").cloned();
        let (tone, said) = engine_voices::in_app_readout(result.as_ref(), checking);
        let ready = link.is_some_and(CoreLink::is_ready);
        let recheck_disabled = !ready || checking;
        let mut recheck = false;
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    if checking || result.is_none() {
                        segal_cpui::loading_readout(ui, theme, &said, 0);
                    } else {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={tone} message={&said} />
                        });
                    }
                    let words = voicevox_text::RECHECK.to_string();
                    let label = [voice_ui::engine::VOICEVOX_CORE.to_string(), words.clone()].join(": ");
                    let button = ui.button(&words).small().outline().disabled(recheck_disabled).aria_label(&label).response();
                    if !recheck_disabled {
                        page.tab_stop(&button);
                    }
                    recheck = button.clicked() && !recheck_disabled;
                }
            </col>
        });
        if recheck && let Some(link) = link {
            self.check_in_app_voicevox(link);
            ui.request_repaint();
        }

        // Compute device: DirectML GPU or CPU on Windows; Linux runs on CPU (ADR-019).
        let gpu_route = result.as_ref().and_then(|r| r.get("gpu_route")).and_then(Value::as_bool) == Some(true);
        if gpu_route {
            let device = voice.get("voicevox_core_device").and_then(Value::as_str).filter(|d| !d.is_empty()).unwrap_or("gpu").to_owned();
            let devices = [("gpu", voicevox_text::DEVICE_GPU), ("cpu", voicevox_text::DEVICE_CPU)].map(|(id, name)| (id.to_owned(), name.to_string()));
            let row = ChoiceRow {
                blocked: None,
                id: rows::VOICEVOX_DEVICE,
                label: voicevox_text::DEVICE,
                description: Some(voicevox_text::DEVICE_HINT),
                value: &device,
                options: &devices,
                disabled: off,
                refusal: None,
            };
            if let Some(chosen) = choice_row(ui, theme, page, row) {
                change = Some(json!({ "voicevox_core_device": chosen }));
            }
        } else if result.is_some() && !checking {
            describe(ui, theme, &voicevox_text::CPU_ONLY.to_string());
        }

        // Voice list from all downloaded VVM packs (available even before the runtime is set up).
        let saved = saved_engine_voice(voice);
        let voices = engine_voices::voices(result.as_ref());
        let chosen_voice = engine_voices::listed(voices, &saved.id);
        let options = engine_voices::options(VOICEVOX_CORE, voices, Some(&saved));
        let row = ChoiceRow {
            blocked: (options.len() < 2 && checking).then_some(feedback::LOADING),
            id: rows::VOICEVOX_VOICE,
            label: voice_ui::engine::VOICE,
            description: None,
            value: &saved.id,
            options: &options,
            disabled: off || options.len() < 2,
            refusal: None,
        };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(engine_voice_change(&engine_voices::chosen(voices, &chosen)));
        }

        // What the chosen voice asks of its user, directly below the voice choice (ADR-019,
        // Decision, item 6(a)).
        if let Some(chosen) = chosen_voice {
            let converted = voice.get("conversion").and_then(Value::as_str) == Some("on");
            let open = engine_voices::show_terms(ui, theme, chosen, converted, TermsButton::AfterCredit, |_, _| (), &mut |button| page.tab_stop(button));
            self.pending_url = open.or(self.pending_url.take());
            if let Some(credit) = chosen.get("credit").and_then(Value::as_str).filter(|credit| !credit.is_empty()) {
                describe(ui, theme, &tr!(voicevox_text::CREDIT_HINT, credit = credit).to_string());
            }
        }
        describe(ui, theme, &voicevox_text::READING_TERMS.to_string());
        change
    }

    /// The in-app VOICEVOX setup group: the VOICEVOX CORE runtime (consent review) and the 26
    /// VOICEVOX voice packs (`0.vvm`..`25.vvm`), shown only when this build ships the worker.
    #[allow(clippy::too_many_arguments)]
    fn show_in_app_voicevox_setup(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
    ) {
        ui.key("tts-local-voicevox", |ui| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(voicevox_text::TITLE).to_string()}>
                    {
                        describe(ui, theme, &voicevox_text::HELP.to_string());
                        self.runtimes.show_only(ui, theme, link, urls, now, &mut |control| page.tab_stop(control), VOICEVOX_RUNTIME);
                        self.runtimes.register_scroll_anchors(page);
                        if !self.downloads.models().is_empty() {
                            let action = self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), VOICEVOX_TARGET, &mut self.voicevox_open);
                            self.downloads.register_scroll_anchors(page);
                            self.pressed.merge(action);
                        }
                    }
                </setting_group>
            });
        });
    }

    /// Voices reported by `/get/data/tts_model_options` for a ready bundled speech.cpp server.
    fn listed_model_voices(&self, role: Role, server: &str) -> Vec<(String, String)> {
        if server != "bundled" {
            return Vec::new();
        }
        let Some(row) = self.model_options_data[role.index()].as_ref() else {
            return Vec::new();
        };
        if row.get("server").and_then(Value::as_str) != Some("bundled") {
            return Vec::new();
        }
        let Some(owner) = self.server_state.as_ref().and_then(|s| s.get(role.profile())) else {
            return Vec::new();
        };
        if owner.get("state").and_then(Value::as_str) != Some("ready") {
            return Vec::new();
        }
        if row.get("server_generation") != owner.get("generation") || row.get("base_url") != owner.get("base_url") {
            return Vec::new();
        }
        let Some(voices) = row.get("options").and_then(|o| o.get("voices")).and_then(Value::as_array) else {
            return Vec::new();
        };
        voices
            .iter()
            .filter_map(|voice| {
                let name = voice.get("name")?.as_str()?;
                let lang = voice.get("language").and_then(Value::as_str).unwrap_or_default();
                let label = if name == "none" {
                    voice_ui::VOICE_NONE.to_string()
                } else if !lang.is_empty() {
                    format!("{name} · {lang}")
                } else {
                    name.to_owned()
                };
                Some((name.to_owned(), label))
            })
            .collect()
    }

    /// External speech.cpp role (Japanese or Multilingual): URL with plaintext LAN warning,
    /// optional Bearer API key (with `CREDENTIAL_REENTRY_REQUIRED` paired flow), and explicit
    /// connection check button (never queried automatically on page open).
    #[allow(clippy::too_many_arguments)]
    fn show_external_speechcpp_role(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        voice: &Value,
        link: Option<&CoreLink>,
        off: bool,
        role: Role,
    ) {
        let idx = role.index();
        let url_row = role.url_row();
        let key_row = role.auth_key_row();
        let check_row = role.check_row();
        let saved_url = voice.get(role.url_field()).and_then(Value::as_str).unwrap_or_default().to_owned();
        let display_url = self.external_destinations[idx].candidate.clone().unwrap_or_else(|| saved_url.clone());
        let description = example_placeholder(role.url_example());
        let placeholder = (url_row != rows::JAPANESE_URL).then(|| example_placeholder(role.url_example()));
        let name = role.url_label().to_string();
        let (mut focused, mut submitted) = (false, false);
        let url_pending = self.writes.is_pending(url_row);
        setting_row_with_focus(ui, theme, &name, Some(&description), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let spec = TextSpec {
                            blocked: None,
                            range: None,
                            id: url_row,
                            name: &name,
                            description: Some(&description),
                            saved: &display_url,
                            placeholder: placeholder.as_deref(),
                            width: None,
                            disabled: off,
                            pending: url_pending,
                        };
                        (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                        said_under(ui, theme, None, self.texts.problem(url_row).or_else(|| self.writes.refusal(url_row)));
                    }
                </col>
            });
            focused
        });
        self.external_destinations[idx].cancel_escape(&mut self.texts, &mut self.writes, url_row, key_row);
        if submitted && self.texts.text(url_row).unwrap_or(&display_url).trim() == saved_url.trim() {
            self.external_destinations[idx].candidate = None;
        }
        if let Some(typed) = self.texts.settle(url_row, &display_url, focused, submitted)
            && let Some(link) = link
        {
            let typed = typed.trim().to_owned();
            if typed == saved_url && !url_pending {
                self.external_destinations[idx].candidate = None;
                self.texts.sent(url_row);
            } else {
                self.texts.forget(key_row);
                self.external_destinations[idx].candidate = None;
                self.external_destinations[idx].sent = Some(typed.clone());
                self.external_check_result[idx] = None;
                let patch = VoiceSettingsChange::from_value(&json!({ role.url_field(): typed }));
                if self.writes.send_command(link, url_row, CoreCommand::SetVoiceSettings(patch)) {
                    self.texts.sent(url_row);
                }
            }
        }
        show_plaintext_lan_warning(ui, theme, &display_url);

        // Optional Bearer API key
        let pair = self.external_destinations[idx].candidate.clone();
        let key_waited = self.writes.is_pending(key_row);
        let sent_with = remote_secret_row(
            ui,
            theme,
            page,
            &mut self.texts,
            &mut self.writes,
            &self.external_secrets[idx],
            link,
            !off && !url_pending,
            RemoteSecretRow { id: key_row, name: role.auth_key_endpoint(), label: own_text::EXTERNAL_TTS_AUTH_KEY, pair_url: pair.as_deref() },
        );
        self.external_destinations[idx].cancel_escape(&mut self.texts, &mut self.writes, url_row, key_row);
        if !key_waited && self.writes.is_pending(key_row) {
            self.external_destinations[idx].paired = sent_with;
        }

        // Explicit connection check button (queries /get/data/tts_model_options only on click)
        let check_label = own_text::EXTERNAL_TTS_CHECK.to_string();
        let checking = self.external_check[idx].is_pending();
        let disabled = off || checking || url_pending || self.writes.is_pending(key_row) || saved_url.is_empty();
        let mut clicked = false;
        setting_row_with_focus(ui, theme, &check_label, None, |ui| {
            let mut focused = false;
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let button = ui.button(&check_label).small().outline().disabled(disabled).aria_label(&check_label).response();
                        land(ui, page, check_row, &button, disabled);
                        clicked = button.clicked() && !disabled;
                        focused = button.focused();
                        if checking {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Info} message={&astarot_i18n::keys::config_page::common::connection_check::CHECKING.to_string()} />
                            });
                        } else if let Some(result) = &self.external_check_result[idx] {
                            match result {
                                Ok(model) => {
                                    let words = tr!(own_text::EXTERNAL_TTS_CONNECTED, model = model).to_string();
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Active} message={&words} />
                                    });
                                }
                                Err(err) => status_readout(ui, theme, ReadoutTone::Warning, err),
                            }
                        }
                    }
                </col>
            });
            focused
        });
        if clicked && let Some(link) = link {
            let tts_role = match role {
                Role::Japanese => TtsRole::Japanese,
                Role::Multilingual => TtsRole::Multilingual,
            };
            self.external_check[idx].send_command(
                link,
                CoreCommand::GetTtsModelOptions(Some(TtsModelQuery { role: tts_role, request_id: None })),
            );
            ui.request_repaint();
        }
    }

    /// An address of a server or an engine, saved on Enter and when the keyboard leaves it.
    #[allow(clippy::too_many_arguments)]
    fn show_url(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, off: bool, row: &'static str, field: &'static str, label: Key, example: &str) -> Option<Value> {
        let saved = voice.get(field).and_then(Value::as_str).unwrap_or_default().to_owned();
        let description = if row == rows::ENGINE_URL { voice_ui::engine::URL_HINT.to_string() } else { example_placeholder(example) };
        // The Japanese address keeps no placeholder: its default is that address, so the
        // field is empty only while it is being retyped, and its hint then gives the example.
        // The multilingual default is empty for good, and an installed engine's hint names
        // no address at all.
        let placeholder = (row != rows::JAPANESE_URL).then(|| example_placeholder(example));
        let typed = self.edit_text(ui, theme, page, row, label, &description, &saved, off, placeholder)?;
        self.texts.sent(row);
        let typed = typed.trim().to_owned();
        (typed != saved).then(|| json!({ field: typed }))
    }

    #[allow(clippy::too_many_arguments)]
    fn edit_text(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: &'static str, label: Key, description: &str, saved: &str, off: bool, placeholder: Option<String>) -> Option<String> {
        let name = label.to_string();
        let (mut focused, mut submitted) = (false, false);
        setting_row_with_focus(ui, theme, &name, Some(description), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let spec = TextSpec { blocked: None, range: None, id: row, name: &name, description: Some(description), saved, placeholder: placeholder.as_deref(), width: None, disabled: off, pending: self.writes.is_pending("tts.voice") };
                        (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                        said_under(ui, theme, None, self.texts.problem(row));
                    }
                </col>
            });
            focused
        });
        self.texts.settle(row, saved, focused, submitted)
    }

    /// The state of the bundled servers, with the button that reads it again.
    fn show_servers(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>, japanese: bool) {
        let label = speech_servers::SETUP_TITLE.to_string();
        let mut reload = false;
        setting_row_with_focus(ui, theme, &label, None, |ui| {
            let mut focused = false;
            segal_cpui::view!(ui, theme, {
                <row class="w-full gap-sm items-start">
                    {
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-xs">
                                {
                                    let state = self.server_state.clone().unwrap_or(Value::Null);
                                    let mut roles = Vec::new();
                                    if japanese {
                                        roles.push(Role::Japanese);
                                    }
                                    roles.push(Role::Multilingual);
                                    for role in roles {
                                        let words = server_state_words(state.get(role.profile()).and_then(|profile| profile.get("state")).and_then(Value::as_str));
                                        let said = tr!(own_text::SERVER_STATE, server = role.heading().to_string(), state = words.to_string()).to_string();
                                        let tone = match state.get(role.profile()).and_then(|profile| profile.get("state")).and_then(Value::as_str) {
                                            Some("ready") => ReadoutTone::Active,
                                            Some("failed") => ReadoutTone::Failed,
                                            _ => ReadoutTone::Info,
                                        };
                                        segal_cpui::view!(ui, theme, {
                                            <status_readout tone={tone} message={&said} />
                                        });
                                    }
                                }
                            </col>
                        });
                        let again = Again { words: speech_servers::RELOAD, disabled: link.is_none_or(|link| !link.is_ready()) || self.servers.is_pending() };
                        let button = again_button(ui, page, &label, None, again);
                        reload = button.clicked() && !again.disabled;
                        focused |= button.focused();
                    }
                </row>
            });
            focused
        });
        if reload && let Some(link) = link {
            self.read_servers(link);
            ui.request_repaint();
        }
    }

    /// The monitor: whether speech plays on one's own speakers too, where, and how loud.
    fn show_monitor(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, off: bool) -> Option<Value> {
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut change = None;
        let monitor = if of("monitor") == "on" { "on" } else { "off" }.to_owned();
        let choices = [("off", voice::MONITOR_OFF), ("on", voice::MONITOR_ON)].map(|(id, name)| (id.to_owned(), name.to_string()));
        if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { blocked: None, id: rows::MONITOR, label: voice::MONITOR, description: None, value: &monitor, options: &choices, disabled: off, refusal: None }) {
            change = Some(json!({ "monitor": chosen }));
        }
        let on = monitor == "on";
        let devices = self.device_list.clone().unwrap_or_default();
        let output = of("output_device");
        let playable: Vec<(String, String)> = monitor_devices(&devices, &output, &of("routing")).into_iter().cloned().collect();
        let saved = of("monitor_device");
        let mut options = device_options(&playable, &saved, voice::MONITOR_DEFAULT);
        // A saved output that is connected but is the speech output now: said as such, not as
        // disconnected, with the way out.
        let same_as_output = devices.iter().find(|(id, _)| *id == saved && !playable.iter().any(|(playable, _)| playable == id));
        if let Some((id, label)) = same_as_output {
            let device = if label.is_empty() { id.clone() } else { label.clone() };
            if let Some(option) = options.iter_mut().find(|(option, _)| option == id) {
                option.1 = tr!(own_text::MONITOR_SAME_AS_OUTPUT, device = device).to_string();
            }
        }
        let row = ChoiceRow { blocked: self.device_list.is_none().then_some(if self.device_error.is_some() { feedback::LIST_FAILED } else { feedback::LOADING }), id: rows::MONITOR_DEVICE, label: voice::MONITOR_DEVICE, description: None, value: &saved, options: &options, disabled: off || self.device_list.is_none(), refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "monitor_device": chosen }));
        }
        if same_as_output.is_some() {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&own_text::MONITOR_CHOOSE_OTHER.to_string()} />
            });
        }
        let volume = of("monitor_volume").parse::<i64>().unwrap_or(100);
        let said = |value: i64| {
            // i18n-exempt: a percentage
            format!("{value}%")
        };
        let row = SliderRow { blocked: (!on).then_some(feedback::MONITOR_FIRST), id: rows::MONITOR_VOLUME, label: voice::MONITOR_VOLUME, description: None, value: volume, min: 0, max: 100, step: 5, said: &said, disabled: off || !on, refusal: None };
        if let Some(value) = slider_row(ui, theme, page, &mut self.sliders, row) {
            change = Some(json!({ "monitor_volume": value.to_string() }));
        }
        change
    }

    /// The microphone's speech: what is read of it, what happens to the direct input meanwhile,
    /// and whether it goes through the voice conversion.
    fn show_mic(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, off: bool) -> Option<Value> {
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut change = None;
        let modes = [("off", voice::OFF), ("original", voice::WIRED)].map(|(id, name)| (id.to_owned(), name.to_string()));
        let mic_mode = source_switch(&of("mic_mode"));
        if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { blocked: None, id: rows::MIC_MODE, label: voice::MIC_MODE, description: Some(voice::MIC_HINT), value: mic_mode, options: &modes, disabled: off, refusal: None }) {
            change = Some(json!({ "mic_mode": chosen }));
        }
        // Mixing the direct input with speech is not offered while the conversion is on: the
        // core refuses the two together.
        let conversion = if of("conversion") == "on" { "on" } else { "off" }.to_owned();
        let policy = of("direct_policy");
        let mut policies = vec![("suppress".to_owned(), voice::DIRECT_SUPPRESS.to_string())];
        if conversion != "on" || policy == "mix" {
            policies.push(("mix".to_owned(), voice::DIRECT_MIX.to_string()));
        }
        let row = ChoiceRow { blocked: None, id: rows::DIRECT_POLICY, label: voice::DIRECT_POLICY, description: None, value: &policy, options: &policies, disabled: off, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "direct_policy": chosen }));
        }
        let conversions = [("off", voice::CONVERSION_OFF), ("on", voice::CONVERSION_ON)].map(|(id, name)| (id.to_owned(), name.to_string()));
        let row = ChoiceRow { blocked: None, id: rows::CONVERSION, label: voice::CONVERSION, description: Some(voice::CONVERSION_HINT), value: &conversion, options: &conversions, disabled: off, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(conversion_change(&chosen, &policy));
        }
        change
    }
}

/// A role of speech.cpp: the server that reads Japanese, and the one that reads the other
/// languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Japanese,
    Multilingual,
}

impl Role {
    fn index(self) -> usize {
        match self {
            Role::Japanese => 0,
            Role::Multilingual => 1,
        }
    }
    fn profile(self) -> &'static str {
        match self {
            Role::Japanese => "japanese",
            Role::Multilingual => "multilingual",
        }
    }
    fn heading(self) -> Key {
        match self {
            Role::Japanese => speech_servers::JAPANESE,
            Role::Multilingual => speech_servers::MULTILINGUAL,
        }
    }
    fn server_field(self) -> &'static str {
        match self {
            Role::Japanese => "japanese_server",
            Role::Multilingual => "multilingual_server",
        }
    }
    fn server_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_SERVER,
            Role::Multilingual => rows::MULTILINGUAL_SERVER,
        }
    }
    fn server_label(self) -> Key {
        match self {
            Role::Japanese => speech_servers::JAPANESE_SELECTION,
            Role::Multilingual => speech_servers::MULTILINGUAL_SELECTION,
        }
    }
    fn model_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_MODEL,
            Role::Multilingual => rows::MULTILINGUAL_MODEL,
        }
    }
    fn model_label(self) -> Key {
        match self {
            Role::Japanese => own_text::JAPANESE_MODEL,
            Role::Multilingual => own_text::MULTILINGUAL_MODEL,
        }
    }
    fn voice_field(self) -> &'static str {
        match self {
            Role::Japanese => "japanese_voice",
            Role::Multilingual => "multilingual_voice",
        }
    }
    fn voice_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_VOICE,
            Role::Multilingual => rows::MULTILINGUAL_VOICE,
        }
    }
    fn voice_label(self) -> Key {
        match self {
            Role::Japanese => voice::JAPANESE_VOICE,
            Role::Multilingual => voice::MULTILINGUAL_VOICE,
        }
    }
    fn url_field(self) -> &'static str {
        match self {
            Role::Japanese => "japanese_url",
            Role::Multilingual => "multilingual_url",
        }
    }
    fn url_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_URL,
            Role::Multilingual => rows::MULTILINGUAL_URL,
        }
    }
    fn auth_key_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_AUTH_KEY,
            Role::Multilingual => rows::MULTILINGUAL_AUTH_KEY,
        }
    }
    fn auth_key_endpoint(self) -> &'static str {
        match self {
            Role::Japanese => "tts_japanese_auth_key",
            Role::Multilingual => "tts_multilingual_auth_key",
        }
    }
    fn check_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_CHECK,
            Role::Multilingual => rows::MULTILINGUAL_CHECK,
        }
    }
    /// The address the row gives as its example.
    fn url_example(self) -> &'static str {
        match self {
            Role::Japanese => "http://192.168.1.10:8080",
            Role::Multilingual => "http://192.168.1.10:8081",
        }
    }
    fn url_label(self) -> Key {
        match self {
            Role::Japanese => voice::JAPANESE_URL,
            Role::Multilingual => voice::MULTILINGUAL_URL,
        }
    }
}

/// What a text field's text changes, as the settings save it: its field and its value. `None`
/// when nothing changes or the text would be refused.
fn text_change(id: &str, typed: &str, voice: &Value) -> Option<(&'static str, String)> {
    let saved = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let field = match id {
        rows::JAPANESE_VOICE => "japanese_voice",
        rows::VOICE_CAPTION if valid_voice_caption(typed.trim()) => "japanese_voice_caption",
        rows::MULTILINGUAL_VOICE => "multilingual_voice",
        rows::JAPANESE_URL => "japanese_url",
        rows::MULTILINGUAL_URL => "multilingual_url",
        rows::ENGINE_URL => installed_engine(&engine_of(voice))?.url_field,
        _ => return None,
    };
    let value = if field.ends_with("_voice") { voice_to_save(typed)? } else { typed.trim().to_owned() };
    (value != saved(field)).then_some((field, value))
}

/// Whether the external engines / servers section (`sections::TTS_EXTERNAL`) is drawn for `voice`.
pub(crate) fn has_external_section(voice: &Value) -> bool {
    let engine = engine_of(voice);
    installed_engine(&engine).is_some()
        || (engine == SPEECHCPP && voice["japanese_server"] == "external")
        || voice["multilingual_server"] == "external"
}

/// The search and the page must agree on which engine/server-dependent rows are drawn.
pub(crate) fn row_visible(id: &str, voice: &Value) -> bool {
    let engine = engine_of(voice);
    let jp_ext = engine == SPEECHCPP && voice["japanese_server"] == "external";
    let ml_ext = voice["multilingual_server"] == "external";
    match id {
        rows::SPEED | rows::VOLUME | rows::PITCH | rows::INTONATION => adjustable(&engine),
        rows::JAPANESE_SERVER => engine == SPEECHCPP,
        rows::JAPANESE_MODEL => (engine == SPEECHCPP && !jp_ext) || engine == IRODORI_CPU,
        rows::JAPANESE_VOICE => engine == SPEECHCPP || engine == IRODORI_CPU,
        rows::MULTILINGUAL_MODEL => !ml_ext,
        rows::VOICEVOX_DEVICE | rows::VOICEVOX_VOICE => engine == VOICEVOX_CORE,
        rows::ENGINE_URL | rows::ENGINE_VOICE => installed_engine(&engine).is_some(),
        rows::JAPANESE_URL | rows::JAPANESE_AUTH_KEY | rows::JAPANESE_CHECK => jp_ext,
        rows::MULTILINGUAL_URL | rows::MULTILINGUAL_AUTH_KEY | rows::MULTILINGUAL_CHECK => ml_ext,
        _ => true,
    }
}

/// The search and the page must agree on which model selectors are drawn.
pub(crate) fn model_row_visible(id: &str, voice: &Value) -> bool {
    row_visible(id, voice)
}

/// The engine that reads Japanese: speech.cpp when none is saved.
pub(crate) fn engine_of(voice: &Value) -> String {
    voice.get("japanese_engine").and_then(Value::as_str).filter(|engine| !engine.is_empty()).unwrap_or(SPEECHCPP).to_owned()
}

/// The output devices of an answer of `/get/data/voice_output_devices`, as (id, label).
pub(crate) fn output_list(answer: &Value) -> Vec<(String, String)> {
    let listed = answer.get("devices").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    listed
        .iter()
        .filter_map(|device| Some((device.get("id")?.as_str()?.to_owned(), device.get("label").and_then(Value::as_str).unwrap_or_default().to_owned())))
        .collect()
}

/// The choices of a device: none first, then the devices, and a saved one that is not listed.
pub(crate) fn device_options(devices: &[(String, String)], saved: &str, none: Key) -> Vec<(String, String)> {
    let mut options = vec![(String::new(), none.to_string())];
    options.extend(devices.iter().map(|(id, label)| (id.clone(), if label.is_empty() { id.clone() } else { label.clone() })));
    if !saved.is_empty() && !devices.iter().any(|(id, _)| id == saved) {
        options.push((saved.to_owned(), [voice::DISCONNECTED.to_string(), saved.to_owned()].join(": ")));
    }
    options
}

/// The words of a server's state.
fn server_state_words(state: Option<&str>) -> Key {
    match state {
        Some("stopped") => speech_servers::STATE_STOPPED,
        Some("preparing") => speech_servers::STATE_PREPARING,
        Some("ready") => speech_servers::STATE_READY,
        Some("stopping") => speech_servers::STATE_STOPPING,
        Some("failed") => speech_servers::STATE_FAILED,
        _ => speech_servers::STATE_UNKNOWN,
    }
}

/// Why the core refused the last change of the speech settings, until the next one.
pub(crate) fn voice_refusal(writes: &Writes) -> Option<String> {
    writes.refusal_code("tts.voice")
        .and_then(|code| errors::error_key(code, ErrorContext::Voice, &["voice_setup_errors"]))
        .filter(|key| key.variables().is_empty()).map(|key| key.to_string())
        .or_else(|| writes.refusal("tts.voice").map(str::to_owned))
}

/// Why the core refused a change of the speech settings, in the words of its code: the voice's
/// lists first, then the route's.
fn voice_words(error: &crate::core_link::CoreError, endpoint: &str) -> String {
    let code = error.error_code().unwrap_or_default();
    match errors::error_key(code, ErrorContext::Voice, &["voice_setup_errors"]).filter(|key| key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => refusal_words(error, endpoint),
    }
}

/// Older files distinguish two enabled modes. The applied graph picks the actual input.
fn source_switch(saved: &str) -> &'static str {
    if matches!(saved, "original" | "translated") { "original" } else { "off" }
}

/// Keep the saved slot numbers stable when the current preset changes.
fn translation_slots(targets: &TabSlots) -> Vec<(String, String)> {
    TARGET_SLOTS.into_iter().map(|slot| {
        let name = match targets.get(slot).filter(|target| target.enable) {
            Some(target) => crate::language_settings::Language {
                language: target.language.clone(),
                country: target.country.clone(),
            }.label(),
            None => astarot_i18n::keys::cpui::SLOT_UNSET.to_string(),
        };
        (slot.to_owned(), format!("{slot} · {name}"))
    }).collect()
}

/// A line under a group's heading that says what the group is for.
fn describe(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str) {
    segal_cpui::view!(ui, theme, {
        <text class="w-full text-description text-muted">{words}</text>
    });
}

fn min_wait(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_controls_match_search_and_send_only_the_adjusted_decimal() {
        for engine in [SPEECHCPP, IRODORI_CPU, "voicevox", VOICEVOX_CORE, "aivis", "sharevox", "coeiroink"] {
            let voice = json!({"japanese_engine": engine});
            let controls: Vec<_> = reading_controls(engine, &voice).collect();
            let visible = !matches!(engine, SPEECHCPP | IRODORI_CPU);
            for id in [rows::SPEED, rows::VOLUME, rows::PITCH, rows::INTONATION] {
                assert_eq!(row_visible(id, &voice), visible);
            }
            if !visible {
                assert!(controls.is_empty());
                continue;
            }
            assert_eq!(controls.len(), 4);
            for (control, (name, low, high, default)) in controls.iter().zip([
                ("speed", "0.5", "2.0", "1.0"), ("volume", "0.0", "2.0", "1.0"),
                ("pitch", "-0.15", "0.15", "0.0"), ("intonation", "0.0", "2.0", "1.0"),
            ]) {
                for (ticks, expected) in [(control.min, low), (control.max, high), (control.value, default)] {
                    assert_eq!(control.patch(ticks), json!({(format!("{engine}_{name}")): expected}));
                }
            }
        }
    }

    #[test]
    fn model_search_results_follow_the_engine_and_each_server() {
        let mut voice = json!({});
        assert!(model_row_visible(rows::JAPANESE_MODEL, &voice));
        assert!(model_row_visible(rows::MULTILINGUAL_MODEL, &voice));
        voice["japanese_engine"] = json!("voicevox");
        assert!(!model_row_visible(rows::JAPANESE_MODEL, &voice));
        assert!(model_row_visible(rows::MULTILINGUAL_MODEL, &voice));
        voice = json!({"japanese_server":"external","multilingual_server":"external"});
        assert!(!model_row_visible(rows::JAPANESE_MODEL, &voice));
        assert!(!model_row_visible(rows::MULTILINGUAL_MODEL, &voice));
        assert!(model_row_visible(rows::ENGINE, &voice));
    }

    #[test]
    fn choosing_an_engine_forgets_the_voice_of_the_engine_before() {
        assert_eq!(engine_change("voicevox"), json!({ "japanese_engine": "voicevox", "engine_voice_id": "", "engine_voice_speaker": "", "engine_voice_style": "" }));
        assert_eq!(installed_engine("voicevox").map(|engine| engine.url_field), Some("voicevox_url"));
        assert_eq!(installed_engine(SPEECHCPP), None);
        assert_eq!(installed_engine(VOICEVOX_CORE), None);
    }

    #[test]
    fn every_installed_engine_has_terms_links_within_the_url_scope() {
        let scope = astarot_platform::UrlScope::app();
        for engine in INSTALLED_ENGINES {
            assert!(scope.allows(engine.site), "{} site should be allowed: {}", engine.id, engine.site);
            assert!(!engine.terms.is_empty(), "{} should list terms or license links", engine.id);
            for link in engine.terms {
                assert!(scope.allows(link.url), "{} terms link should be allowed: {}", engine.id, link.url);
            }
        }
    }

    #[test]
    fn turning_the_conversion_on_stops_the_mix_in_the_same_change() {
        assert_eq!(conversion_change("on", "mix"), json!({ "conversion": "on", "direct_policy": "suppress" }));
        assert_eq!(conversion_change("on", "suppress"), json!({ "conversion": "on" }));
        assert_eq!(conversion_change("off", "mix"), json!({ "conversion": "off" }));
    }

    #[test]
    fn a_voice_name_is_saved_as_the_core_takes_it() {
        assert_eq!(voice_to_save(""), Some("none".to_owned()));
        assert_eq!(voice_to_save("  ryan "), Some("ryan".to_owned()));
        assert_eq!(voice_to_save(&"a".repeat(128)), Some("a".repeat(128)));
        assert_eq!(voice_to_save(&"a".repeat(129)), None);
        assert_eq!(voice_to_save("two\nlines"), None);
        assert_eq!(voice_shown("none"), "");
        assert_eq!(voice_shown("ryan"), "ryan");
    }

    #[test]
    fn the_monitor_does_not_play_on_the_output_or_the_apps_own_devices() {
        let devices = vec![("speakers".to_owned(), "Speakers".to_owned()), ("vrct.virtual".to_owned(), "Virtual".to_owned()), ("cable".to_owned(), "Cable".to_owned())];
        let ids: Vec<&str> = monitor_devices(&devices, "cable", "external").iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["speakers"]);
        // The app's devices under their current names are left out too.
        let managed = format!("{}tts", astarot_app_identity::audio_route::NODE_PREFIX.current());
        let devices = vec![("speakers".to_owned(), "Speakers".to_owned()), (managed.clone(), "Route".to_owned()), ("cable".to_owned(), "Cable".to_owned())];
        let ids: Vec<&str> = monitor_devices(&devices, "cable", "external").iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["speakers"]);
        // On the managed route speech plays on the route: the external output saved before is
        // a place for the monitor.
        let ids: Vec<&str> = monitor_devices(&devices, "cable", "managed").iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["speakers", "cable"]);
    }

    #[test]
    fn an_output_is_needed_while_something_is_read_on_the_external_route() {
        assert!(!output_required(&json!({ "mode": "off", "mic_mode": "off", "routing": "external", "output_device": "" })));
        assert!(output_required(&json!({ "mode": "original", "mic_mode": "off", "routing": "external", "output_device": "" })));
        assert!(output_required(&json!({ "mode": "off", "mic_mode": "translated", "routing": "external", "output_device": "" })));
        assert!(!output_required(&json!({ "mode": "original", "mic_mode": "off", "routing": "managed", "output_device": "" })));
        assert!(!output_required(&json!({ "mode": "original", "mic_mode": "off", "routing": "external", "output_device": "cable" })));
    }

    #[test]
    fn a_text_changes_its_own_field_only_when_it_differs() {
        let voice = json!({ "japanese_engine": "voicevox", "voicevox_url": "http://127.0.0.1:50021", "multilingual_voice": "ryan" });
        assert_eq!(text_change(rows::ENGINE_URL, " http://127.0.0.1:50022 ", &voice), Some(("voicevox_url", "http://127.0.0.1:50022".to_owned())));
        assert_eq!(text_change(rows::ENGINE_URL, "http://127.0.0.1:50021", &voice), None);
        assert_eq!(text_change(rows::MULTILINGUAL_VOICE, "", &voice), Some(("multilingual_voice", "none".to_owned())));
        assert_eq!(text_change(rows::MULTILINGUAL_VOICE, "ryan", &voice), None);
        // speech.cpp reads Japanese: no installed engine's address to change.
        assert_eq!(text_change(rows::ENGINE_URL, "http://127.0.0.1:1", &json!({ "japanese_engine": "speechcpp" })), None);
    }

    #[test]
    fn a_device_that_is_not_listed_stays_as_disconnected() {
        let _language = astarot_i18n::testing::use_language("en");
        let devices = vec![("speakers".to_owned(), "Speakers".to_owned())];
        let options = device_options(&devices, "gone", voice::SELECT_OUTPUT);
        assert_eq!(options[0], (String::new(), "Select an output".to_owned()));
        assert_eq!(options[1], ("speakers".to_owned(), "Speakers".to_owned()));
        assert_eq!(options[2], ("gone".to_owned(), "Disconnected: gone".to_owned()));
    }

    #[test]
    fn tts_uses_saved_enable_flags_without_renumbering_slots() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut targets = astarot_core::config::TargetLanguages::default();
        let tab = targets.tab_mut("1").unwrap();
        assert_eq!(translation_slots(tab)[0].1, "1 · English (United States)");
        tab.get_mut("1").unwrap().enable = false;
        tab.get_mut("3").unwrap().enable = true;
        let slots = translation_slots(tab);
        assert_eq!(slots[0], ("1".into(), "1 · Not set".into()));
        assert_eq!(slots[1], ("2".into(), "2 · Not set".into()));
        assert_eq!(slots[2], ("3".into(), "3 · English (United States)".into()));
    }
}
