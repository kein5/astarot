//! Proxy conversation in the core (#980, #1093, #1563): the talk AI listens to the people around
//! the user on the listening device and answers them on the user's behalf, through the user's
//! own speech into the virtual microphone. The design and the ten decisions are in
//! `docs/voice-stack/talk-ai-proxy-conversation-2026-11-30.md` (PR #1560, all option (a)).
//!
//! It is the experimental feature `talk_ai_proxy` (★8 (a)), off by default; while it is off the
//! proxy's endpoints are refused and an open session ends. Every start needs the user's consent to
//! the destination and to the answers going into the virtual microphone, and the first one the
//! acknowledgment of the first-run notice (`TALK_AI_PROXY_NOTICE_ACK`). One talk AI session is
//! open at a time: a proxy session and a conversation with the talk AI exclude each other, and the
//! proxy shares no screen.
//!
//! What it decides is [`astarot_talk_ai::proxy::Machine`], pure. This module feeds it and carries
//! out what it returns, on a thread of the session's own:
//!
//! - **Heard.** Every final the listening recognition delivers (`speaker` messages, with the
//!   realtime session's speaker labels) goes to it ([`Core::proxy_heard`]).
//! - **The user stepping in (★5 (a)).** A final or a partial of the microphone's recognition, any
//!   typed text the user sends (`/run/send_message_box`: the input box, Quick Chat and the saved
//!   phrases) and "Stop the answer" yield at once. While nothing recognises the microphone, the
//!   session listens to it itself for a rise in its level, and sends nothing of it anywhere.
//! - **Answers.** An answer is spoken through the speech the user set up (`SpeechBus`), as typed
//!   chat is, so that it goes into the virtual microphone in the user's voice, and through voice
//!   conversion when that runs (ADR-007). "Stop speech" (CT-21) cuts it and keeps the session.
//!   With the chatbox option on, it also goes to VRChat's chatbox after `[AI Proxy]` (★1 (a)).
//! - **Mute (CT-23).** The session follows the voice's mute: nothing is decided or spoken, and
//!   nothing waits to burst out on unmute.
//! - **Checks each second.** The listening device against the voices' output (#1561): the session
//!   fails on a loop. Listening that stopped for good fails it too.
//! - **The avatar (★1 (a), #1566).** With the option on (the default), the session sets the
//!   synced avatar parameter `ASTAROT/Proxy` to true while it is open, again after VRChat says an
//!   avatar loaded, and to false once when it ends, so that an avatar with ASTAROT's Avatar Link
//!   shows that an AI answers. A proxy session works the same without it.
//! - **Records (★7 (a)).** The transcript stays in memory, readable after the session ended until
//!   the user clears it or the app closes. It is never written to disk or to `process.log`, and
//!   never goes to the tray companion.

use super::proxy_engine::ChatEngine;
use super::{Core, invalid, ok};
use crate::config::keys;
use crate::protocol::Reply;
use astarot_talk_ai::proxy::address::{MAX_NAMES, valid_name};
use astarot_talk_ai::proxy::{
    Cancel, Effect, Entry, Heard, Input, Machine, Outcome, ProxyEngine, Role, Settings, State, Transcript, prompt,
};
use astarot_adapters::osc::OscArg;
use astarot_transcription::capture::{Source, Target};
use astarot_transcription::{pcm, speechcpp};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The experimental feature's id (`EXPERIMENTAL_FEATURE_IDS`).
pub(crate) const FEATURE: &str = "talk_ai_proxy";
/// The version of the first-run notice a start needs acknowledged (`TALK_AI_PROXY_NOTICE_ACK`).
pub(crate) const NOTICE_VERSION: i64 = 1;
/// The OpenAI base the cloud engine posts to.
pub(crate) const OPENAI_BASE: &str = "https://api.openai.com/v1";
/// The synced avatar parameter that says an AI answers for the user (★1 (a), #1566): the name
/// ASTAROT's Avatar Link gives its badge.
pub(crate) const AVATAR_PARAMETER: &str = "ASTAROT/Proxy";
/// The talk AI's OpenAI key, which the cloud engine uses too (ADR-013).
const OPENAI_SECRET: &str = "TALK_AI/openai";

/// How often the session looks at time, the mute, the speech and the devices.
const TICK: Duration = Duration::from_millis(100);
/// How often it checks the devices and the listening.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// How long listening may be off before the session fails: a restart of the recognition passes.
const LISTENING_GRACE: Duration = Duration::from_secs(5);
/// How long an answer may wait for speech to take it before it counts as not spoken.
const SPEECH_WAIT: Duration = Duration::from_secs(30);
/// The microphone's level must stay over the threshold this long for the user to be speaking.
const MIC_SPEECH_MS: u64 = 200;
/// The least time between two step-ins the session's own microphone watch reports.
const MIC_REPEAT_MS: u64 = 500;

static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// Where the proxy's engine is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    /// OpenAI's Chat Completions, with the talk AI's key.
    OpenAi,
    /// An OpenAI-compatible server on the user's PC or LAN (`TALK_AI_PROXY_LOCAL_URL`).
    Local,
}

impl Backend {
    fn of(core: &Core) -> Backend {
        if core.config().read(keys::TALK_AI_PROXY_BACKEND) == "local" { Backend::Local } else { Backend::OpenAi }
    }

    fn id(self) -> &'static str {
        match self {
            Backend::OpenAi => "openai",
            Backend::Local => "local",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Backend::OpenAi => "OpenAI",
            Backend::Local => "Local server",
        }
    }

    fn destination(self, core: &Core) -> String {
        match self {
            Backend::OpenAi => core.services().talk_ai.proxy_url.to_owned(),
            Backend::Local => core.config().read(keys::TALK_AI_PROXY_LOCAL_URL),
        }
    }
}

// ------------------------------------------------------------------------------ settings

/// `TALK_AI_PROXY_NAMES`: at most five call names, each [`valid_name`].
pub(crate) fn valid_names(value: &Value) -> bool {
    value.as_array().is_some_and(|names| {
        names.len() <= MAX_NAMES && names.iter().all(|name| name.as_str().is_some_and(valid_name))
    })
}

/// `TALK_AI_PROXY_MODEL`: a model as the service names it (`gpt-4.1-mini`, `qwen3:8b`,
/// `lmstudio-community/gemma-3`), or empty until the user names one. The app ships no default.
pub(crate) fn valid_model(model: &str) -> bool {
    model.len() <= 128
        && model.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b':' | b'/'))
}

/// `TALK_AI_PROXY_LOCAL_URL`: an OpenAI-compatible base on this PC or the LAN (`http` or
/// `https`), with no query, fragment or user part, checked without resolving names.
pub(crate) fn valid_local_url(url: &str) -> bool {
    if url.contains(['?', '#', '@']) || crate::net_policy::validate_api_url(url, false).is_err() {
        return false;
    }
    astarot_translation::http::Url::parse(url).is_ok_and(|parsed| crate::net_policy::is_local_host(&parsed.host))
}

/// `TALK_AI_PROXY_INSTRUCTIONS`: the user's note, the rule of the talk AI's instructions.
pub(crate) fn valid_note(note: &str) -> bool {
    prompt::valid_note(note)
}

/// The fields of `TALK_AI_PROXY_OPTIONS`, their defaults and their ranges.
const INT_OPTIONS: [(&str, i64, i64, i64); 4] =
    [("resume_seconds", 20, 5, 300), ("per_minute", 6, 1, 20), ("per_ten_minutes", 30, 1, 100), ("auto_stop_minutes", 60, 0, 480)];
const BOOL_OPTIONS: [(&str, bool); 3] = [("quiet_greeting", false), ("chatbox", false), ("avatar_parameter", true)];

/// The default of `TALK_AI_PROXY_OPTIONS`.
pub(crate) fn options_default() -> Value {
    let mut options = Map::new();
    for (name, default, ..) in INT_OPTIONS {
        options.insert(name.into(), json!(default));
    }
    for (name, default) in BOOL_OPTIONS {
        options.insert(name.into(), json!(default));
    }
    Value::Object(options)
}

/// `TALK_AI_PROXY_OPTIONS` with the fields `value` names changed in `current`: the return after a
/// step-in, the budget, the unattended limit (0 is off), the quiet greeting and the chatbox. A
/// field the core does not know, or a value out of its range, refuses the whole request; a saved
/// file keeps what it can read (`loading`).
pub(crate) fn options(value: &Value, current: &Value, loading: bool) -> Option<Value> {
    let value = value.as_object()?;
    let Value::Object(mut options) = options_default() else { unreachable!("an object") };
    for (name, kept) in current.as_object().into_iter().flatten() {
        if options.contains_key(name) {
            options.insert(name.clone(), kept.clone());
        }
    }
    for (name, given) in value {
        let fits = if let Some((_, _, low, high)) = INT_OPTIONS.iter().find(|(known, ..)| known == name) {
            given.as_i64().is_some_and(|v| (*low..=*high).contains(&v))
        } else if BOOL_OPTIONS.iter().any(|(known, _)| known == name) {
            given.is_boolean()
        } else {
            if loading {
                continue;
            }
            return None;
        };
        if fits {
            options.insert(name.clone(), given.clone());
        } else if !loading {
            return None;
        }
    }
    Some(Value::Object(options))
}

/// The machine's settings from the saved ones, as the session starts.
fn settings(core: &Core) -> Settings {
    let config = core.config();
    let options = config.read_json(keys::TALK_AI_PROXY_OPTIONS);
    let int = |name: &str| options[name].as_i64().unwrap_or_else(|| INT_OPTIONS.iter().find(|(n, ..)| *n == name).map_or(0, |o| o.1));
    let strings = |value: &Value| -> Vec<String> { value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect() };
    let vocabulary = config.read_json(keys::REALTIME_ASR_SETTINGS)["vocabulary"].clone();
    let minutes = int("auto_stop_minutes");
    Settings {
        names: strings(&config.read_json(keys::TALK_AI_PROXY_NAMES)),
        quiet_greeting: options["quiet_greeting"] == true,
        resume_after_ms: int("resume_seconds") as u64 * 1000,
        per_minute: int("per_minute") as u32,
        per_ten_minutes: int("per_ten_minutes") as u32,
        unattended_ms: (minutes > 0).then(|| minutes as u64 * 60_000),
        blocked_words: strings(&config.read_json(keys::MIC_WORD_FILTER)),
        hint: speechcpp::prompt_text(&speechcpp::merged_terms(&vocabulary)),
    }
}

// ------------------------------------------------------------------------------ the session

/// The proxy session of the core: the open one, or the last one, whose transcript the user can
/// still read.
#[derive(Default)]
pub(crate) struct ProxySlot(Mutex<Option<Arc<Runtime>>>);

impl ProxySlot {
    fn get(&self) -> Option<Arc<Runtime>> {
        self.0.lock().unwrap().clone()
    }

    fn open(&self) -> Option<Arc<Runtime>> {
        self.get().filter(|runtime| runtime.open())
    }
}

/// One proxy session as the core sees it.
pub(crate) struct Runtime {
    id: u64,
    backend: Backend,
    sender: mpsc::Sender<Input>,
    shared: Mutex<Shared>,
    /// The wall clock at the session's start, in milliseconds: the transcript's times.
    started_wall_ms: u64,
    /// `ASTAROT/Proxy` was set to true and not back to false yet.
    avatar_on: AtomicBool,
}

struct Shared {
    state: State,
    error: Option<&'static str>,
    transcript: Transcript,
}

impl Runtime {
    fn open(&self) -> bool {
        self.shared.lock().unwrap().state.open()
    }

    fn send(&self, input: Input) {
        let _ = self.sender.send(input);
    }

    pub(super) fn status(&self) -> Value {
        let shared = self.shared.lock().unwrap();
        let open = shared.state.open();
        let phase = match shared.state {
            State::Connecting => "connecting",
            State::Idle => "idle",
            State::Failed => "failed",
            _ => "ready",
        };
        let proxy_state = (open && shared.state != State::Connecting).then(|| shared.state.code());
        json!({
            "session_id": self.id,
            "mode": "proxy",
            "provider_id": self.backend.id(),
            "provider_name": self.backend.name(),
            "phase": phase,
            "proxy_state": proxy_state,
            "error": shared.error,
            "sending_audio": false,
            "sending_screen": false,
            "screen_source": null,
            // The answers go into the virtual microphone, where others hear them.
            "share_output": open,
            "manual_turns": false,
        })
    }

    fn transcript(&self) -> Value {
        let shared = self.shared.lock().unwrap();
        let entries: Vec<Value> = shared.transcript.entries().map(|entry| self.entry(entry)).collect();
        json!({ "session_id": self.id, "silent": shared.transcript.silent(), "entries": entries })
    }

    fn entry(&self, entry: &Entry) -> Value {
        json!({
            "id": entry.id,
            "at_ms": self.started_wall_ms + entry.at,
            "role": match entry.role { Role::Heard => "heard", Role::Proxy => "proxy" },
            "speaker": entry.speaker,
            "text": entry.text,
            "outcome": entry.outcome.map(Outcome::code),
        })
    }
}

impl Core {
    fn proxy_enabled(&self) -> bool {
        self.config().experimental().is_on(FEATURE)
    }

    /// Whether a proxy session is open: a conversation with the talk AI cannot start meanwhile.
    pub(super) fn talk_proxy_open(&self) -> bool {
        self.talk_proxy.open().is_some()
    }

    /// The status of the last proxy session, if any.
    pub(super) fn talk_proxy_status(&self) -> Option<Value> {
        self.talk_proxy.get().map(|runtime| runtime.status())
    }

    /// Ends the open proxy session, if any. The avatar parameter goes back to false at once, before
    /// the session's thread ends: at the end of the run, OSC stops right after.
    pub(crate) fn stop_talk_proxy(&self) {
        if let Some(runtime) = self.talk_proxy.open() {
            runtime.send(Input::End);
            if runtime.avatar_on.swap(false, Ordering::SeqCst) {
                self.send_proxy_avatar(false);
            }
        }
    }

    /// Sets `ASTAROT/Proxy` (#1566). False when there is no OSC link.
    fn send_proxy_avatar(&self, on: bool) -> bool {
        self.adapters().is_some_and(|adapters| adapters.send_avatar_parameter(AVATAR_PARAMETER, OscArg::Bool(on)))
    }

    /// The experimental feature was turned off: the open session ends.
    pub(crate) fn stop_talk_proxy_unless_enabled(&self) {
        if !self.proxy_enabled() {
            self.stop_talk_proxy();
        }
    }

    /// A final heard on the listening device, with who spoke when the recognition tells it.
    pub(crate) fn proxy_heard(&self, text: &str, speakers: &[String]) {
        if let Some(runtime) = self.talk_proxy.open() {
            runtime.send(Input::Heard(Heard { text: text.to_owned(), speakers: speakers.to_vec(), voiced_ms: None }));
        }
    }

    /// The user spoke into their microphone: a final or a partial of its recognition.
    pub(crate) fn proxy_user_spoke(&self) {
        if let Some(runtime) = self.talk_proxy.open() {
            runtime.send(Input::UserSpoke);
        }
    }

    /// The user sent typed text.
    pub(crate) fn proxy_user_typed(&self) {
        if let Some(runtime) = self.talk_proxy.open() {
            runtime.send(Input::UserTyped);
        }
    }

    /// Whether the listening device is heard now: its recorder, or its realtime session (also
    /// while it waits for Settings to close).
    fn proxy_listening(&self) -> bool {
        self.config().read(keys::ENABLE_TRANSCRIPTION_RECEIVE) || self.realtime_listening(Source::Speaker)
    }

    /// Whether the microphone is recognised now, so that its finals and partials tell the
    /// session the user speaks.
    fn mic_recognised(&self) -> bool {
        self.config().read(keys::ENABLE_TRANSCRIPTION_SEND) || self.realtime_requested(Source::Mic)
    }

    /// The devices the listening recognition records, by name.
    fn listening_devices(&self) -> Vec<String> {
        let mut names: Vec<String> = self.realtime_endpoint(Source::Speaker).into_iter().collect();
        if let Some(device) = self.audio_devices().target(Source::Speaker, true).filter(|device| !device.is_no_device()) {
            names.push(device.name);
        }
        names
    }

    /// Whether the listening device is the cable the voices play into (#1561).
    fn proxy_feedback(&self) -> bool {
        let Some(voice) = self.voice() else { return false };
        let output = voice.speech_output();
        self.listening_devices().iter().any(|name| astarot_audio_routing::naming::listening_hears_voice(name, &[&output]))
    }

    /// What a start still needs, as fixed codes, in the order the settings page shows them.
    fn proxy_missing(&self) -> Vec<&'static str> {
        let config = self.config();
        let mut missing = Vec::new();
        if config.read_json(keys::TALK_AI_PROXY_NAMES).as_array().is_none_or(Vec::is_empty) {
            missing.push("talk_proxy_names_required");
        }
        if config.read(keys::TALK_AI_PROXY_MODEL).is_empty() {
            missing.push("talk_proxy_model_required");
        }
        if Backend::of(self) == Backend::OpenAi {
            match config.secret(OPENAI_SECRET) {
                Ok(Some(_)) => {}
                Ok(None) => missing.push("talk_key_required"),
                Err(_) => missing.push("talk_credential_unavailable"),
            }
        }
        match self.voice() {
            Some(voice) if voice.speech_on() => {
                if !voice.speaks_into_virtual_mic() {
                    missing.push("talk_proxy_virtual_mic_required");
                }
            }
            _ => missing.push("talk_proxy_speech_required"),
        }
        if !self.proxy_listening() {
            missing.push("talk_proxy_listening_required");
        }
        if self.proxy_feedback() {
            missing.push("talk_proxy_feedback");
        }
        missing
    }

    fn proxy_readiness(&self) -> Value {
        let backend = Backend::of(self);
        let acknowledged = self.config().read(keys::TALK_AI_PROXY_NOTICE_ACK) >= NOTICE_VERSION;
        json!({
            "backend": backend.id(),
            "provider_name": backend.name(),
            "destination": backend.destination(self),
            "cloud": backend == Backend::OpenAi,
            "missing": self.proxy_missing(),
            "notice_version": NOTICE_VERSION,
            "notice_acknowledged": acknowledged,
        })
    }
}

fn refused(code: &str) -> Reply {
    Reply::conflict(code)
}

fn disabled() -> Reply {
    refused("talk_proxy_disabled")
}

/// `/set/enable/talk_ai_proxy`: a new session, with the user's consent given now.
fn start(core: &Arc<Core>, data: &Value) -> Reply {
    let mut session = core.talk_ai.lock().unwrap();
    if core.shutdown_requested() {
        return refused("talk_disabled");
    }
    if !core.proxy_enabled() {
        return disabled();
    }
    if session.direct_open() || core.talk_proxy_open() {
        return refused("talk_already_running");
    }
    let backend = Backend::of(core);
    let destination = backend.destination(core);
    // Consent is tied to the actual destination and is given anew for every start (ADR-018), with
    // the answers going into the virtual microphone, where others hear them.
    if data["backend"] != backend.id()
        || data["destination"] != destination.as_str()
        || data["consent"]["proxy"] != true
        || data["virtual_mic_ack"] != true
    {
        return invalid("talk_proxy_consent_required");
    }
    // Nothing leaves the PC before the sending band shows (ADR-018).
    if data["indicator_visible"] != true {
        return invalid("talk_indicator_required");
    }
    if core.config().read(keys::TALK_AI_PROXY_NOTICE_ACK) < NOTICE_VERSION {
        return refused("talk_proxy_notice_required");
    }
    if let Some(code) = core.proxy_missing().first() {
        return refused(code);
    }
    let key = match backend {
        Backend::OpenAi => match core.config().secret(OPENAI_SECRET) {
            Ok(Some(key)) => Some(key),
            Ok(None) => return refused("talk_key_required"),
            Err(_) => return refused("talk_credential_unavailable"),
        },
        Backend::Local => None,
    };
    let settings = settings(core);
    let engine = ChatEngine {
        base: destination,
        model: core.config().read(keys::TALK_AI_PROXY_MODEL),
        key,
        names: settings.names.clone(),
        note: core.config().read(keys::TALK_AI_PROXY_INSTRUCTIONS),
        transport: Arc::clone(&core.services().translation.transport),
    };
    let options = core.config().read_json(keys::TALK_AI_PROXY_OPTIONS);
    let chatbox = options["chatbox"] == true;
    let avatar = options["avatar_parameter"] != false;
    let (sender, inputs) = mpsc::channel();
    let started_wall_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let runtime = Arc::new(Runtime {
        id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
        backend,
        sender: sender.clone(),
        shared: Mutex::new(Shared { state: State::Connecting, error: None, transcript: Transcript::default() }),
        started_wall_ms,
        avatar_on: AtomicBool::new(false),
    });
    let machine = Machine::new(settings, 0);
    let worker = Worker {
        core: Arc::downgrade(core),
        runtime: Arc::clone(&runtime),
        engine: Arc::new(engine),
        sender,
        started: Instant::now(),
        chatbox,
        avatar,
        avatar_changes: core.adapters().map_or(0, |adapters| adapters.avatar_changes()),
        evaluation: None,
        speech: None,
        muted: false,
        mic: None,
        checked: Instant::now(),
        listening_lost: None,
    };
    let spawned = std::thread::Builder::new().name("talk-ai-proxy".into()).spawn(move || worker.run(machine, inputs));
    if spawned.is_err() {
        return refused("talk_proxy_worker");
    }
    *core.talk_proxy.0.lock().unwrap() = Some(Arc::clone(&runtime));
    session.set_proxy_last(true);
    runtime.send(Input::Ready);
    ok(runtime.status())
}

/// A request on the open session: "Stop the answer" or "Resume".
fn control(core: &Core, data: &Value, input: Input) -> Reply {
    if !core.proxy_enabled() {
        return disabled();
    }
    let Some(runtime) = core.talk_proxy.open() else { return refused("talk_not_ready") };
    if data["session_id"].as_u64() != Some(runtime.id) {
        return refused("talk_not_ready");
    }
    runtime.send(input);
    ok(true)
}

/// A setting of the proxy: saved, and the open session ends, as it was started with the old one.
fn store<T>(core: &Core, key: crate::config::Setting<T>, data: &Value) -> Reply {
    let _session = core.talk_ai.lock().unwrap();
    match core.config().write_json(key, data.clone()) {
        Ok(value) => {
            core.stop_talk_proxy();
            ok(value)
        }
        Err(_) => invalid("talk_settings_invalid"),
    }
}

pub(super) fn add(b: &mut super::super::routes::Builder<'_>) {
    use super::super::routes::OPEN;
    for (name, key) in [
        ("names", keys::TALK_AI_PROXY_NAMES),
        ("options", keys::TALK_AI_PROXY_OPTIONS),
    ] {
        b.get(&format!("/get/data/talk_ai_proxy_{name}"), OPEN, key);
        b.with(&format!("/set/data/talk_ai_proxy_{name}"), OPEN, move |core, data| store(core, key, data));
    }
    for (name, key) in [
        ("instructions", keys::TALK_AI_PROXY_INSTRUCTIONS),
        ("backend", keys::TALK_AI_PROXY_BACKEND),
        ("model", keys::TALK_AI_PROXY_MODEL),
        ("local_url", keys::TALK_AI_PROXY_LOCAL_URL),
    ] {
        b.get(&format!("/get/data/talk_ai_proxy_{name}"), OPEN, key);
        b.with(&format!("/set/data/talk_ai_proxy_{name}"), OPEN, move |core, data| store(core, key, data));
    }
    b.get("/get/data/talk_ai_proxy_notice_ack", OPEN, keys::TALK_AI_PROXY_NOTICE_ACK);
    b.with("/set/data/talk_ai_proxy_notice_ack", OPEN, |core, data| {
        // Only the notice this version shows can be acknowledged.
        if data.as_i64() != Some(NOTICE_VERSION) {
            return invalid("talk_settings_invalid");
        }
        match core.config().write_json(keys::TALK_AI_PROXY_NOTICE_ACK, data.clone()) {
            Ok(value) => ok(value),
            Err(_) => invalid("talk_settings_invalid"),
        }
    });
    b.with("/get/data/talk_ai_proxy_readiness", OPEN, |core, _| {
        if !core.proxy_enabled() {
            return disabled();
        }
        ok(core.proxy_readiness())
    });
    b.with("/set/enable/talk_ai_proxy", OPEN, start);
    b.with("/set/disable/talk_ai_proxy", OPEN, |core, _| {
        core.stop_talk_proxy();
        ok(core.talk_proxy_status().unwrap_or_else(|| core.talk_ai.lock().unwrap().idle_status()))
    });
    b.with("/set/data/talk_ai_proxy_stop_answer", OPEN, |core, data| control(core, data, Input::StopAnswer));
    b.with("/set/data/talk_ai_proxy_resume", OPEN, |core, data| control(core, data, Input::Resume));
    b.with("/get/data/talk_ai_proxy_transcript", OPEN, |core, _| {
        if !core.proxy_enabled() {
            return disabled();
        }
        ok(core.talk_proxy.get().map_or_else(|| json!({ "session_id": null, "silent": 0, "entries": [] }), |runtime| runtime.transcript()))
    });
    b.with("/set/data/talk_ai_proxy_clear_transcript", OPEN, |core, _| {
        if !core.proxy_enabled() {
            return disabled();
        }
        match core.talk_proxy.get() {
            Some(runtime) if runtime.open() => runtime.send(Input::ClearTranscript),
            Some(runtime) => runtime.shared.lock().unwrap().transcript = Transcript::default(),
            None => {}
        }
        ok(true)
    });
}

// ------------------------------------------------------------------------------ the worker

/// An answer given to speech, until it is spoken or not.
struct Speech {
    turn: u64,
    /// The speech counts when it was given.
    before: super::super::voice::SpeechCounts,
    started: bool,
    at: Instant,
}

/// The session's own watch of the microphone's level, while nothing recognises it.
struct MicWatch {
    capture: Box<dyn astarot_transcription::capture::Capture>,
}

impl MicWatch {
    fn stop(mut self) {
        self.capture.request_stop();
        let _ = self.capture.stop();
    }
}

struct Worker {
    core: Weak<Core>,
    runtime: Arc<Runtime>,
    engine: Arc<dyn ProxyEngine>,
    sender: mpsc::Sender<Input>,
    started: Instant,
    chatbox: bool,
    /// Set `ASTAROT/Proxy` while the session is open (#1566).
    avatar: bool,
    /// The avatar changes VRChat had said when the parameter was last sent.
    avatar_changes: u64,
    evaluation: Option<(u64, Cancel)>,
    speech: Option<Speech>,
    muted: bool,
    mic: Option<MicWatch>,
    checked: Instant,
    listening_lost: Option<Instant>,
}

impl Worker {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn run(mut self, mut machine: Machine, inputs: mpsc::Receiver<Input>) {
        loop {
            let input = match inputs.recv_timeout(TICK) {
                Ok(input) => input,
                Err(mpsc::RecvTimeoutError::Timeout) => Input::Tick,
                Err(mpsc::RecvTimeoutError::Disconnected) => Input::End,
            };
            let mut pending = vec![input];
            if self.core.upgrade().is_none_or(|core| core.shutdown_requested()) {
                pending.push(Input::End);
            } else if matches!(pending[0], Input::Tick) {
                pending.extend(self.observe());
            }
            for input in pending {
                let effects = machine.step(input, self.now());
                let ended = self.carry_out(&machine, effects);
                if ended {
                    self.finish();
                    return;
                }
            }
        }
    }

    /// What changed outside the session since the last tick.
    fn observe(&mut self) -> Vec<Input> {
        let Some(core) = self.core.upgrade() else { return vec![Input::End] };
        let mut inputs = Vec::new();
        let muted = core.voice().is_some_and(|voice| voice.muted());
        if muted != self.muted {
            self.muted = muted;
            inputs.push(Input::Mute(muted));
        }
        if let Some(speech) = self.speech.as_mut() {
            let counts = core.voice().map(|voice| voice.speech_counts()).unwrap_or_default();
            if !speech.started && counts.active {
                speech.started = true;
                inputs.push(Input::PlaybackStarted { turn: speech.turn });
            }
            let settled = counts.settled() > speech.before.settled() && !counts.active && counts.queued == 0;
            if settled || speech.at.elapsed() >= SPEECH_WAIT {
                let completed = counts.completed > speech.before.completed;
                inputs.push(Input::PlaybackEnded { turn: speech.turn, completed });
                self.speech = None;
            }
        }
        // A new avatar starts from its defaults: the badge goes again.
        let changes = core.adapters().map_or(self.avatar_changes, |adapters| adapters.avatar_changes());
        if changes != self.avatar_changes {
            self.avatar_changes = changes;
            if self.runtime.avatar_on.load(Ordering::SeqCst) {
                core.send_proxy_avatar(true);
            }
        }
        if self.checked.elapsed() >= CHECK_EVERY {
            self.checked = Instant::now();
            if core.proxy_feedback() {
                inputs.push(Input::Feedback);
            }
            if core.proxy_listening() {
                self.listening_lost = None;
            } else if self.listening_lost.get_or_insert_with(Instant::now).elapsed() >= LISTENING_GRACE {
                inputs.push(Input::ListeningFailed);
            }
            self.watch_microphone(&core);
        }
        inputs
    }

    /// Opens the session's own watch of the microphone while nothing recognises it, and closes it
    /// once something does.
    fn watch_microphone(&mut self, core: &Arc<Core>) {
        if core.mic_recognised() {
            if let Some(mic) = self.mic.take() {
                mic.stop();
            }
            return;
        }
        if self.mic.is_some() {
            return;
        }
        let capture = (core.services().transcription.capture)(core.config().environment());
        let Some(target) = core
            .audio_devices()
            .target(Source::Mic, true)
            .filter(|device| !device.is_no_device())
            .map(Target::Device)
            .or_else(|| capture.default_endpoint(Source::Mic).ok().map(Target::Endpoint))
        else {
            return;
        };
        let threshold = core.config().read(keys::MIC_THRESHOLD).max(1) as u32;
        let sender = self.sender.clone();
        let (mut loud_ms, mut last_report) = (0_u64, None::<Instant>);
        let on_audio = Box::new(move |samples: &[i16], rate: u32, channels: u16, _: Option<Duration>| -> bool {
            if rate == 0 || channels == 0 || samples.is_empty() {
                return true;
            }
            let mono = pcm::to_mono(samples, channels.into());
            let ms = mono.len() as u64 * 1000 / u64::from(rate);
            if pcm::rms(&mono) >= threshold {
                loud_ms += ms;
            } else {
                loud_ms = 0;
            }
            if loud_ms >= MIC_SPEECH_MS && last_report.is_none_or(|at| at.elapsed().as_millis() as u64 >= MIC_REPEAT_MS) {
                last_report = Some(Instant::now());
                return sender.send(Input::UserSpoke).is_ok();
            }
            true
        });
        if let Ok(capture) = capture.open(Source::Mic, &target, Duration::from_secs(5), on_audio, Box::new(|_| {})) {
            self.mic = Some(MicWatch { capture });
        }
    }

    /// Carries out what the machine asked for. Returns whether the session ended.
    fn carry_out(&mut self, machine: &Machine, effects: Vec<Effect>) -> bool {
        let mut status = false;
        let mut transcript = false;
        let mut ended = None;
        for effect in effects {
            match effect {
                Effect::Evaluate { turn, context } => {
                    let cancel = Cancel::new();
                    let (engine, sender, stop) = (Arc::clone(&self.engine), self.sender.clone(), cancel.clone());
                    let spawned = std::thread::Builder::new().name("talk-ai-proxy-engine".into()).spawn(move || {
                        let input = match engine.decide(&context, &stop) {
                            Ok(decision) => Input::Decided { turn, decision },
                            Err(error) => Input::EngineFailed { turn, error },
                        };
                        if !stop.is_cancelled() {
                            let _ = sender.send(input);
                        }
                    });
                    if spawned.is_err() {
                        let _ = self.sender.send(Input::EngineFailed { turn, error: astarot_talk_ai::proxy::EngineError::Unreachable });
                    }
                    self.evaluation = Some((turn, cancel));
                }
                Effect::CancelEvaluation { turn } => {
                    if let Some((current, cancel)) = self.evaluation.take() {
                        if current == turn {
                            cancel.cancel();
                        } else {
                            self.evaluation = Some((current, cancel));
                        }
                    }
                }
                Effect::Speak { turn, spoken, reply } => self.speak(turn, &spoken, &reply),
                Effect::CancelSpeech { turn } => {
                    if self.speech.as_ref().is_some_and(|speech| speech.turn == turn) {
                        self.speech = None;
                        if let Some(voice) = self.core.upgrade().and_then(|core| core.voice().cloned()) {
                            voice.cancel_chat_speech();
                        }
                    }
                }
                Effect::State(_) => status = true,
                Effect::Transcript => transcript = true,
                Effect::Ended(ending) => ended = Some(ending),
            }
        }
        {
            let mut shared = self.runtime.shared.lock().unwrap();
            shared.state = machine.state();
            if transcript {
                shared.transcript = machine.transcript().clone();
            }
            if let Some(ending) = ended {
                shared.error = ending.code();
            }
        }
        self.sync_avatar(machine.state());
        if let Some(core) = self.core.upgrade() {
            if status || ended.is_some() {
                core.notify("talk_ai_status", self.runtime.status());
            }
            if transcript {
                core.notify("talk_ai_proxy_transcript", self.runtime.transcript());
            }
        }
        ended.is_some()
    }

    /// Keeps `ASTAROT/Proxy` with the session: true while it is open, false once it is not.
    fn sync_avatar(&self, state: State) {
        let Some(core) = self.core.upgrade() else { return };
        let wanted = self.avatar && state.open() && state != State::Connecting;
        if wanted && !self.runtime.avatar_on.load(Ordering::SeqCst) {
            // Marked on before it goes, so that a stop meanwhile sends false after it.
            self.runtime.avatar_on.store(true, Ordering::SeqCst);
            core.send_proxy_avatar(true);
        } else if !wanted && self.runtime.avatar_on.swap(false, Ordering::SeqCst) {
            core.send_proxy_avatar(false);
        }
    }

    /// Gives an answer to speech: into the virtual microphone, in the user's voice.
    fn speak(&mut self, turn: u64, spoken: &str, reply: &str) {
        let Some(core) = self.core.upgrade() else { return };
        let Some(voice) = core.voice().cloned() else {
            let _ = self.sender.send(Input::PlaybackEnded { turn, completed: false });
            return;
        };
        let before = voice.speech_counts();
        let japanese = astarot_talk_ai::proxy::safety::is_japanese(spoken);
        let id = format!("talk-ai-proxy-{}-{turn}", self.runtime.id);
        if voice.speak_proxy_answer(id, spoken, japanese) {
            self.speech = Some(Speech { turn, before, started: false, at: Instant::now() });
        } else {
            let _ = self.sender.send(Input::PlaybackEnded { turn, completed: false });
        }
        if self.chatbox {
            let _ = core.chatbox_send(&format!("[AI Proxy] {reply}"), &|| true);
        }
    }

    /// Lets go of everything the session holds.
    fn finish(&mut self) {
        if let Some((_, cancel)) = self.evaluation.take() {
            cancel.cancel();
        }
        if self.speech.take().is_some()
            && let Some(voice) = self.core.upgrade().and_then(|core| core.voice().cloned())
        {
            voice.cancel_chat_speech();
        }
        if let Some(mic) = self.mic.take() {
            mic.stop();
        }
        if self.runtime.avatar_on.swap(false, Ordering::SeqCst)
            && let Some(core) = self.core.upgrade()
        {
            core.send_proxy_avatar(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_take_only_what_the_proxy_can_use() {
        assert!(valid_names(&json!([])));
        assert!(valid_names(&json!(["Mio", "みお", "Mio-chan", "みおちゃん", "K"])));
        assert!(!valid_names(&json!(["a", "b", "c", "d", "e", "f"])), "six names");
        assert!(!valid_names(&json!([""])));
        assert!(!valid_names(&json!(["ok", 3])));
        assert!(!valid_names(&json!("Mio")));
        for model in ["", "gpt-4.1-mini", "qwen3:8b", "lmstudio-community/gemma-3-12b"] {
            assert!(valid_model(model), "{model}");
        }
        for model in ["has space", "bad\"quote", &"a".repeat(129)] {
            assert!(!valid_model(model), "{model}");
        }
        for url in ["http://127.0.0.1:11434/v1", "http://localhost:1234/v1", "http://192.168.1.20:8080/v1", "https://10.0.0.2/v1"] {
            assert!(valid_local_url(url), "{url}");
        }
        for url in ["http://8.8.8.8/v1", "https://api.openai.com/v1", "http://127.0.0.1:11434/v1?key=x", "ws://127.0.0.1/v1", "http://user@127.0.0.1/v1", ""] {
            assert!(!valid_local_url(url), "{url}");
        }
    }

    #[test]
    fn the_options_change_one_field_at_a_time_within_their_ranges() {
        let current = options_default();
        assert_eq!(current["resume_seconds"], 20);
        assert_eq!(current["auto_stop_minutes"], 60);
        assert_eq!(current["chatbox"], false);
        assert_eq!(current["avatar_parameter"], true, "the avatar's badge is on unless the user turns it off");
        let changed = options(&json!({ "auto_stop_minutes": 0, "quiet_greeting": true }), &current, false).unwrap();
        assert_eq!((changed["auto_stop_minutes"].clone(), changed["quiet_greeting"].clone(), changed["per_minute"].clone()), (json!(0), json!(true), json!(6)));
        for bad in [json!({ "per_minute": 0 }), json!({ "resume_seconds": 301 }), json!({ "chatbox": "yes" }), json!({ "unknown": 1 }), json!([])] {
            assert_eq!(options(&bad, &current, false), None, "{bad}");
        }
        // A saved file keeps what it can read.
        let loaded = options(&json!({ "per_minute": 99, "unknown": 1, "chatbox": true }), &current, true).unwrap();
        assert_eq!((loaded["per_minute"].clone(), loaded["chatbox"].clone()), (json!(6), json!(true)));
        assert!(loaded.get("unknown").is_none());
    }
}
