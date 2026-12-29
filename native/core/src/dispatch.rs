//! Requests from the UI: the queue, the locks and the workers (`Main` in [`src-python/mainloop.py`]).
//!
//! The rules (`docs/spec/ipc-protocol.md`, "並行性とロック"):
//!
//! - Requests wait in one queue served by three workers. Requests that share a lock run in the
//!   order they arrived, each answered before the next starts; requests under different locks may
//!   run at the same time.
//! - Every endpoint has a lock. `/set/enable/x` and `/set/disable/x` share one, and so do a few
//!   groups (typing, one provider's credentials or LM Studio's or Ollama's connection, the OBS
//!   and WebSocket servers).
//! - A request whose lock is busy stays at the head of its lock's line without holding a worker.
//!   If it waits about 20 s it is answered 423 without running. Each request counts its own 20 s
//!   from when it is the next under its lock; the moments a request waiting for start-up holds
//!   the lock, only to find that start-up has not ended, do not count.
//! - Before start-up ends, endpoints marked "wait" answer 423 inside; the request is tried again
//!   every 0.1 s, still at the head of its line, and after 300 tries (about 30 s) answered 423.
//! - The stop requests of the voice features skip the queue, so that busy workers do not delay
//!   them.
//! - A handler holds its request's lock key while it runs and never waits for another request, so
//!   the keys do not nest. The core's own locks come after the key, in the order of
//!   `controller/lock_order.rs` (#1344).
//!
//! [`src-python/mainloop.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/mainloop.py

mod command;

pub use command::{
    CoreCommand, CoreSwitch, LocalServer, MessageFormatKind, ObsColorField, ObsNumericField,
    OverlayLogKind, ProviderConnectionTarget, ProviderModelTarget, ProviderUrlTarget,
    RemoteSecretTarget, SecretKeyInput, TalkAiKeySlot, TranscriptionCountField,
    WhisperThresholdField,
};

use crate::protocol::{Incoming, Reply, ReplyTo, Request, parse_line};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_WORKER_COUNT: usize = 3;
pub const LOCK_BUSY_RETRY_INTERVAL: Duration = Duration::from_millis(50);
pub const LOCK_BUSY_MAX_RETRIES: u32 = 400;
pub const ENDPOINT_LOCKED_RETRY_INTERVAL: Duration = Duration::from_millis(100);
pub const ENDPOINT_LOCKED_MAX_RETRIES: u32 = 300;

/// Answered as they arrive: they only signal workers, and must not wait behind a busy one.
pub const IMMEDIATE_ENDPOINTS: [&str; 9] = [
    "/run/stop_voice",
    "/run/disable_tts",
    "/run/mute_voice",
    "/run/resume_voice",
    "/run/stop_direct_voice",
    "/run/stop_realtime_asr",
    "/run/stop_speech_server",
    "/run/stop_voice_audition",
    // A saved phrase's recording (#1746).
    "/run/stop_saved_phrases_recording",
];

pub type Handler = Arc<dyn Fn(&Value) -> Reply + Send + Sync>;

/// One endpoint: its handler, and whether it waits for start-up to end.
#[derive(Clone)]
pub struct Route {
    pub wait_for_init: bool,
    pub handler: Handler,
}

// A switch can change on another lock key after its handler returns. Let its
// owner publish the current value under the same lock as its notifications.
type Publish = Arc<dyn Fn(&Value, &Value, &dyn Fn(&Value)) + Send + Sync>;

/// The endpoints, in the order they were added (the order of `mapping` in Python).
#[derive(Clone, Default)]
pub struct Routes {
    order: Vec<String>,
    routes: HashMap<String, Route>,
    publishers: HashMap<String, Publish>,
}

impl Routes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an endpoint. Adding one twice is a programming error.
    pub fn add(&mut self, endpoint: &str, wait_for_init: bool, handler: impl Fn(&Value) -> Reply + Send + Sync + 'static) {
        assert!(!self.routes.contains_key(endpoint), "{endpoint} is routed twice");
        self.order.push(endpoint.to_string());
        self.routes.insert(endpoint.to_string(), Route { wait_for_init, handler: Arc::new(handler) });
    }

    pub(crate) fn on_success(&mut self, endpoint: &str, publish: Publish) {
        assert!(self.contains(endpoint));
        self.publishers.insert(endpoint.into(), publish);
    }

    pub(crate) fn publish(&self, endpoint: Option<&str>, status: u16, data: &Value, result: &Value, send: impl Fn(&Value)) {
        if status == 200 && let Some(publish) = endpoint.and_then(|name| self.publishers.get(name)) {
            publish(data, result, &send);
        } else {
            send(result);
        }
    }

    pub fn get(&self, endpoint: &str) -> Option<&Route> {
        self.routes.get(endpoint)
    }

    pub fn endpoints(&self) -> impl Iterator<Item = &str> {
        self.order.iter().map(String::as_str)
    }

    pub fn contains(&self, endpoint: &str) -> bool {
        self.routes.contains_key(endpoint)
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

/// A provider whose credentials, URL, connection check, and model selection serialize under one lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CredentialProvider {
    DeepL,
    GoogleCloud,
    Papago,
    Plamo,
    Gemini,
    OpenAi,
    Groq,
    OpenRouter,
    OpenAiCompatible,
    GroqWhisper,
    OpenAiWhisper,
    CustomWhisper,
    Deepgram,
    LmStudio,
    Ollama,
}

impl CredentialProvider {
    pub const ALL: [Self; 15] = [
        Self::DeepL,
        Self::GoogleCloud,
        Self::Papago,
        Self::Plamo,
        Self::Gemini,
        Self::OpenAi,
        Self::Groq,
        Self::OpenRouter,
        Self::OpenAiCompatible,
        Self::GroqWhisper,
        Self::OpenAiWhisper,
        Self::CustomWhisper,
        Self::Deepgram,
        Self::LmStudio,
        Self::Ollama,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DeepL => "deepl",
            Self::GoogleCloud => "google_cloud",
            Self::Papago => "papago",
            Self::Plamo => "plamo",
            Self::Gemini => "gemini",
            Self::OpenAi => "openai",
            Self::Groq => "groq",
            Self::OpenRouter => "openrouter",
            Self::OpenAiCompatible => "openai_compatible",
            Self::GroqWhisper => "groq_whisper",
            Self::OpenAiWhisper => "openai_whisper",
            Self::CustomWhisper => "custom_whisper",
            Self::Deepgram => "deepgram",
            Self::LmStudio => "lmstudio",
            Self::Ollama => "ollama",
        }
    }

    /// Resolves an auth-key endpoint suffix (such as `"deepl_auth_key"`) to its provider.
    pub fn from_auth_key_endpoint(name: &str) -> Option<Self> {
        let prefix = name.strip_suffix("_auth_key")?;
        Self::ALL.into_iter().find(|provider| {
            !matches!(provider, Self::LmStudio | Self::Ollama) && provider.as_str() == prefix
        })
    }

    /// The canonical `/set/data/<provider>_auth_key` endpoint.
    pub const fn set_auth_key_endpoint(self) -> &'static str {
        match self {
            Self::DeepL => "/set/data/deepl_auth_key",
            Self::GoogleCloud => "/set/data/google_cloud_auth_key",
            Self::Papago => "/set/data/papago_auth_key",
            Self::Plamo => "/set/data/plamo_auth_key",
            Self::Gemini => "/set/data/gemini_auth_key",
            Self::OpenAi => "/set/data/openai_auth_key",
            Self::Groq => "/set/data/groq_auth_key",
            Self::OpenRouter => "/set/data/openrouter_auth_key",
            Self::OpenAiCompatible => "/set/data/openai_compatible_auth_key",
            Self::GroqWhisper => "/set/data/groq_whisper_auth_key",
            Self::OpenAiWhisper => "/set/data/openai_whisper_auth_key",
            Self::CustomWhisper => "/set/data/custom_whisper_auth_key",
            Self::Deepgram => "/set/data/deepgram_auth_key",
            Self::LmStudio => "/set/data/lmstudio_auth_key",
            Self::Ollama => "/set/data/ollama_auth_key",
        }
    }

    /// The canonical `/set/data/<provider>_auth_key_and_url` endpoint for URL-paired providers.
    pub const fn set_auth_key_and_url_endpoint(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "/set/data/openai_compatible_auth_key_and_url",
            Self::CustomWhisper => "/set/data/custom_whisper_auth_key_and_url",
            _ => self.set_auth_key_endpoint(),
        }
    }

    /// The canonical `/delete/data/<provider>_auth_key` endpoint.
    pub const fn delete_auth_key_endpoint(self) -> &'static str {
        match self {
            Self::DeepL => "/delete/data/deepl_auth_key",
            Self::GoogleCloud => "/delete/data/google_cloud_auth_key",
            Self::Papago => "/delete/data/papago_auth_key",
            Self::Plamo => "/delete/data/plamo_auth_key",
            Self::Gemini => "/delete/data/gemini_auth_key",
            Self::OpenAi => "/delete/data/openai_auth_key",
            Self::Groq => "/delete/data/groq_auth_key",
            Self::OpenRouter => "/delete/data/openrouter_auth_key",
            Self::OpenAiCompatible => "/delete/data/openai_compatible_auth_key",
            Self::GroqWhisper => "/delete/data/groq_whisper_auth_key",
            Self::OpenAiWhisper => "/delete/data/openai_whisper_auth_key",
            Self::CustomWhisper => "/delete/data/custom_whisper_auth_key",
            Self::Deepgram => "/delete/data/deepgram_auth_key",
            Self::LmStudio => "/delete/data/lmstudio_auth_key",
            Self::Ollama => "/delete/data/ollama_auth_key",
        }
    }
}

/// The typed lock key an endpoint or [`CoreCommand`] runs under.
///
/// Legacy wire requests and typed [`CoreCommand`]s resolve to equal `LockKey` values so they
/// serialize in FIFO order on the same queue during the staged migration.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LockKey {
    /// `/run/typing_message_box` and `/run/stop_typing_message_box`.
    TypingMessageBox,
    /// One provider's credentials, URL, connection check, and model selection.
    Credential(CredentialProvider),
    /// OBS Browser Source and WebSocket server lifecycle and configuration.
    ObsWebSocketLifecycle,
    /// Paired `/set/enable/<name>` and `/set/disable/<name>` toggle lock.
    Toggle(Cow<'static, str>),
    /// Single-endpoint lock.
    Endpoint(Cow<'static, str>),
}

impl LockKey {
    /// Resolves a legacy endpoint string to its typed [`LockKey`].
    pub fn for_endpoint(endpoint: &str) -> Self {
        if endpoint == "/run/typing_message_box" || endpoint == "/run/stop_typing_message_box" {
            return Self::TypingMessageBox;
        }
        for provider in CredentialProvider::ALL {
            let name = provider.as_str();
            // Papago's secret is checked with its Client ID, as the compatible endpoint's key is with
            // its URL: the ID changes in turn with the secret's save and delete.
            let credential = endpoint == format!("/set/data/{name}_auth_key")
                || endpoint == format!("/delete/data/{name}_auth_key")
                || endpoint == format!("/set/data/selected_{name}_model")
                || (provider == CredentialProvider::Papago && endpoint == "/set/data/papago_client_id");
            let url = matches!(provider, CredentialProvider::OpenAiCompatible | CredentialProvider::CustomWhisper)
                && (endpoint == format!("/set/data/{name}_url")
                    || endpoint == format!("/set/data/{name}_auth_key_and_url")
                    || (provider == CredentialProvider::OpenAiCompatible && endpoint == "/run/openai_compatible_connection"));
            // LM Studio and Ollama have no key: saving the address, checking the saved one, reading
            // the model list and choosing a model each replace or read the one connection, so they
            // take turns too (#2020). A check of the old address no longer drops the connection a new
            // one put in, and the list an old server gave no longer stands for a new one's.
            let server = matches!(provider, CredentialProvider::LmStudio | CredentialProvider::Ollama)
                && (endpoint == format!("/set/data/{name}_url")
                    || endpoint == format!("/run/{name}_connection")
                    || endpoint == format!("/get/data/selectable_{name}_model_list"));
            if credential || url || server {
                return Self::Credential(provider);
            }
        }
        if [
            "/set/enable/websocket_server", "/set/disable/websocket_server",
            "/set/enable/obs_browser_source", "/set/disable/obs_browser_source",
            "/set/data/websocket_host", "/set/data/websocket_port",
            "/set/data/obs_browser_source_port", "/set/data/websocket_tls",
            "/run/regenerate_websocket_auth_token",
        ]
        .contains(&endpoint)
        {
            return Self::ObsWebSocketLifecycle;
        }
        if let Some(name) = endpoint.strip_prefix("/set/enable/").or_else(|| endpoint.strip_prefix("/set/disable/")) {
            return Self::Toggle(Cow::Owned(name.to_owned()));
        }
        Self::Endpoint(Cow::Owned(endpoint.to_owned()))
    }

    /// Formats this lock key in its canonical wire string form.
    pub fn as_wire(&self) -> String {
        match self {
            Self::TypingMessageBox => "/lock/typing_message_box".into(),
            Self::Credential(provider) => format!("/lock/credential/{}", provider.as_str()),
            Self::ObsWebSocketLifecycle => "/lock/obs_websocket_lifecycle".into(),
            Self::Toggle(name) => format!("/lock/set/{name}"),
            Self::Endpoint(endpoint) => endpoint.to_string(),
        }
    }
}

/// The lock an endpoint runs under.
pub fn canonical_lock_key(endpoint: &str) -> String {
    LockKey::for_endpoint(endpoint).as_wire()
}

/// The settings window's requests (#1236). The app's shell names them so as it writes them; the
/// settings window may ask for everything the main window may.
pub const SETTINGS_WINDOW_ORIGIN: &str = "settings";

/// Where answers go, one line each, and the log of what came and went.
pub trait Output: Send + Sync {
    fn answer(&self, status: u16, endpoint: Option<&str>, result: &Value);
    /// The answer to a request: the line repeats what the request said about itself (its origin,
    /// #1236, and its `request_id`, #1327), so the window that asked, and the request in it, tell
    /// this answer from the others. Without a line format of its own, the plain answer.
    fn answer_for(&self, status: u16, endpoint: Option<&str>, result: &Value, to: &ReplyTo) {
        let _ = to;
        self.answer(status, endpoint, result);
    }
    fn received(&self, endpoint: &str, data: &Value);
    fn note(&self, text: &str);
}

/// Changes a request's data before it waits in the queue: generation stamps that a later stop
/// can invalidate (`_voice_generation`, `_realtime_generation`, `_direct_generation`).
pub type Stamp = Arc<dyn Fn(&str, &mut Value) + Send + Sync>;

/// Executes a typed [`CoreCommand`] and returns its [`Reply`].
pub type CommandHandler = Arc<dyn Fn(&CoreCommand) -> Reply + Send + Sync>;

/// Stamps a typed [`CoreCommand`] before it waits in the queue.
pub type CommandStamp = Arc<dyn Fn(&mut CoreCommand) + Send + Sync>;

/// Publishes a typed [`CoreCommand`]'s reply under any lock required to serialize with switch notices.
pub type CommandPublish = Arc<dyn Fn(&CoreCommand, u16, &Value, &dyn Fn(&Value)) + Send + Sync>;

/// Typed command callbacks wired into [`Dispatcher::with_commands`].
#[derive(Clone)]
pub struct CommandHooks {
    pub handle: CommandHandler,
    pub stamp: Option<CommandStamp>,
    pub publish: Option<CommandPublish>,
}

enum PendingPayload {
    Wire { endpoint: Option<String>, data: Value },
    Command(CoreCommand),
}

impl PendingPayload {
    fn is_transcription_disable(&self) -> bool {
        match self {
            Self::Wire { endpoint, .. } => matches!(
                endpoint.as_deref(),
                Some("/set/disable/transcription_send" | "/set/disable/transcription_receive")
            ),
            Self::Command(command) => command.is_transcription_disable(),
        }
    }
}

struct Pending {
    payload: PendingPayload,
    reply_to: ReplyTo,
    attempt: u32,
    ready_at: Instant,
    busy_until: Option<Instant>,
}

struct QueueState {
    pending: VecDeque<Pending>,
    busy: HashSet<LockKey>,
    unfinished: usize,
}

/// The receiver and the workers.
pub struct Dispatcher {
    routes: Routes,
    commands: Option<CommandHooks>,
    initialized: AtomicBool,
    stopping: AtomicBool,
    output: Arc<dyn Output>,
    stamp: Option<Stamp>,
    lock_keys: HashSet<LockKey>,
    queue: Mutex<QueueState>,
    ready: Condvar,
    idle: Condvar,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Dispatcher {
    pub fn new(routes: Routes, output: Arc<dyn Output>, stamp: Option<Stamp>) -> Arc<Self> {
        Self::with_commands(routes, output, stamp, None)
    }

    /// Creates a dispatcher that serves both legacy [`Routes`] and typed [`CoreCommand`]s on the
    /// same worker pool, queue, and [`LockKey`] serialization rules.
    pub fn with_commands(
        routes: Routes,
        output: Arc<dyn Output>,
        stamp: Option<Stamp>,
        commands: Option<CommandHooks>,
    ) -> Arc<Self> {
        let lock_keys = routes.endpoints().map(LockKey::for_endpoint).collect();
        Arc::new(Self {
            routes,
            commands,
            initialized: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            output,
            stamp,
            lock_keys,
            queue: Mutex::new(QueueState { pending: VecDeque::new(), busy: HashSet::new(), unfinished: 0 }),
            ready: Condvar::new(),
            idle: Condvar::new(),
            threads: Mutex::new(Vec::new()),
        })
    }

    pub fn routes(&self) -> &Routes {
        &self.routes
    }

    /// Starts the workers.
    pub fn start(self: &Arc<Self>, workers: usize) {
        let mut threads = self.threads.lock().unwrap();
        for index in 0..workers.max(1) {
            let this = Arc::clone(self);
            threads.push(
                std::thread::Builder::new()
                    .name(format!("main_handler_{index}"))
                    .spawn(move || this.worker())
                    .expect("a worker thread starts"),
            );
        }
    }

    /// Start-up has ended: every endpoint is open from now on.
    pub fn open(&self) {
        self.initialized.store(true, Ordering::SeqCst);
        self.ready.notify_all();
    }

    pub fn is_open(&self) -> bool {
        self.initialized.load(Ordering::SeqCst)
    }

    /// Handles one line from the UI (`Main.receiver`, one iteration).
    pub fn receive_line(&self, line: &str) {
        match parse_line(line) {
            Incoming::Nothing => {}
            Incoming::Malformed => self.output.note("A request line could not be read"),
            Incoming::Request(request) => self.receive(request),
        }
    }

    fn refuse_unknown_origin(&self, endpoint: Option<&str>, reply_to: &ReplyTo) -> bool {
        if reply_to.origin.as_ref().is_some_and(|origin| origin.as_str() != Some(SETTINGS_WINDOW_ORIGIN)) {
            self.output.note("Refused a request from an unknown origin");
            let code = crate::errors::UiErrorCode::RequestOriginRefused;
            self.output.answer_for(
                crate::errors::refusal_status(code.as_str()),
                endpoint,
                &json!({ "error_code": code.as_str() }),
                reply_to,
            );
            return true;
        }
        false
    }

    pub fn receive(&self, request: Request) {
        let Request { endpoint, mut data, reply_to } = request;
        if self.refuse_unknown_origin(endpoint.as_deref(), &reply_to) {
            return;
        }
        if let Some(name) = endpoint.as_deref() {
            if !crate::log::is_quiet_poll(name, 200) {
                self.output.received(name, &data);
            }
            if IMMEDIATE_ENDPOINTS.contains(&name) {
                let reply = self.call(Some(name), &data);
                self.output.answer_for(reply.status, Some(name), &reply.result, &reply_to);
                return;
            }
            if let Some(stamp) = &self.stamp {
                stamp(name, &mut data);
            }
        }
        self.enqueue(PendingPayload::Wire { endpoint, data }, reply_to);
    }

    /// Receives a typed [`CoreCommand`] directly, bypassing wire framing and JSON decoding.
    pub fn receive_command(&self, mut command: CoreCommand, reply_to: ReplyTo) {
        let endpoint = command.endpoint();
        if self.refuse_unknown_origin(Some(endpoint), &reply_to) {
            return;
        }
        if !crate::log::is_quiet_poll(endpoint, 200) {
            self.output.received(endpoint, &command.log_payload());
        }
        if command.is_immediate() {
            let reply = self.call_command(&command);
            self.output.answer_for(reply.status, Some(endpoint), &reply.result, &reply_to);
            return;
        }
        if let Some(stamp) = self.commands.as_ref().and_then(|c| c.stamp.as_ref()) {
            stamp(&mut command);
        }
        self.enqueue(PendingPayload::Command(command), reply_to);
    }

    fn enqueue(&self, payload: PendingPayload, reply_to: ReplyTo) {
        let mut queue = self.queue.lock().unwrap();
        queue.pending.push_back(Pending { payload, reply_to, attempt: 0, ready_at: Instant::now(), busy_until: None });
        queue.unfinished += 1;
        self.ready.notify_all();
    }

    fn lock_key(&self, endpoint: Option<&str>) -> Option<LockKey> {
        let key = LockKey::for_endpoint(endpoint?);
        self.lock_keys.contains(&key).then_some(key)
    }

    fn pending_lock_key(&self, pending: &Pending) -> Option<LockKey> {
        match &pending.payload {
            PendingPayload::Wire { endpoint, .. } => self.lock_key(endpoint.as_deref()),
            PendingPayload::Command(command) => self.commands.is_some().then(|| command.lock_key()),
        }
    }

    /// Runs a handler: 404 for an unknown endpoint, 423 while it waits for start-up, 500 for a panic.
    pub fn call(&self, endpoint: Option<&str>, data: &Value) -> Reply {
        let Some(route) = endpoint.and_then(|e| self.routes.get(e)) else {
            return Reply::status(404, "Invalid endpoint");
        };
        // Applying paths is available during startup. Changing the engine
        // requires the same initialized state as the explicit engine setter.
        let selects_engine = endpoint == Some("/run/apply_model_download") && data["select_if_empty"] == true;
        if (route.wait_for_init || selects_engine) && !self.is_open() {
            return Reply::status(423, "Locked endpoint");
        }
        let handler = Arc::clone(&route.handler);
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(data))) {
            Ok(reply) => reply,
            Err(_) => {
                self.output.note("A request handler failed");
                Reply::status(500, "Internal error")
            }
        }
    }

    /// Runs a typed [`CoreCommand`]: 404 when no command handler is wired, 423 while it waits for
    /// start-up, 500 for a panic.
    pub fn call_command(&self, command: &CoreCommand) -> Reply {
        let Some(commands) = self.commands.as_ref() else {
            return Reply::status(404, "Invalid endpoint");
        };
        if command.wait_for_init() && !self.is_open() {
            return Reply::status(423, "Locked endpoint");
        }
        let handler = Arc::clone(&commands.handle);
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(command))) {
            Ok(reply) => reply,
            Err(_) => {
                self.output.note("A request handler failed");
                Reply::status(500, "Internal error")
            }
        }
    }

    /// Takes the first request that can run now (`_EndpointQueue.get_ready`).
    fn next(&self, timeout: Duration) -> Option<(Pending, Option<LockKey>, bool)> {
        let deadline = Instant::now() + timeout;
        let mut queue = self.queue.lock().unwrap();
        loop {
            if self.stopping.load(Ordering::SeqCst) {
                return None;
            }
            let now = Instant::now();
            let mut wake_at = deadline;
            let mut seen: HashSet<LockKey> = HashSet::new();
            let mut chosen = None;
            for index in 0..queue.pending.len() {
                let key = self.pending_lock_key(&queue.pending[index]);
                if let Some(ref key) = key
                    && !seen.insert(key.clone())
                {
                    continue;
                }
                let attempt = queue.pending[index].attempt;
                if queue.pending[index].ready_at > now {
                    wake_at = wake_at.min(queue.pending[index].ready_at);
                    continue;
                }
                match &key {
                    None => {
                        chosen = Some((index, None, false));
                        break;
                    }
                    Some(key) if !queue.busy.contains(key) => {
                        queue.busy.insert(key.clone());
                        chosen = Some((index, Some(key.clone()), false));
                        break;
                    }
                    // A long server start must not consume the user's stop. Preserve FIFO
                    // with the matching enable, but never turn this stop into a 423.
                    Some(_) if queue.pending[index].payload.is_transcription_disable() => continue,
                    Some(_) => {
                        let busy_until = *queue.pending[index].busy_until.get_or_insert_with(|| {
                            now + LOCK_BUSY_RETRY_INTERVAL * LOCK_BUSY_MAX_RETRIES.saturating_sub(attempt)
                        });
                        if now >= busy_until {
                            chosen = Some((index, None, true));
                            break;
                        }
                        wake_at = wake_at.min(busy_until);
                    }
                }
            }
            if let Some((index, lock, busy)) = chosen {
                let request = queue.pending.remove(index).expect("the index is in the queue");
                return Some((request, lock, busy));
            }
            let remaining = wake_at.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            queue = self.ready.wait_timeout(queue, remaining).unwrap().0;
        }
    }

    /// Answered, or put back at the head of its line to be tried again (`_EndpointQueue.finish`).
    fn finish(&self, mut request: Pending, lock: Option<LockKey>, retry: bool) {
        let mut queue = self.queue.lock().unwrap();
        if retry {
            request.attempt += 1;
            request.ready_at = Instant::now() + ENDPOINT_LOCKED_RETRY_INTERVAL;
            request.busy_until = None;
            queue.pending.push_front(request);
            // The lock was taken only to find that start-up has not ended. What waits behind it
            // has not waited for a request that runs, so its 20 s start when the lock is next
            // taken (#2056): otherwise a read behind a write that waits for start-up would give
            // up while start-up runs.
            if let Some(lock) = &lock {
                for waiting in queue.pending.iter_mut().skip(1) {
                    if self.pending_lock_key(waiting).as_ref() == Some(lock) {
                        waiting.busy_until = None;
                    }
                }
            }
        }
        if let Some(lock) = lock {
            queue.busy.remove(&lock);
        }
        if !retry {
            queue.unfinished -= 1;
            if queue.unfinished == 0 {
                self.idle.notify_all();
            }
        }
        self.ready.notify_all();
    }

    fn worker(&self) {
        while !self.stopping.load(Ordering::SeqCst) {
            let Some((request, lock, busy)) = self.next(Duration::from_millis(500)) else {
                continue;
            };
            let reply = if busy {
                self.output.note("A request waited too long for its lock; answering 423");
                Reply::status(423, "Locked endpoint (busy)")
            } else {
                match &request.payload {
                    PendingPayload::Wire { endpoint, data } => self.call(endpoint.as_deref(), data),
                    PendingPayload::Command(command) => self.call_command(command),
                }
            };
            if reply.status == 423 && !busy && request.attempt < ENDPOINT_LOCKED_MAX_RETRIES {
                self.finish(request, lock, true);
                continue;
            }
            match &request.payload {
                PendingPayload::Wire { endpoint, data } => {
                    let result = request_error_result(endpoint.as_deref(), data, reply.result, reply.status);
                    self.routes.publish(endpoint.as_deref(), reply.status, data, &result, |value| {
                        self.output.answer_for(reply.status, endpoint.as_deref(), value, &request.reply_to);
                    });
                }
                PendingPayload::Command(command) => {
                    let endpoint = command.endpoint();
                    let result = attach_error_identity(reply.result, reply.status, command.error_identity());
                    if let Some(publish) = self.commands.as_ref().and_then(|c| c.publish.as_ref()) {
                        publish(command, reply.status, &result, &|value| {
                            self.output.answer_for(reply.status, Some(endpoint), value, &request.reply_to);
                        });
                    } else {
                        self.output.answer_for(reply.status, Some(endpoint), &result, &request.reply_to);
                    }
                }
            }
            self.finish(request, lock, false);
        }
    }

    /// Waits until every queued request has been answered, or the time is up.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut queue = self.queue.lock().unwrap();
        while queue.unfinished > 0 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            queue = self.idle.wait_timeout(queue, remaining).unwrap().0;
        }
        true
    }

    /// Stops the threads; requests still queued are not answered.
    pub fn stop(&self, wait: Duration) {
        self.stopping.store(true, Ordering::SeqCst);
        self.ready.notify_all();
        let deadline = Instant::now() + wait;
        let threads: Vec<_> = self.threads.lock().unwrap().drain(..).collect();
        for thread in threads {
            if thread.thread().id() == std::thread::current().id() {
                continue;
            }
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

/// A failed typed message names its row's id, without echoing the request
/// (`_request_error_result`). Several can wait on one lock, so the UI cannot match a failure
/// by its endpoint alone.
fn request_error_result(endpoint: Option<&str>, data: &Value, result: Value, status: u16) -> Value {
    let identity = match endpoint {
        // Only the id: the message itself never goes back out.
        Some("/run/send_message_box") => data.get("id").and_then(Value::as_str).map(|id| json!({ "id": id })),
        _ => None,
    };
    attach_error_identity(result, status, identity)
}

fn attach_error_identity(result: Value, status: u16, identity: Option<Value>) -> Value {
    if !matches!(status, 404 | 423 | 500) {
        return result;
    }
    let Some(identity) = identity else {
        return result;
    };
    let mut payload = match result {
        Value::Object(object) => object,
        other => {
            let mut map = serde_json::Map::new();
            map.insert("message".into(), other);
            map
        }
    };
    payload.insert("data".into(), identity);
    Value::Object(payload)
}
