//! Long-lived stdio NDJSON runner for `protocol: 3` resident plugins (ADR-034).
//!
//! Each enabled resident plugin node in the active workflow owns at most one child process,
//! spawned with the same OS lifetime isolation (Windows Job Object / Linux process group +
//! seccomp), stripped environment, discarded stderr, and per-node side-separated working folder
//! as one-shot plugins. Stop All, workflow switching, rewiring save, plugin update/removal,
//! shutdown, and any fault immediately terminate the process group and suppress delayed frames
//! without automatic restarts.

use super::{
    Fault, PluginCapability, Route, STAGE_TIMEOUT,
    text_runner::{Child, Host, LIMIT, spawn_isolated, terminate},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// Maximum time allowed for a resident plugin to emit `{"type":"ready"}` after `init`.
pub(crate) const RESIDENT_INIT_TIMEOUT: Duration = Duration::from_secs(2);
/// Maximum UTF-8 byte length of one active `text.input` message from a resident plugin.
pub(crate) const MAX_INPUT_TEXT_BYTES: usize = 1024;
/// Maximum character count of one active `text.input` message from a resident plugin.
pub(crate) const MAX_INPUT_TEXT_CHARS: usize = 500;
/// Maximum JSON byte length of one event payload emitted by an `event.source` plugin.
pub(crate) const MAX_EVENT_PAYLOAD_BYTES: usize = 4096;
/// Maximum character count of a plugin `notify` or `action_result.notice` string.
pub(crate) const MAX_NOTICE_CHARS: usize = 200;

/// Severity level of a safe plugin notification (`{"type":"notify",...}`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NotifyLevel {
    Info,
    Warning,
    Error,
}

/// Active safe action exposed by a running resident plugin node in the current workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginActionInfo {
    /// Changes when the workflow stops or is applied again, even if node IDs are reused.
    pub generation: u64,
    pub node_id: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub action_id: String,
    pub label: String,
    pub description: String,
    pub vr_menu: bool,
}

/// Failure modes returned when triggering a resident plugin safe action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginActionError {
    /// No active, running resident plugin node owns this action.
    NotActive,
    /// The manifest does not declare this action for the requesting surface.
    UnknownAction,
    /// Action invocations on this node exceeded the per-node rate limit.
    RateLimited,
    /// The resident plugin faulted or timed out (branch stopped until workflow reapplied).
    Fault(Fault),
    /// The plugin returned `ok: false` with an optional sanitized message.
    Failed(Option<String>),
}

/// Asynchronous signal emitted by a live resident plugin process to the core.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResidentSignal {
    Input {
        generation: u64,
        plan: u64,
        node: String,
        text: String,
    },
    Event {
        plan: u64,
        node: String,
        event: String,
        payload: Value,
    },
    Notify {
        plan: u64,
        node: String,
        plugin_id: String,
        level: NotifyLevel,
        message: String,
    },
    Fault {
        plan: u64,
        node: String,
        plugin_id: String,
        fault: Fault,
    },
}

pub(crate) type SignalCallback = Arc<dyn Fn(ResidentSignal) + Send + Sync>;

#[derive(Debug, Clone)]
pub(crate) enum PendingReply {
    Text(String),
    Action { ok: bool, notice: Option<String> },
}

#[derive(Debug)]
struct RateLimiter {
    tokens: f64,
    capacity: f64,
    refill_per_sec: f64,
    last: Instant,
}

impl RateLimiter {
    fn new(capacity: f64, refill_per_sec: f64) -> Self {
        Self {
            tokens: capacity,
            capacity,
            refill_per_sec,
            last: Instant::now(),
        }
    }

    fn allow(&mut self) -> bool {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.refill_per_sec).min(self.capacity);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Running resident child process owned by `Host::state`.
pub(crate) struct ResidentHandle {
    pub(crate) generation: u64,
    pub(crate) route: Route,
    child: Child,
    pub(super) live: Arc<AtomicBool>,
    pub(super) inputs: Option<mpsc::SyncSender<Box<dyn FnOnce() + Send>>>,
    writer: mpsc::SyncSender<(Instant, Vec<u8>)>,
    pending: Arc<Mutex<BTreeMap<u64, mpsc::Sender<Result<PendingReply, Fault>>>>>,
    next_id: Arc<AtomicU64>,
    action_limiter: Arc<Mutex<RateLimiter>>,
}

impl ResidentHandle {
    #[cfg(test)]
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Immediately terminates the child process group / Job Object, closes stdin, and fails every
    /// in-flight request with `fault`.
    pub(crate) fn kill_with_fault(&mut self, fault: Fault) {
        self.live.store(false, Ordering::Release);
        terminate(&mut self.child);
        if let Ok(mut pending) = self.pending.lock() {
            for (_, tx) in std::mem::take(&mut *pending) {
                let _ = tx.send(Err(fault));
            }
        }
    }

    pub(crate) fn write_handle(&self) -> ResidentClient {
        ResidentClient {
            writer: self.writer.clone(),
            pending: Arc::clone(&self.pending),
            next_id: Arc::clone(&self.next_id),
            action_limiter: Arc::clone(&self.action_limiter),
        }
    }
}

/// Lock-free handle cloned out of `Host::state` before doing pipe I/O or waiting for replies.
#[derive(Clone)]
pub(crate) struct ResidentClient {
    writer: mpsc::SyncSender<(Instant, Vec<u8>)>,
    pending: Arc<Mutex<BTreeMap<u64, mpsc::Sender<Result<PendingReply, Fault>>>>>,
    next_id: Arc<AtomicU64>,
    action_limiter: Arc<Mutex<RateLimiter>>,
}

impl ResidentClient {
    fn write_frame(&self, bytes: Vec<u8>, deadline: Instant) -> Result<(), Fault> {
        if bytes.len() > LIMIT {
            return Err(Fault::Size);
        }
        self.writer.try_send((deadline, bytes)).map_err(|err| match err {
            mpsc::TrySendError::Full(_) => Fault::Busy,
            mpsc::TrySendError::Disconnected(_) => Fault::Stopped,
        })
    }

    fn send_request(
        &self,
        frame_bytes: Vec<u8>,
        id: u64,
        deadline: Instant,
    ) -> Result<PendingReply, Fault> {
        let (tx, rx) = mpsc::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            pending.insert(id, tx);
        }
        if let Err(err) = self.write_frame(frame_bytes, deadline) {
            self.pending.lock().unwrap().remove(&id);
            return Err(err);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            self.pending.lock().unwrap().remove(&id);
            return Err(Fault::Timeout);
        }
        match rx.recv_timeout(remaining) {
            Ok(res) => res,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending.lock().unwrap().remove(&id);
                Err(Fault::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.pending.lock().unwrap().remove(&id);
                Err(Fault::Exit)
            }
        }
    }

    pub(crate) fn request_text(&self, text: &str, deadline: Instant) -> Result<String, Fault> {
        if text.len() > LIMIT {
            return Err(Fault::Size);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut bytes = serde_json::to_vec(&HostTextFrame {
            kind: "text",
            id,
            text,
        })
        .map_err(|_| Fault::Output)?;
        bytes.push(b'\n');
        match self.send_request(bytes, id, deadline)? {
            PendingReply::Text(out) => Ok(out),
            PendingReply::Action { .. } => Err(Fault::Output),
        }
    }

    pub(crate) fn request_action(
        &self,
        action: &str,
        timeout: Duration,
    ) -> Result<(bool, Option<String>), PluginActionError> {
        if !self.action_limiter.lock().unwrap().allow() {
            return Err(PluginActionError::RateLimited);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut bytes = serde_json::to_vec(&HostActionFrame {
            kind: "action",
            id,
            action,
        })
        .map_err(|_| PluginActionError::Fault(Fault::Output))?;
        bytes.push(b'\n');
        let deadline = Instant::now() + timeout;
        match self.send_request(bytes, id, deadline) {
            Ok(PendingReply::Action { ok, notice }) => Ok((ok, notice)),
            Ok(PendingReply::Text(_)) => Err(PluginActionError::Fault(Fault::Output)),
            Err(fault) => Err(PluginActionError::Fault(fault)),
        }
    }

    pub(crate) fn send_event(
        &self,
        event: &str,
        source: &str,
        from_node: Option<&str>,
        payload: &Value,
    ) -> Result<(), Fault> {
        let mut bytes = serde_json::to_vec(&HostEventFrame {
            kind: "event",
            event,
            source,
            node: from_node,
            payload,
        })
        .map_err(|_| Fault::Output)?;
        bytes.push(b'\n');
        self.write_frame(bytes, Instant::now() + STAGE_TIMEOUT)
    }
}

#[derive(Serialize)]
struct HostInitFrame<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    protocol: u32,
    node: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a BTreeMap<String, Value>>,
}

#[derive(Serialize)]
struct HostTextFrame<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    id: u64,
    text: &'a str,
}

#[derive(Serialize)]
struct HostActionFrame<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    id: u64,
    action: &'a str,
}

#[derive(Serialize)]
struct HostEventFrame<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    event: &'a str,
    source: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    node: Option<&'a str>,
    payload: &'a Value,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum PluginFrame {
    Ready {},
    Result {
        id: u64,
        #[serde(default)]
        text: Option<String>,
    },
    ActionResult {
        id: u64,
        #[serde(default = "default_true")]
        ok: bool,
        #[serde(default)]
        notice: Option<String>,
    },
    Input {
        text: String,
    },
    Event {
        event: String,
        #[serde(default = "default_empty_object")]
        payload: Value,
    },
    Notify {
        #[serde(default = "default_info_level")]
        level: NotifyLevel,
        message: String,
    },
}

fn default_true() -> bool {
    true
}

fn default_empty_object() -> Value {
    Value::Object(serde_json::Map::new())
}

fn default_info_level() -> NotifyLevel {
    NotifyLevel::Info
}

fn valid_event_token(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Strips control characters and validates length for untrusted plugin text.
pub(crate) fn sanitize_input_text(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_INPUT_TEXT_BYTES
        || trimmed.chars().count() > MAX_INPUT_TEXT_CHARS
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Strips control characters and truncates plugin notice text to [`MAX_NOTICE_CHARS`].
pub(crate) fn sanitize_notice(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NOTICE_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Reads a single `\n`-terminated line up to [`LIMIT`] bytes without unbounded allocation.
/// Returns `Ok(None)` on clean EOF, `Err(Fault::Size)` if a line exceeds [`LIMIT`].
fn read_bounded_line(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>, Fault> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf().map_err(|_| Fault::Exit)?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            return Ok(Some(buf));
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if buf.len() + pos + 1 > LIMIT {
                return Err(Fault::Size);
            }
            buf.extend_from_slice(&available[..pos]);
            reader.consume(pos + 1);
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
            return Ok(Some(buf));
        }
        if buf.len() + available.len() > LIMIT {
            return Err(Fault::Size);
        }
        buf.extend_from_slice(available);
        let len = available.len();
        reader.consume(len);
    }
}

impl Host {
    /// Registers the signal sink invoked when resident plugins emit inputs, events, notices,
    /// or asynchronous faults.
    pub(crate) fn set_resident_callback(&self, cb: Option<SignalCallback>) {
        self.set_resident_callback_inner(cb);
    }

    /// Starts all enabled resident plugin nodes for an applied workflow. Failures on individual
    /// nodes latch a fault on that node without affecting sibling nodes.
    pub(crate) fn start_resident_workflow(
        &self,
        root: &Path,
        plan: u64,
        routes: Vec<Route>,
        log: Arc<crate::log::Log>,
    ) {
        for route in routes {
            if !route.is_resident() {
                continue;
            }
            let _ = self.ensure_resident(root, plan, &route, &log);
        }
    }

    /// Ensures the resident child for `(plan, route.node())` is running and ready, returning a
    /// lock-free [`ResidentClient`] for sending frames. Never restarts a faulted node.
    pub(crate) fn ensure_resident(
        &self,
        root: &Path,
        plan: u64,
        route: &Route,
        log: &Arc<crate::log::Log>,
    ) -> Result<ResidentClient, Fault> {
        let key = (plan, route.node().to_owned());
        let expected_gen = {
            let s = self.lock_state();
            if s.stopped || s.closing || s.retired.contains(&route.entry().installation) {
                return Err(Fault::Stopped);
            }
            if let Some(&fault) = s.failures.get(&key) {
                return Err(fault);
            }
            if let Some(handle) = s.residents.get(&key)
                && handle.generation == s.generation
            {
                return Ok(handle.write_handle());
            }
            s.generation
        };

        let declared_node = route.declared_node().ok_or(Fault::Permission)?;
        let mut init_bytes = serde_json::to_vec(&HostInitFrame {
            kind: "init",
            protocol: route.entry().manifest.protocol,
            node: declared_node,
            params: route.params(),
        })
        .map_err(|_| Fault::Output)?;
        init_bytes.push(b'\n');
        if init_bytes.len() > LIMIT {
            return Err(Fault::Size);
        }

        let (mut child, mut stdin, stdout) = {
            let s = self.lock_state();
            if s.generation != expected_gen
                || s.stopped
                || s.closing
                || s.retired.contains(&route.entry().installation)
            {
                return Err(Fault::Stopped);
            }
            if let Some(&fault) = s.failures.get(&key) {
                return Err(fault);
            }
            if let Some(handle) = s.residents.get(&key)
                && handle.generation == expected_gen
            {
                return Ok(handle.write_handle());
            }
            spawn_isolated(root, plan, route)?
        };

        // Send init frame and wait for `{"type":"ready"}` within RESIDENT_INIT_TIMEOUT.
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), Fault>>();
        let (writer, frames) = mpsc::sync_channel::<(Instant, Vec<u8>)>(32);
        let (watch, deadlines) = mpsc::sync_channel::<(Instant, mpsc::Receiver<()>)>(0);
        let inputs = if route.is_input() {
            let (tx, rx) = mpsc::sync_channel::<Box<dyn FnOnce() + Send>>(10);
            if thread::Builder::new().name("plugin-input".into()).spawn(move || {
                for deliver in rx { deliver(); }
            }).is_err() {
                terminate(&mut child);
                return Err(Fault::Exit);
            }
            Some(tx)
        } else {
            None
        };
        let pending = Arc::new(Mutex::new(BTreeMap::new()));
        let next_id = Arc::new(AtomicU64::new(1));
        let action_limiter = Arc::new(Mutex::new(RateLimiter::new(4.0, 2.0)));

        let handle = ResidentHandle {
            generation: expected_gen,
            route: route.clone(),
            child,
            writer,
            live: Arc::new(AtomicBool::new(true)),
            inputs,
            pending: Arc::clone(&pending),
            next_id: Arc::clone(&next_id),
            action_limiter: Arc::clone(&action_limiter),
        };
        let client = handle.write_handle();

        // Queue init before exposing the client to concurrent event senders.
        if client.write_frame(init_bytes, Instant::now() + RESIDENT_INIT_TIMEOUT).is_err() {
            let mut doomed = handle;
            doomed.kill_with_fault(Fault::Exit);
            return Err(Fault::Exit);
        }
        {
            let mut s = self.lock_state();
            if s.generation != expected_gen
                || s.stopped
                || s.closing
                || s.retired.contains(&route.entry().installation)
                || s.failures.contains_key(&key)
            {
                let mut doomed = handle;
                doomed.kill_with_fault(Fault::Stopped);
                return Err(s.failures.get(&key).copied().unwrap_or(Fault::Stopped));
            }
            if let Some(existing) = s.residents.get(&key)
                && existing.generation == expected_gen
            {
                let existing_client = existing.write_handle();
                let mut doomed = handle;
                doomed.kill_with_fault(Fault::Stopped);
                return Ok(existing_client);
            }
            s.residents.insert(key.clone(), handle);
        }

        // Only the writer owns stdin. A blocked write cannot hold a lock needed by Stop.
        // Monitor each frame from enqueue time, including time spent behind other frames.
        let host = self.clone();
        let node = route.node().to_owned();
        let plugin_id = route.entry().manifest.id.clone();
        let writer_log = Arc::clone(log);
        let monitor = thread::Builder::new().name("plugin-write-deadline".into()).spawn(move || {
            for (deadline, done) in deadlines {
                let fault = match done.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(()) => continue,
                    Err(mpsc::RecvTimeoutError::Timeout) => Fault::Timeout,
                    Err(mpsc::RecvTimeoutError::Disconnected) => Fault::Exit,
                };
                host.latch_resident_fault(expected_gen, plan, &node, &plugin_id, fault, &writer_log);
                break;
            }
        });
        let write = thread::Builder::new().name("plugin-writer".into()).spawn(move || {
            for (deadline, bytes) in frames {
                let (done, completion) = mpsc::channel();
                if watch.send((deadline, completion)).is_err()
                    || Instant::now() >= deadline
                    || stdin.write_all(&bytes).and_then(|()| stdin.flush()).is_err()
                    || done.send(()).is_err()
                {
                    break;
                }
            }
        });
        if monitor.is_err() || write.is_err() {
            self.latch_resident_fault(expected_gen, plan, route.node(), &route.entry().manifest.id, Fault::Exit, log);
            return Err(Fault::Exit);
        }

        // Spawn reader thread for NDJSON frames from this resident process.
        let reader_host = self.clone();
        let reader_route = route.clone();
        let reader_log = Arc::clone(log);
        let reader_pending = Arc::clone(&pending);
        let spawn_reader = thread::Builder::new()
            .name(format!("plugin-resident-{}", route.node()))
            .spawn(move || {
                resident_reader_loop(
                    reader_host,
                    expected_gen,
                    plan,
                    reader_route,
                    stdout,
                    reader_pending,
                    ready_tx,
                    reader_log,
                );
            });
        if spawn_reader.is_err() {
            self.latch_resident_fault(
                expected_gen,
                plan,
                route.node(),
                &route.entry().manifest.id,
                Fault::Exit,
                log,
            );
            return Err(Fault::Exit);
        }

        match ready_rx.recv_timeout(RESIDENT_INIT_TIMEOUT) {
            Ok(Ok(())) => Ok(client),
            Ok(Err(fault)) => {
                self.latch_resident_fault(
                    expected_gen,
                    plan,
                    route.node(),
                    &route.entry().manifest.id,
                    fault,
                    log,
                );
                Err(fault)
            }
            Err(_) => {
                self.latch_resident_fault(
                    expected_gen,
                    plan,
                    route.node(),
                    &route.entry().manifest.id,
                    Fault::Timeout,
                    log,
                );
                Err(Fault::Timeout)
            }
        }
    }

    /// Sends a workflow or core event to a running `event.sink` resident plugin node.
    pub(crate) fn send_resident_event(
        &self,
        plan: u64,
        node_id: &str,
        event: &str,
        source: &str,
        from_node: Option<&str>,
        payload: &Value,
    ) -> Result<(), Fault> {
        let client = {
            let s = self.lock_state();
            if s.stopped || s.closing {
                return Err(Fault::Stopped);
            }
            let key = (plan, node_id.to_owned());
            if let Some(&fault) = s.failures.get(&key) {
                return Err(fault);
            }
            let Some(handle) = s.residents.get(&key) else {
                return Err(Fault::Stopped);
            };
            if handle.generation != s.generation || !handle.route.is_event_sink() {
                return Err(Fault::Stopped);
            }
            handle.write_handle()
        };
        client.send_event(event, source, from_node, payload)
    }

    /// Returns every declared safe action of currently running, non-faulted resident plugin nodes
    /// in `plan`.
    pub(crate) fn active_actions(&self, plan: u64) -> Vec<PluginActionInfo> {
        let s = self.lock_state();
        if s.stopped || s.closing {
            return Vec::new();
        }
        let mut out = Vec::new();
        for ((p, node_id), handle) in &s.residents {
            if *p != plan || handle.generation != s.generation {
                continue;
            }
            if s.failures.contains_key(&(*p, node_id.clone())) {
                continue;
            }
            let manifest = &handle.route.entry().manifest;
            if !manifest.has_capability(PluginCapability::Actions) {
                continue;
            }
            let plugin_name = handle
                .route
                .declared_node()
                .and_then(|nid| manifest.declared_node(nid))
                .map(|d| d.name.clone())
                .unwrap_or_else(|| manifest.id.clone());
            for action in &manifest.actions {
                out.push(PluginActionInfo {
                    generation: handle.generation,
                    node_id: node_id.clone(),
                    plugin_id: manifest.id.clone(),
                    plugin_name: plugin_name.clone(),
                    action_id: action.id.clone(),
                    label: action.label.clone(),
                    description: action.description.clone(),
                    vr_menu: action.vr_menu,
                });
            }
        }
        out
    }

    /// Triggers one declared safe action on a running resident plugin node within [`STAGE_TIMEOUT`].
    pub(crate) fn trigger_action(
        &self,
        root: &Path,
        plan: u64,
        node_id: &str,
        action_id: &str,
        vr_generation: Option<u64>,
        log: &Arc<crate::log::Log>,
    ) -> Result<Option<String>, PluginActionError> {
        let (expected_gen, route, client) = {
            let s = self.lock_state();
            if s.stopped || s.closing {
                return Err(PluginActionError::NotActive);
            }
            let key = (plan, node_id.to_owned());
            if let Some(&fault) = s.failures.get(&key) {
                return Err(PluginActionError::Fault(fault));
            }
            let Some(handle) = s.residents.get(&key) else {
                return Err(PluginActionError::NotActive);
            };
            // A VR press can reach the worker after a workflow switch. Check the snapshot
            // and the current declaration under the same lock that selects the child.
            if handle.generation != s.generation
                || vr_generation.is_some_and(|generation| generation != handle.generation)
            {
                return Err(PluginActionError::NotActive);
            }
            let manifest = &handle.route.entry().manifest;
            let action = manifest
                .declared_action(action_id)
                .ok_or(PluginActionError::UnknownAction)?;
            if !manifest.has_capability(PluginCapability::Actions)
                || (vr_generation.is_some() && !action.vr_menu)
            {
                return Err(PluginActionError::UnknownAction);
            }
            (s.generation, handle.route.clone(), handle.write_handle())
        };

        // Re-verify local permission before invoking the action.
        if route.entry().permitted(root).is_err() {
            self.latch_resident_fault(
                expected_gen,
                plan,
                node_id,
                &route.entry().manifest.id,
                Fault::Permission,
                log,
            );
            return Err(PluginActionError::Fault(Fault::Permission));
        }

        match client.request_action(action_id, STAGE_TIMEOUT) {
            Ok((true, notice)) => Ok(notice),
            Ok((false, notice)) => Err(PluginActionError::Failed(notice)),
            Err(PluginActionError::Fault(fault)) => {
                if fault != Fault::Stopped {
                    self.latch_resident_fault(
                        expected_gen,
                        plan,
                        node_id,
                        &route.entry().manifest.id,
                        fault,
                        log,
                    );
                }
                Err(PluginActionError::Fault(fault))
            }
            Err(other) => Err(other),
        }
    }

    #[cfg(test)]
    pub(crate) fn resident_pids(&self) -> Vec<u32> {
        self.lock_state()
            .residents
            .values()
            .map(ResidentHandle::pid)
            .collect()
    }
}

#[allow(clippy::too_many_arguments)]
fn resident_reader_loop(
    host: Host,
    generation: u64,
    plan: u64,
    route: Route,
    stdout: std::process::ChildStdout,
    pending: Arc<Mutex<BTreeMap<u64, mpsc::Sender<Result<PendingReply, Fault>>>>>,
    ready_tx: mpsc::Sender<Result<(), Fault>>,
    log: Arc<crate::log::Log>,
) {
    let mut reader = BufReader::new(stdout);
    let mut ready = false;
    let mut ready_tx = Some(ready_tx);
    let mut input_limiter = RateLimiter::new(10.0, 5.0);
    let mut event_limiter = RateLimiter::new(20.0, 10.0);
    let mut notify_limiter = RateLimiter::new(4.0, 1.0);
    let manifest = &route.entry().manifest;
    let node_id = route.node().to_owned();
    let plugin_id = manifest.id.clone();

    let fail = |fault: Fault, ready_tx: &mut Option<mpsc::Sender<Result<(), Fault>>>| {
        if let Some(tx) = ready_tx.take() {
            let _ = tx.send(Err(fault));
        }
        host.latch_resident_fault(generation, plan, &node_id, &plugin_id, fault, &log);
    };

    loop {
        let line = match read_bounded_line(&mut reader) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                if host.is_resident_live(generation, plan, &node_id, &route.entry().installation) {
                    fail(Fault::Exit, &mut ready_tx);
                }
                break;
            }
            Err(fault) => {
                if host.is_resident_live(generation, plan, &node_id, &route.entry().installation) {
                    fail(fault, &mut ready_tx);
                }
                break;
            }
        };
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        // Require a JSON object frame.
        if line.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            fail(Fault::Output, &mut ready_tx);
            break;
        }
        let frame: PluginFrame = match serde_json::from_slice(&line) {
            Ok(f) => f,
            Err(_) => {
                fail(Fault::Output, &mut ready_tx);
                break;
            }
        };

        if !ready {
            match frame {
                PluginFrame::Ready {} => {
                    ready = true;
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(Ok(()));
                    }
                    continue;
                }
                _ => {
                    fail(Fault::Output, &mut ready_tx);
                    break;
                }
            }
        }

        if !host.is_resident_live(generation, plan, &node_id, &route.entry().installation) {
            break;
        }

        match frame {
            PluginFrame::Ready {} => {
                fail(Fault::Output, &mut ready_tx);
                break;
            }
            PluginFrame::Result { id, text } => {
                let tx = pending.lock().unwrap().remove(&id);
                if let Some(tx) = tx {
                    let reply = if route.is_sink() {
                        Ok(PendingReply::Text(String::new()))
                    } else if let Some(text) = text {
                        Ok(PendingReply::Text(text))
                    } else {
                        Err(Fault::Output)
                    };
                    let _ = tx.send(reply);
                }
            }
            PluginFrame::ActionResult { id, ok, notice } => {
                let tx = pending.lock().unwrap().remove(&id);
                if let Some(tx) = tx {
                    let clean = notice.as_deref().and_then(sanitize_notice);
                    let _ = tx.send(Ok(PendingReply::Action { ok, notice: clean }));
                }
            }
            PluginFrame::Input { text } => {
                // Enforce capability & node role strictly: undeclared input emission faults the node.
                if !route.is_input() || !manifest.has_capability(PluginCapability::Input) {
                    fail(Fault::Output, &mut ready_tx);
                    break;
                }
                if !input_limiter.allow() {
                    continue;
                }
                let Some(clean) = sanitize_input_text(&text) else {
                    continue;
                };
                host.emit_resident_signal(
                    generation,
                    plan,
                    &node_id,
                    &route.entry().installation,
                    ResidentSignal::Input {
                        generation,
                        plan,
                        node: node_id.clone(),
                        text: clean,
                    },
                );
            }
            PluginFrame::Event { event, payload } => {
                if !route.is_event_source() || !manifest.has_capability(PluginCapability::Event) {
                    fail(Fault::Output, &mut ready_tx);
                    break;
                }
                if !valid_event_token(&event) {
                    fail(Fault::Output, &mut ready_tx);
                    break;
                }
                if serde_json::to_vec(&payload).is_ok_and(|b| b.len() > MAX_EVENT_PAYLOAD_BYTES) {
                    fail(Fault::Size, &mut ready_tx);
                    break;
                }
                if !event_limiter.allow() {
                    continue;
                }
                host.emit_resident_signal(
                    generation,
                    plan,
                    &node_id,
                    &route.entry().installation,
                    ResidentSignal::Event {
                        plan,
                        node: node_id.clone(),
                        event,
                        payload,
                    },
                );
            }
            PluginFrame::Notify { level, message } => {
                if !notify_limiter.allow() {
                    continue;
                }
                let Some(clean) = sanitize_notice(&message) else {
                    continue;
                };
                host.emit_resident_signal(
                    generation,
                    plan,
                    &node_id,
                    &route.entry().installation,
                    ResidentSignal::Notify {
                        plan,
                        node: node_id.clone(),
                        plugin_id: plugin_id.clone(),
                        level,
                        message: clean,
                    },
                );
            }
        }
    }
}
