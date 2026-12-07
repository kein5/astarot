//! The CPUI screens' link to the core: its state, numbered, and its endpoints.
//!
//! The core runs in the app's process ([`astarot_core::Backend`]). A screen needs two things of
//! it, and [`CoreLink`] holds both:
//!
//! - **The state.** The core numbers every change the windows can see (`astarot_core::ui_snapshot`,
//!   #1352). The link keeps the typed slices of the latest change and its generation, and
//!   remembers the generation each slice last changed at. A screen keeps a [`Watch`] and asks it
//!   once a frame which slices changed since it last asked; it reads again only those.
//! - **The endpoints.** [`CoreLink::request`] sends any endpoint with an id of its own, and the
//!   answer line that repeats the id comes back as a [`Reply`]: the result of a 200, or what the
//!   core refused with (the status and its error code). A screen polls for it once a frame
//!   ([`CoreLink::take_reply`]), usually through a [`RequestSlot`].
//!
//! Making a link starts the core and listens to it. It sends nothing by itself: no request goes
//! out until a caller sends one, and listening reads only the settings the core holds.
//!
//! # Nothing goes back
//!
//! - A change older than the one kept is not taken, so the slices only move forward
//!   (as `src-tauri/src/ui_state.rs` takes them).
//! - A [`RequestSlot`] belongs to one control. Sending from it again gives up the request before,
//!   so the answer to an earlier choice never arrives after the answer to a later one. This is the
//!   matching of request ids `RealtimeController` does for its stop and its caption switch, for
//!   any endpoint.
//! - While a control's slot is pending, the screen keeps what the user chose and does not read the
//!   setting again; it shows the reply when it comes. A [`Reply`] carries the generation of its
//!   line, for a screen that compares it with what it read.
//!
//! # Threads and locks
//!
//! The core calls the link on its own threads, one line at a time, while it holds the order of its
//! lines. The link keeps everything under one lock, which it holds for a short time only and never
//! across a call into the core or a wake. A caller may therefore send from any thread, also while
//! it holds a lock of its own that its line handler takes (as `RealtimeController` does for the
//! endpoints that are queued).
//!
//! # A settings page, in a few lines
//!
//! ```no_run
//! use astarot_core::ui_snapshot::Changed;
//! use astarot_ui::core_link::{CoreLink, RequestSlot, Watch, endpoint};
//! use serde_json::json;
//!
//! struct Page {
//!     watch: Watch,
//!     scaling: RequestSlot,
//!     shown: i64,
//!     error: Option<String>,
//! }
//!
//! fn frame(page: &mut Page, link: &CoreLink, chosen: Option<i64>) {
//!     // The user moved the control: send it, and keep showing what they chose.
//!     if let Some(percent) = chosen {
//!         page.shown = percent;
//!         page.scaling.send(link, &endpoint::set_data("ui_scaling"), Some(&json!(percent)));
//!     }
//!     // The answer to the latest choice only.
//!     if let Some(reply) = page.scaling.poll(link) {
//!         match reply.outcome {
//!             Ok(value) => page.shown = value.as_i64().unwrap_or(page.shown),
//!             Err(error) => page.error = Some(error.to_string()),
//!         }
//!     }
//!     // Something else changed the setting: read it again, unless an answer is on its way.
//!     if page.watch.poll(link).touches(Changed::APPEARANCE) && !page.scaling.is_pending() {
//!         page.shown = link.with_slices(|slices| slices.appearance.ui_scaling);
//!     }
//! }
//! ```

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use astarot_core::ui_snapshot::{Changed, Slices, UiChange, UiLine, UiSnapshot};
use astarot_core::{Backend, Options, Sink};
use cpui::Waker;
use serde_json::{Map, Value};

/// What the ids of [`CoreLink::request`] start with. `RealtimeController` names its own requests
/// `cpui-stop-…` and `cpui-overlay-desktop-…`; the link takes neither for one of its own.
pub const REQUEST_ID_PREFIX: &str = "cpui-req-";

/// How an answer line repeats one of the link's ids. Only a line that holds it is parsed.
const REPLY_MARKER: &str = "\"request_id\":\"cpui-req-";

/// Every part of the state a change can name.
const SLICES: [Changed; 6] = [
    Changed::STATUS,
    Changed::APPEARANCE,
    Changed::COMPANION,
    Changed::QUICK_CHAT,
    Changed::WINDOWS,
    Changed::SETTINGS,
];

/// The names of the endpoints, as `docs/spec/ipc-protocol.md` lists them.
pub mod endpoint {
    /// `/get/data/<name>`: reads a setting or a list.
    pub fn get_data(name: &str) -> String {
        format!("/get/data/{name}")
    }

    /// `/set/data/<name>`: writes a setting.
    pub fn set_data(name: &str) -> String {
        format!("/set/data/{name}")
    }

    /// `/set/enable/<name>` or `/set/disable/<name>`: turns a switch on or off.
    pub fn set_enabled(name: &str, enabled: bool) -> String {
        if enabled {
            format!("/set/enable/{name}")
        } else {
            format!("/set/disable/{name}")
        }
    }

    /// `/run/<name>`: an action.
    pub fn run(name: &str) -> String {
        format!("/run/{name}")
    }
}

/// The link's name for one request ([`CoreLink::request`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(u64);

impl RequestId {
    /// The id as the request line carries it and the answer line repeats it.
    fn wire(self) -> String {
        format!("{REQUEST_ID_PREFIX}{}", self.0)
    }

    fn parse(text: &str) -> Option<Self> {
        text.strip_prefix(REQUEST_ID_PREFIX)?.parse().ok().map(Self)
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{REQUEST_ID_PREFIX}{}", self.0)
    }
}

/// Why a request has no result.
#[derive(Clone, Debug, PartialEq)]
pub enum CoreError {
    /// The core answered with a status other than 200.
    Refused {
        status: u16,
        /// `error_code` of the answer, when it has one (`docs/spec/error-codes.md`).
        error_code: Option<String>,
        /// `message` of the answer, when it has one.
        message: Option<String>,
        /// The answer's whole result.
        result: Value,
    },
    /// The run ended before it answered, or had ended when the request was sent.
    RunEnded { exit_code: i32 },
}

impl CoreError {
    fn refused(status: u16, result: Value) -> Self {
        let text = |name: &str| {
            result
                .get(name)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        Self::Refused {
            status,
            error_code: text("error_code"),
            message: text("message"),
            result,
        }
    }

    /// The status the core answered with; `None` when the run ended.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Refused { status, .. } => Some(*status),
            Self::RunEnded { .. } => None,
        }
    }

    /// The error code the core answered with, when it gave one.
    pub fn error_code(&self) -> Option<&str> {
        match self {
            Self::Refused { error_code, .. } => error_code.as_deref(),
            Self::RunEnded { .. } => None,
        }
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused {
                status,
                error_code,
                message,
                result,
            } => match (error_code, message) {
                (Some(code), Some(message)) => write!(f, "{code}: {message}"),
                (Some(code), None) => f.write_str(code),
                (None, Some(message)) => f.write_str(message),
                (None, None) => match result.as_str().filter(|text| !text.is_empty()) {
                    Some(text) => f.write_str(text),
                    None => write!(f, "HTTP {status}"),
                },
            },
            Self::RunEnded { exit_code } => write!(f, "the core ended (exit code {exit_code})"),
        }
    }
}

impl std::error::Error for CoreError {}

/// The answer to one request.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: RequestId,
    pub endpoint: String,
    /// The generation of the answer's line, or the one kept when the run ended.
    pub generation: u64,
    /// The result of a 200, or why there is none.
    pub outcome: Result<Value, CoreError>,
}

/// What a host hears besides the link: each line as the core sent it, and the run's end.
///
/// Both are called on the core's threads while it holds the order of its lines, as the functions
/// of an [`astarot_core::Sink`] are.
#[derive(Clone, Default)]
pub struct Hooks {
    pub line: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub exit: Option<Arc<dyn Fn(i32) + Send + Sync>>,
}

struct State {
    /// The generation of the last change taken.
    generation: u64,
    slices: Slices,
    /// The generation each of [`SLICES`] last changed at.
    changed_at: [u64; SLICES.len()],
    next_request: u64,
    /// The requests not answered yet, with their endpoints.
    pending: HashMap<RequestId, String>,
    /// The answers not taken yet.
    done: HashMap<RequestId, Reply>,
    exit_code: Option<i32>,
    waker: Option<Waker>,
}

impl State {
    /// Keeps `line` when it answers a pending request. Answers whether it did.
    fn answer(&mut self, line: &UiLine, generation: u64) -> bool {
        if self.pending.is_empty() || !line.text.contains(REPLY_MARKER) {
            return false;
        }
        let Ok(Value::Object(mut object)) = serde_json::from_str::<Value>(&line.text) else {
            return false;
        };
        let id = object
            .get("request_id")
            .and_then(Value::as_str)
            .and_then(RequestId::parse);
        let Some(id) = id else { return false };
        let Some(endpoint) = self.pending.remove(&id) else {
            return false;
        };
        let result = object.remove("result").unwrap_or(Value::Null);
        let outcome = if line.status == 200 {
            Ok(result)
        } else {
            Err(CoreError::refused(line.status, result))
        };
        self.done.insert(
            id,
            Reply {
                id,
                endpoint,
                generation,
                outcome,
            },
        );
        true
    }

    fn changed_since(&self, generation: u64) -> Changed {
        let mut changed = Changed::NOTHING;
        for (slice, at) in SLICES.iter().zip(self.changed_at) {
            if at > generation {
                changed |= *slice;
            }
        }
        changed
    }
}

/// What the core's threads and the screens share. It knows nothing of the backend, so the core's
/// sink can hold it.
struct Shared {
    state: Mutex<State>,
}

impl Shared {
    fn new(first_generation: u64) -> Self {
        Self {
            state: Mutex::new(State {
                generation: first_generation,
                slices: Slices::default(),
                changed_at: [first_generation; SLICES.len()],
                next_request: 1,
                pending: HashMap::new(),
                done: HashMap::new(),
                exit_code: None,
                waker: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// One change, as the core's observer hears it: kept when it is newer than the one kept, with
    /// the answer its line carries. Reads nothing back from the core.
    fn observe(&self, change: &UiChange) {
        let waker = {
            let mut state = self.lock();
            if change.generation <= state.generation {
                return;
            }
            // An answer to a read changes no setting. Counting it would wake a screen that reads
            // again on `SETTINGS` with its own answer, for ever.
            let read = change
                .line
                .as_ref()
                .and_then(|line| line.endpoint.as_deref())
                .is_some_and(|endpoint| endpoint.starts_with("/get/"));
            let typed = change.slices.changed_from(&state.slices);
            let heard = change.changed | typed;
            let mut changed = Changed::NOTHING;
            for (index, slice) in SLICES.iter().enumerate() {
                if heard.contains(*slice) && !(read && *slice == Changed::SETTINGS) {
                    state.changed_at[index] = change.generation;
                    changed |= *slice;
                }
            }
            state.generation = change.generation;
            if !typed.is_empty() {
                state.slices = change.slices.clone();
            }
            let answered = change
                .line
                .as_ref()
                .is_some_and(|line| state.answer(line, change.generation));
            if changed.is_empty() && !answered {
                return;
            }
            state.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// The snapshot read once the run has started. A change heard meanwhile is newer and stays.
    fn seed(&self, snapshot: &UiSnapshot) {
        let mut state = self.lock();
        if snapshot.generation < state.generation {
            return;
        }
        state.generation = snapshot.generation;
        state.slices = snapshot.slices.clone();
    }

    /// The run ended: every request still pending is answered with that.
    fn ended(&self, exit_code: i32) {
        let waker = {
            let mut state = self.lock();
            state.exit_code = Some(exit_code);
            let generation = state.generation;
            let pending: Vec<_> = state.pending.drain().collect();
            for (id, endpoint) in pending {
                let outcome = Err(CoreError::RunEnded { exit_code });
                state.done.insert(
                    id,
                    Reply {
                        id,
                        endpoint,
                        generation,
                        outcome,
                    },
                );
            }
            state.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Names a request to `endpoint` and answers whether its line is to be sent: not when the run
    /// has ended, and the request is answered with that already.
    fn begin(&self, endpoint: &str) -> (RequestId, bool) {
        let mut state = self.lock();
        let id = RequestId(state.next_request);
        state.next_request += 1;
        match state.exit_code {
            Some(exit_code) => {
                let generation = state.generation;
                let outcome = Err(CoreError::RunEnded { exit_code });
                state.done.insert(
                    id,
                    Reply {
                        id,
                        endpoint: endpoint.to_owned(),
                        generation,
                        outcome,
                    },
                );
                (id, false)
            }
            None => {
                state.pending.insert(id, endpoint.to_owned());
                (id, true)
            }
        }
    }

    fn wake(&self) {
        let waker = self.lock().waker.clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// One request line that names itself, as the UI writes it (`docs/spec/ipc-protocol.md`).
fn request_line_with_id(endpoint: &str, data: Option<&Value>, request_id: &str) -> String {
    let mut object = Map::new();
    object.insert("endpoint".into(), Value::String(endpoint.to_string()));
    if let Some(data) = data {
        object.insert(
            "data".into(),
            Value::String(astarot_core::protocol::encode_data(data)),
        );
    }
    object.insert("request_id".into(), Value::String(request_id.to_string()));
    Value::Object(object).to_string()
}

/// The link between the CPUI screens and one run of the core. See the [module](self).
pub struct CoreLink {
    backend: Backend,
    shared: Arc<Shared>,
}

impl CoreLink {
    /// Starts the core with `options` and listens to it. `hooks` hear each line and the end as
    /// well. An observer already in `options` keeps hearing the changes, before the link.
    ///
    /// Nothing is sent, and the microphone, the models and the audio routes stay as the core's
    /// own start-up leaves them.
    pub fn start(mut options: Options, hooks: Hooks) -> Arc<Self> {
        let shared = Arc::new(Shared::new(options.first_generation));
        let observed = Arc::clone(&shared);
        let earlier = options.ui_observer.take();
        options.ui_observer = Some(Arc::new(move |change: &UiChange| {
            if let Some(earlier) = &earlier {
                earlier(change);
            }
            observed.observe(change);
        }));
        let ended = Arc::clone(&shared);
        let Hooks { line, exit } = hooks;
        let sink = Sink {
            line: Arc::new(move |raw| {
                if let Some(line) = &line {
                    line(&raw);
                }
            }),
            exit: Arc::new(move |code| {
                ended.ended(code);
                if let Some(exit) = &exit {
                    exit(code);
                }
            }),
        };
        let backend = Backend::start(options, sink);
        // The settings as saved, until the first change says more. Only the typed slices: the
        // reads of every setting are not made here.
        shared.seed(&backend.ui_snapshot(false));
        Arc::new(Self { backend, shared })
    }

    /// The core this link listens to.
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Who is woken when a slice changes, when a request is answered and when the run ends, so the
    /// next frame is drawn and reads them.
    pub fn set_waker(&self, waker: Waker) {
        self.shared.lock().waker = Some(waker);
    }

    /// The generation of the last change taken.
    pub fn generation(&self) -> u64 {
        self.shared.lock().generation
    }

    /// The typed slices now.
    pub fn slices(&self) -> Slices {
        self.shared.lock().slices.clone()
    }

    /// Reads the typed slices now without copying them. `read` must not call the link.
    pub fn with_slices<T>(&self, read: impl FnOnce(&Slices) -> T) -> T {
        read(&self.shared.lock().slices)
    }

    /// Whether the core's start-up has ended and its run has not.
    pub fn is_ready(&self) -> bool {
        self.shared.lock().slices.status.ready
    }

    /// Which slices changed after `generation`. An answer to a read (`/get/…`) is not a change of
    /// [`Changed::SETTINGS`] here: it changes no setting.
    pub fn changed_since(&self, generation: u64) -> Changed {
        self.shared.lock().changed_since(generation)
    }

    /// The exit code of the run once it has ended.
    pub fn exit_code(&self) -> Option<i32> {
        self.shared.lock().exit_code
    }

    /// The core's snapshot, read now; with `settings`, and once the core is ready, every
    /// `/get/data/` read a settings window shows when it opens. It makes those reads on the
    /// calling thread, so it is for opening a screen, not for every frame. Not to be called from
    /// [`Hooks`].
    pub fn snapshot(&self, settings: bool) -> UiSnapshot {
        self.backend.ui_snapshot(settings)
    }

    /// Sends a request whose answer the caller does not wait for here: it reaches [`Hooks::line`]
    /// like every line.
    pub fn send(&self, endpoint: &str, data: Option<&Value>) {
        self.backend.send_request(endpoint, data);
    }

    /// [`CoreLink::send`], with the caller's own name for the request, which the answer repeats.
    /// A name that starts with [`REQUEST_ID_PREFIX`] is the link's to give.
    pub fn send_with_id(&self, endpoint: &str, data: Option<&Value>, request_id: &str) {
        self.backend
            .write_line(&request_line_with_id(endpoint, data, request_id));
    }

    /// Sends a request and keeps its answer for [`CoreLink::take_reply`]. Take the answer or
    /// [`forget`](CoreLink::forget) the request: an answer nobody takes is kept as long as the
    /// link. `/run/feed_watchdog` answers without the id; send it with [`CoreLink::send`].
    pub fn request(&self, endpoint: &str, data: Option<&Value>) -> RequestId {
        let (id, send) = self.shared.begin(endpoint);
        if send {
            // With no lock held: an endpoint that answers at once does so inside this call.
            self.backend
                .write_line(&request_line_with_id(endpoint, data, &id.wire()));
        } else {
            self.shared.wake();
        }
        id
    }

    /// Whether the request has not been answered yet.
    pub fn is_pending(&self, id: RequestId) -> bool {
        self.shared.lock().pending.contains_key(&id)
    }

    /// The answer to the request, once: `None` while it is pending, and after it was taken or
    /// forgotten.
    pub fn take_reply(&self, id: RequestId) -> Option<Reply> {
        self.shared.lock().done.remove(&id)
    }

    /// Gives up the request: its answer is dropped, now or when it comes. The core still carries
    /// the request out.
    pub fn forget(&self, id: RequestId) {
        let mut state = self.shared.lock();
        state.pending.remove(&id);
        state.done.remove(&id);
    }

    /// Stops the run and waits up to `limit` until the core has stopped what it ran and saved the
    /// settings ([`Backend::kill_and_wait`]). Every pending request is answered with
    /// [`CoreError::RunEnded`].
    pub fn shutdown(&self, limit: Duration) -> bool {
        self.backend.kill_and_wait(limit)
    }
}

/// One screen's place in the changes: which slices changed since it last asked.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    seen: Option<u64>,
}

impl Watch {
    pub fn new() -> Self {
        Self::default()
    }

    /// The slices that changed since the last call; every slice the first time, so a screen reads
    /// all it shows once.
    pub fn poll(&mut self, link: &CoreLink) -> Changed {
        self.poll_state(&link.shared.lock())
    }

    fn poll_state(&mut self, state: &State) -> Changed {
        let changed = match self.seen {
            Some(generation) => state.changed_since(generation),
            None => SLICES
                .iter()
                .fold(Changed::NOTHING, |all, slice| all | *slice),
        };
        self.seen = Some(state.generation);
        changed
    }
}

/// One control's requests: only the answer to the latest one is given.
#[derive(Clone, Debug, Default)]
pub struct RequestSlot {
    latest: Option<RequestId>,
}

impl RequestSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends a request and gives up the one sent before, answered or not.
    pub fn send(&mut self, link: &CoreLink, endpoint: &str, data: Option<&Value>) -> RequestId {
        self.cancel(link);
        let id = link.request(endpoint, data);
        self.latest = Some(id);
        id
    }

    /// The answer to the latest request, once.
    pub fn poll(&mut self, link: &CoreLink) -> Option<Reply> {
        let reply = link.take_reply(self.latest?)?;
        self.latest = None;
        Some(reply)
    }

    /// Whether the latest request has not been answered, or its answer not taken.
    pub fn is_pending(&self) -> bool {
        self.latest.is_some()
    }

    /// Gives up the latest request.
    pub fn cancel(&mut self, link: &CoreLink) {
        if let Some(id) = self.latest.take() {
            link.forget(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::protocol::{ReplyTo, response_line_for};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn line(status: u16, endpoint: &str, result: Value, request_id: Option<String>) -> UiLine {
        let to = ReplyTo {
            origin: None,
            request_id,
        };
        UiLine {
            text: response_line_for(status, Some(endpoint), &result, &to),
            status,
            endpoint: Some(endpoint.to_owned()),
            origin: None,
        }
    }

    fn change(
        generation: u64,
        changed: Changed,
        slices: &Slices,
        line: Option<UiLine>,
    ) -> UiChange {
        UiChange {
            generation,
            changed,
            slices: slices.clone(),
            line,
        }
    }

    /// A link's shared half with a waker that counts.
    fn counted(first_generation: u64) -> (Shared, Arc<AtomicUsize>) {
        let shared = Shared::new(first_generation);
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&wakes);
        shared.lock().waker = Some(Waker::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        (shared, wakes)
    }

    #[test]
    fn the_marker_is_how_the_core_repeats_an_id() {
        let id = RequestId(7);
        assert_eq!(id.wire(), "cpui-req-7");
        assert_eq!(id.to_string(), id.wire());
        assert_eq!(RequestId::parse(&id.wire()), Some(id));
        assert_eq!(RequestId::parse("cpui-stop-7"), None);
        assert_eq!(RequestId::parse("cpui-req-x"), None);
        assert_eq!(
            REPLY_MARKER,
            format!("\"request_id\":\"{REQUEST_ID_PREFIX}")
        );
        let answer = line(200, "/get/data/ui_language", json!("en"), Some(id.wire()));
        assert!(answer.text.contains(REPLY_MARKER), "{}", answer.text);
    }

    #[test]
    fn a_request_line_names_itself_and_carries_its_value_as_the_ui_writes_it() {
        let written = request_line_with_id("/set/data/ui_scaling", Some(&json!(120)), "cpui-req-3");
        let astarot_core::protocol::Incoming::Request(request) =
            astarot_core::protocol::parse_line(&written)
        else {
            panic!("not a request: {written}");
        };
        assert_eq!(request.endpoint.as_deref(), Some("/set/data/ui_scaling"));
        assert_eq!(request.data, json!(120));
        assert_eq!(request.reply_to.request_id.as_deref(), Some("cpui-req-3"));
        let bare = request_line_with_id("/run/stop_voice", None, "cpui-stop-1");
        assert_eq!(
            serde_json::from_str::<Value>(&bare).unwrap(),
            json!({ "endpoint": "/run/stop_voice", "request_id": "cpui-stop-1" })
        );
    }

    #[test]
    fn the_endpoints_are_named_as_the_protocol_names_them() {
        assert_eq!(endpoint::get_data("ui_language"), "/get/data/ui_language");
        assert_eq!(endpoint::set_data("ui_language"), "/set/data/ui_language");
        assert_eq!(
            endpoint::set_enabled("translation", true),
            "/set/enable/translation"
        );
        assert_eq!(
            endpoint::set_enabled("translation", false),
            "/set/disable/translation"
        );
        assert_eq!(endpoint::run("stop_voice"), "/run/stop_voice");
    }

    #[test]
    fn a_change_moves_the_generation_names_its_slices_and_wakes() {
        let (shared, wakes) = counted(40);
        let mut watch = Watch::new();
        let all = watch.poll_state(&shared.lock());
        assert!(
            SLICES.iter().all(|slice| all.contains(*slice)),
            "the first poll reads everything"
        );
        assert!(watch.poll_state(&shared.lock()).is_empty());

        let mut slices = Slices::default();
        slices.appearance.language = "ja".into();
        let set = line(200, "/set/data/ui_language", json!("ja"), None);
        shared.observe(&change(
            41,
            Changed::APPEARANCE | Changed::SETTINGS,
            &slices,
            Some(set),
        ));
        assert_eq!(shared.lock().generation, 41);
        assert_eq!(shared.lock().slices.appearance.language, "ja");
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(
            watch.poll_state(&shared.lock()),
            Changed::APPEARANCE | Changed::SETTINGS
        );
        assert!(
            watch.poll_state(&shared.lock()).is_empty(),
            "each change is given once"
        );

        // The core names no slice, but the slices differ from the ones kept: still a change.
        slices.quick_chat.clear_on_send = false;
        shared.observe(&change(42, Changed::NOTHING, &slices, None));
        assert_eq!(watch.poll_state(&shared.lock()), Changed::QUICK_CHAT);
        assert_eq!(
            shared.lock().changed_since(40),
            Changed::APPEARANCE | Changed::SETTINGS | Changed::QUICK_CHAT
        );
        assert_eq!(shared.lock().changed_since(41), Changed::QUICK_CHAT);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_older_change_does_not_take_the_slices_back() {
        let (shared, wakes) = counted(0);
        let mut newer = Slices::default();
        newer.appearance.ui_scaling = 150;
        shared.observe(&change(5, Changed::APPEARANCE, &newer, None));
        let mut older = Slices::default();
        older.appearance.ui_scaling = 80;
        shared.observe(&change(4, Changed::APPEARANCE, &older, None));
        shared.observe(&change(5, Changed::APPEARANCE, &older, None));
        let state = shared.lock();
        assert_eq!(state.generation, 5);
        assert_eq!(state.slices.appearance.ui_scaling, 150);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_snapshot_read_at_the_start_does_not_replace_a_newer_change() {
        let shared = Shared::new(10);
        let mut saved = Slices::default();
        saved.appearance.language = "ja".into();
        shared.seed(&UiSnapshot {
            generation: 10,
            slices: saved.clone(),
            settings: None,
        });
        assert_eq!(
            shared.lock().slices.appearance.language,
            "ja",
            "the settings as saved"
        );

        let mut changed = saved.clone();
        changed.appearance.language = "de".into();
        shared.observe(&change(12, Changed::APPEARANCE, &changed, None));
        shared.seed(&UiSnapshot {
            generation: 11,
            slices: saved,
            settings: None,
        });
        let state = shared.lock();
        assert_eq!(state.generation, 12);
        assert_eq!(state.slices.appearance.language, "de");
    }

    #[test]
    fn an_answer_to_a_read_is_not_a_change_of_the_settings() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let read = line(200, "/get/data/ui_language", json!("en"), None);
        shared.observe(&change(1, Changed::SETTINGS, &slices, Some(read)));
        assert!(shared.lock().changed_since(0).is_empty());
        assert_eq!(
            shared.lock().generation,
            1,
            "the generation moves all the same"
        );
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "nothing to draw again");
        let told = line(200, "/run/selected_mic_device", json!("Mic"), None);
        shared.observe(&change(2, Changed::SETTINGS, &slices, Some(told)));
        assert_eq!(shared.lock().changed_since(0), Changed::SETTINGS);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_answer_goes_to_the_request_it_names_with_its_result_or_its_error() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let (first, sent) = shared.begin("/get/data/ui_language");
        assert!(sent);
        let (second, _) = shared.begin("/set/data/ui_scaling");
        assert_ne!(first, second);

        // The second is answered first, with a refusal; a line of another request passes by.
        let refusal = json!({ "error_code": "VALIDATION_CONFIG_VALUE_INVALID", "message": "Out of range", "data": 999 });
        shared.observe(&change(
            1,
            Changed::NOTHING,
            &slices,
            Some(line(
                400,
                "/set/data/ui_scaling",
                refusal.clone(),
                Some(second.wire()),
            )),
        ));
        shared.observe(&change(
            2,
            Changed::SETTINGS,
            &slices,
            Some(line(
                200,
                "/get/data/ui_language",
                json!("xx"),
                Some("cpui-stop-1".into()),
            )),
        ));
        shared.observe(&change(
            3,
            Changed::SETTINGS,
            &slices,
            Some(line(
                200,
                "/get/data/ui_language",
                json!("en"),
                Some(first.wire()),
            )),
        ));

        let mut state = shared.lock();
        assert!(state.pending.is_empty());
        let refused = state.done.remove(&second).expect("the refusal is kept");
        assert_eq!(refused.endpoint, "/set/data/ui_scaling");
        assert_eq!(refused.generation, 1);
        let error = refused.outcome.unwrap_err();
        assert_eq!(error.status(), Some(400));
        assert_eq!(error.error_code(), Some("VALIDATION_CONFIG_VALUE_INVALID"));
        assert_eq!(
            error.to_string(),
            "VALIDATION_CONFIG_VALUE_INVALID: Out of range"
        );
        assert_eq!(
            error,
            CoreError::Refused {
                status: 400,
                error_code: Some("VALIDATION_CONFIG_VALUE_INVALID".into()),
                message: Some("Out of range".into()),
                result: refusal,
            }
        );
        let read = state.done.remove(&first).expect("the result is kept");
        assert_eq!(
            (read.id, read.generation, read.outcome),
            (first, 3, Ok(json!("en")))
        );
        assert!(state.done.is_empty());
        drop(state);
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            2,
            "one wake for each answer, none for the line passing by"
        );
    }

    #[test]
    fn an_error_without_a_code_says_what_the_core_said() {
        assert_eq!(
            CoreError::refused(404, json!("Invalid endpoint")).to_string(),
            "Invalid endpoint"
        );
        assert_eq!(
            CoreError::refused(409, json!({ "error_code": "tts_disabled" })).to_string(),
            "tts_disabled"
        );
        assert_eq!(
            CoreError::refused(400, json!({ "message": "No" })).to_string(),
            "No"
        );
        assert_eq!(CoreError::refused(500, Value::Null).to_string(), "HTTP 500");
        let ended = CoreError::RunEnded { exit_code: -1 };
        assert_eq!((ended.status(), ended.error_code()), (None, None));
        assert_eq!(ended.to_string(), "the core ended (exit code -1)");
    }

    #[test]
    fn an_answer_to_a_request_given_up_is_dropped() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let (id, _) = shared.begin("/set/data/ui_scaling");
        shared.lock().pending.remove(&id);
        shared.observe(&change(
            1,
            Changed::NOTHING,
            &slices,
            Some(line(
                400,
                "/set/data/ui_scaling",
                json!({}),
                Some(id.wire()),
            )),
        ));
        assert!(shared.lock().done.is_empty());
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_runs_end_answers_what_is_pending_and_what_is_sent_after_it() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        shared.observe(&change(3, Changed::STATUS, &slices, None));
        let (pending, _) = shared.begin("/set/data/ui_scaling");
        shared.ended(-1);
        assert_eq!(wakes.load(Ordering::SeqCst), 2, "the change, then the end");
        let (late, sent) = shared.begin("/get/data/ui_language");
        assert!(!sent, "nothing is written to a run that ended");

        let mut state = shared.lock();
        assert_eq!(state.exit_code, Some(-1));
        assert!(state.pending.is_empty());
        for (id, endpoint) in [
            (pending, "/set/data/ui_scaling"),
            (late, "/get/data/ui_language"),
        ] {
            let reply = state.done.remove(&id).expect("answered with the end");
            assert_eq!(
                reply,
                Reply {
                    id,
                    endpoint: endpoint.into(),
                    generation: 3,
                    outcome: Err(CoreError::RunEnded { exit_code: -1 })
                }
            );
        }
    }
}
