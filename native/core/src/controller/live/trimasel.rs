//! OS-native local IPC input receiver for TRIMASEL confirmed text (ADR-044).
//!
//! Reverses the abolished ADR-041 output direction: ASTAROT hosts the local IPC receiver
//! only while an applied workflow contains an enabled `core.trimasel_input` node, and
//! TRIMASEL connects as a same-user sender to submit confirmed Japanese text.
//!
//! Protocol 2 (LF-terminated UTF-8 JSON; limits exclude LF):
//! 1. Receiver (ASTAROT) speaks first (<= 1,024 bytes):
//!    - Linux: `{"protocol":2,"ready":true}`
//!    - Windows: `{"protocol":2,"ready":true,"nonce":"<32 lowercase hex chars>"}`
//! 2. Sender (TRIMASEL) sends `{"kind":"input","text":"..."}` (<= 256 KiB including escaping).
//! 3. Receiver validates, enqueues for FIFO workflow delivery, replies `{"ok":true}` or
//!    `{"ok":false,"reason":"..."}` (<= 1,024 bytes), and closes the connection.

use super::{
    ConnectionGuard, FrameError, PlatformStream, platform, read_ndjson_line, write_ndjson_line,
};
#[cfg(windows)]
use super::{constant_time_eq, random_hex};
use serde::Deserialize;
use std::{
    io::{self, BufReader, Read, Write},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Wire protocol version for TRIMASEL -> ASTAROT input (distinct from abolished ADR-041 Protocol 1).
pub const PROTOCOL_VERSION: u32 = 2;

/// Total deadline per connection exchange, including partial frames.
const EXCHANGE_LIMIT: Duration = Duration::from_secs(1);

/// Maximum incoming submit frame size in bytes (excluding trailing LF).
const MAX_INPUT_BYTES: usize = 256 * 1024;

/// Maximum concurrent client connections accepted by the TRIMASEL input receiver.
const MAX_CONCURRENT_CONNECTIONS: usize = 8;

/// Maximum buffered lines waiting for sequential delivery into the active workflow.
const MAX_QUEUED_MESSAGES: usize = 32;

/// Relative Linux socket path under `$XDG_RUNTIME_DIR`.
#[cfg(target_os = "linux")]
pub const LINUX_SOCKET_REL_PATH: &str = "astarot/trimasel-input.sock";

/// Nonce folder and filename under `%LOCALAPPDATA%` on Windows.
#[cfg(windows)]
pub const WINDOWS_NONCE_DIR: &str = "ASTAROT";
#[cfg(windows)]
pub const WINDOWS_NONCE_FILE: &str = "trimasel-input.nonce";

// Limit the whole exchange, including a peer that trickles partial frames, while waking
// promptly if the receiver stops so Windows pipe handles close before any immediate rebind.
struct Channel(platform::Stream, Instant, Arc<AtomicBool>);

impl Channel {
    fn remaining(&self) -> io::Result<Duration> {
        if self.2.load(Ordering::Acquire) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        self.1
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or(io::ErrorKind::TimedOut.into())
    }
}

impl Read for Channel {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let rem = self.remaining()?;
            let slice = rem.min(Duration::from_millis(100));
            self.0.set_read_timeout(Some(slice))?;
            match self.0.read(buf) {
                Err(err)
                    if matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
                        && Instant::now() < self.1
                        && !self.2.load(Ordering::Acquire) =>
                {
                    continue;
                }
                other => return other,
            }
        }
    }
}

impl Write for Channel {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(Some(self.remaining()?))?;
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        // Both transports write directly. Never wait on Windows FlushFileBuffers.
        Ok(())
    }
}

/// Tracks in-flight connection worker threads so [`TrimaselInputServer::stop`] waits until
/// every peer stream (including Windows named pipe handles) is dropped before returning.
struct ConnDrain {
    active: Mutex<usize>,
    done: Condvar,
}

impl ConnDrain {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            active: Mutex::new(0),
            done: Condvar::new(),
        })
    }

    fn enter(self: &Arc<Self>) -> ConnDrainGuard {
        let mut count = self.active.lock().unwrap();
        *count += 1;
        ConnDrainGuard(Arc::clone(self))
    }

    fn wait_empty(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut count = self.active.lock().unwrap();
        while *count > 0 {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if rem.is_zero() {
                break;
            }
            let (next, res) = self.done.wait_timeout(count, rem).unwrap();
            count = next;
            if res.timed_out() {
                break;
            }
        }
    }
}

struct ConnDrainGuard(Arc<ConnDrain>);

impl Drop for ConnDrainGuard {
    fn drop(&mut self) {
        let mut count = self.0.active.lock().unwrap();
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.0.done.notify_all();
        }
    }
}

#[derive(Deserialize)]
struct InputFrame {
    kind: String,
    text: String,
}

/// Delivery scope stamped onto each accepted TRIMASEL input at enqueue time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeliveryScope {
    pub epoch: u64,
    pub project_id: u64,
}

struct QueuedInput {
    text: String,
    scope: DeliveryScope,
}

/// Callback invoked sequentially on the receiver's delivery worker for each accepted line.
pub type InputHandler = Arc<dyn Fn(String, DeliveryScope) + Send + Sync>;

/// Running local OS-native IPC receiver accepting confirmed text from TRIMASEL (ADR-044).
pub struct TrimaselInputServer {
    endpoint: String,
    nonce_cleanup: Option<(PathBuf, String)>,
    stopped: Arc<AtomicBool>,
    conn_drain: Arc<ConnDrain>,
    sender: Mutex<Option<SyncSender<QueuedInput>>>,
    accept_thread: Mutex<Option<JoinHandle<()>>>,
    delivery_thread: Mutex<Option<JoinHandle<()>>>,
}

impl TrimaselInputServer {
    /// Binds the platform-standard TRIMASEL input endpoint and starts accepting connections.
    pub fn start_default(scope: DeliveryScope, on_text: InputHandler) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            let root = std::env::var_os("XDG_RUNTIME_DIR").ok_or(io::ErrorKind::NotFound)?;
            let root = PathBuf::from(root);
            if !root.is_absolute() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Self::start_at_path(&root.join(LINUX_SOCKET_REL_PATH), scope, on_text)
        }
        #[cfg(windows)]
        {
            use std::path::{Component, Prefix};
            let root =
                PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?);
            if !root.is_absolute()
                || !matches!(root.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
            {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let nonce_dir = root.join(WINDOWS_NONCE_DIR);
            std::fs::create_dir_all(&nonce_dir)?;
            platform::protect_directory(&nonce_dir)?;
            let pipe = format!(
                r"\\.\pipe\astarot-trimasel-input-{}",
                platform::current_user_sid_string()?
            );
            let listener = platform::Listener::bind_named(pipe)?;
            let nonce = random_hex(16)?;
            if let Err(err) =
                platform::write_private_atomic(&nonce_dir, WINDOWS_NONCE_FILE, nonce.as_bytes())
            {
                listener.cleanup();
                return Err(err);
            }
            let nonce_path = nonce_dir.join(WINDOWS_NONCE_FILE);
            Self::start_with_listener(listener, Some((nonce_path, nonce)), scope, on_text)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (scope, on_text);
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    /// Binds an explicit Unix domain socket path (used by Linux runtime and hermetic tests).
    #[cfg(unix)]
    pub fn start_at_path(
        socket_path: &std::path::Path,
        scope: DeliveryScope,
        on_text: InputHandler,
    ) -> io::Result<Self> {
        let listener = platform::Listener::bind_path(socket_path)?;
        Self::start_with_listener(listener, None, scope, on_text)
    }

    fn start_with_listener(
        listener: platform::Listener,
        nonce_cleanup: Option<(PathBuf, String)>,
        scope: DeliveryScope,
        on_text: InputHandler,
    ) -> io::Result<Self> {
        let endpoint = listener.endpoint().to_owned();
        let stopped = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel::<QueuedInput>(MAX_QUEUED_MESSAGES);

        let stopped_delivery = Arc::clone(&stopped);
        let delivery_thread = thread::Builder::new()
            .name("astarot-trimasel-delivery".into())
            .spawn(move || {
                while let Ok(item) = rx.recv() {
                    if stopped_delivery.load(Ordering::Acquire) {
                        break;
                    }
                    on_text(item.text, item.scope);
                }
            })?;

        let stopped_accept = Arc::clone(&stopped);
        let active_connections = Arc::new(AtomicUsize::new(0));
        let conn_drain = ConnDrain::new();
        let conn_drain_accept = Arc::clone(&conn_drain);
        let nonce_bg = nonce_cleanup.as_ref().map(|(_, n)| n.clone());
        let tx_accept = tx.clone();
        let accept_thread = thread::Builder::new()
            .name("astarot-trimasel-ipc".into())
            .spawn(move || {
                accept_loop(
                    listener,
                    nonce_bg,
                    scope,
                    tx_accept,
                    stopped_accept,
                    active_connections,
                    conn_drain_accept,
                );
            })?;

        Ok(Self {
            endpoint,
            nonce_cleanup,
            stopped,
            conn_drain,
            sender: Mutex::new(Some(tx)),
            accept_thread: Mutex::new(Some(accept_thread)),
            delivery_thread: Mutex::new(Some(delivery_thread)),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Signals background threads to stop accepting or delivering new items without blocking.
    /// Call before cancelling in-flight translations so [`Self::stop`] can join immediately.
    pub fn request_stop(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.sender.lock().unwrap().take();
        platform::wake_listener(&self.endpoint);
    }

    /// Stops accepting connections, waits for in-flight connection handles to close, joins
    /// background threads, and cleans up the endpoint (and Windows nonce file if still matching).
    pub fn stop(&self) {
        self.request_stop();
        if let Some(handle) = self.accept_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
        self.conn_drain
            .wait_empty(EXCHANGE_LIMIT + Duration::from_millis(500));
        if let Some(handle) = self.delivery_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
        if let Some((path, expected_nonce)) = &self.nonce_cleanup {
            remove_nonce_if_matching(path, expected_nonce);
        }
    }
}

impl Drop for TrimaselInputServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn remove_nonce_if_matching(path: &std::path::Path, expected_nonce: &str) {
    let Ok(existing) = std::fs::read_to_string(path) else {
        return;
    };
    #[cfg(windows)]
    let matches = constant_time_eq(existing.as_bytes(), expected_nonce.as_bytes());
    #[cfg(not(windows))]
    let matches = existing == expected_nonce;
    if matches {
        let _ = std::fs::remove_file(path);
    }
}

fn accept_loop(
    listener: platform::Listener,
    nonce: Option<String>,
    scope: DeliveryScope,
    tx: SyncSender<QueuedInput>,
    stopped: Arc<AtomicBool>,
    active_connections: Arc<AtomicUsize>,
    conn_drain: Arc<ConnDrain>,
) {
    while !stopped.load(Ordering::Acquire) {
        match listener.accept(&stopped) {
            Ok(Some(stream)) => {
                if stopped.load(Ordering::Acquire) {
                    drop(stream);
                    break;
                }
                let Some(guard) =
                    ConnectionGuard::try_acquire_limit(&active_connections, MAX_CONCURRENT_CONNECTIONS)
                else {
                    drop(stream);
                    continue;
                };
                let drain_guard = conn_drain.enter();
                let nonce_c = nonce.clone();
                let tx_c = tx.clone();
                let stopped_c = Arc::clone(&stopped);
                let _ = thread::Builder::new()
                    .name("astarot-trimasel-conn".into())
                    .spawn(move || {
                        let _drain = drain_guard;
                        let _guard = guard;
                        handle_connection(stream, nonce_c.as_deref(), scope, &tx_c, &stopped_c);
                    });
            }
            Ok(None) => continue,
            Err(_) => {
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    listener.cleanup();
}

fn handle_connection(
    stream: platform::Stream,
    nonce: Option<&str>,
    scope: DeliveryScope,
    tx: &SyncSender<QueuedInput>,
    stopped: &Arc<AtomicBool>,
) {
    let mut reader = BufReader::new(Channel(
        stream,
        Instant::now() + EXCHANGE_LIMIT,
        Arc::clone(stopped),
    ));
    let greeting = match nonce {
        Some(n) => serde_json::json!({ "protocol": PROTOCOL_VERSION, "ready": true, "nonce": n }),
        None => serde_json::json!({ "protocol": PROTOCOL_VERSION, "ready": true }),
    };
    if write_ndjson_line(reader.get_mut(), &greeting).is_err() {
        return;
    }

    let line = match read_ndjson_line(&mut reader, MAX_INPUT_BYTES) {
        Ok(Some(line)) => line,
        Ok(None) => return,
        Err(FrameError::SizeLimitExceeded) => {
            let _ = write_ndjson_line(
                reader.get_mut(),
                &serde_json::json!({ "ok": false, "reason": "too_large" }),
            );
            return;
        }
        Err(_) => return,
    };

    // Reject pipelined trailing frames already buffered in BufReader or in the OS stream buffer
    // without blocking on EOF. Bytes sent after the reply are discarded when the connection closes.
    if !reader.buffer().is_empty() || reader.get_ref().0.has_pending_bytes().unwrap_or(false) {
        let _ = write_ndjson_line(
            reader.get_mut(),
            &serde_json::json!({ "ok": false, "reason": "invalid_request" }),
        );
        return;
    }

    let Ok(frame) = serde_json::from_str::<InputFrame>(&line) else {
        let _ = write_ndjson_line(
            reader.get_mut(),
            &serde_json::json!({ "ok": false, "reason": "invalid_request" }),
        );
        return;
    };

    if frame.kind != "input" {
        let _ = write_ndjson_line(
            reader.get_mut(),
            &serde_json::json!({ "ok": false, "reason": "invalid_kind" }),
        );
        return;
    }

    if frame.text.contains('\0') {
        let _ = write_ndjson_line(
            reader.get_mut(),
            &serde_json::json!({ "ok": false, "reason": "invalid_text" }),
        );
        return;
    }

    if frame.text.trim().is_empty() {
        let _ = write_ndjson_line(
            reader.get_mut(),
            &serde_json::json!({ "ok": false, "reason": "empty_text" }),
        );
        return;
    }

    if stopped.load(Ordering::Acquire) {
        let _ = write_ndjson_line(
            reader.get_mut(),
            &serde_json::json!({ "ok": false, "reason": "inactive" }),
        );
        return;
    }

    match tx.try_send(QueuedInput { text: frame.text, scope }) {
        Ok(()) => {
            let _ = write_ndjson_line(reader.get_mut(), &serde_json::json!({ "ok": true }));
        }
        Err(TrySendError::Full(_)) => {
            let _ = write_ndjson_line(
                reader.get_mut(),
                &serde_json::json!({ "ok": false, "reason": "busy" }),
            );
        }
        Err(TrySendError::Disconnected(_)) => {
            let _ = write_ndjson_line(
                reader.get_mut(),
                &serde_json::json!({ "ok": false, "reason": "inactive" }),
            );
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn send_raw(path: &std::path::Path, payload: &str) -> (serde_json::Value, serde_json::Value) {
        let stream = platform::connect_verified(path, Duration::from_secs(2)).unwrap();
        let mut reader = BufReader::new(stream);
        let ready_line = read_ndjson_line(&mut reader, 1024).unwrap().unwrap();
        let ready: serde_json::Value = serde_json::from_str(&ready_line).unwrap();
        reader.get_mut().write_all(payload.as_bytes()).unwrap();
        reader.get_mut().flush().unwrap();
        let reply_line = read_ndjson_line(&mut reader, 1024).unwrap().unwrap();
        let reply: serde_json::Value = serde_json::from_str(&reply_line).unwrap();
        (ready, reply)
    }

    #[test]
    fn trimasel_input_server_receives_exact_text_rejects_invalid_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let socket_path = dir.path().join("astarot/trimasel-input.sock");
        let (tx, rx) = mpsc::channel::<String>();
        let scope = DeliveryScope { epoch: 1, project_id: 1 };
        let server = TrimaselInputServer::start_at_path(
            &socket_path,
            scope,
            Arc::new(move |text, _| {
                let _ = tx.send(text);
            }),
        )
        .unwrap();

        let dir_mode = std::fs::metadata(socket_path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let sock_mode = std::fs::metadata(&socket_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(sock_mode, 0o600);

        // 1. Valid multi-line UTF-8 text is accepted and delivered verbatim in FIFO order.
        let (ready, reply) = send_raw(
            &socket_path,
            &format!("{}\n", serde_json::json!({"kind": "input", "text": "例\n二"})),
        );
        assert_eq!(ready, serde_json::json!({"protocol": 2, "ready": true}));
        assert_eq!(reply, serde_json::json!({"ok": true}));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "例\n二");

        // 2. Rejects empty/whitespace text, wrong kind, NUL bytes, malformed JSON, and pipelined frames.
        for (payload, expected_reason) in [
            (
                format!("{}\n", serde_json::json!({"kind": "input", "text": "   \t\n"})),
                "empty_text",
            ),
            (
                format!("{}\n", serde_json::json!({"kind": "review", "text": "old"})),
                "invalid_kind",
            ),
            (
                format!("{}\n", serde_json::json!({"kind": "input", "text": "a\0b"})),
                "invalid_text",
            ),
            ("not-json\n".to_owned(), "invalid_request"),
            (
                format!(
                    "{}\n{}\n",
                    serde_json::json!({"kind": "input", "text": "first"}),
                    serde_json::json!({"kind": "input", "text": "smuggled"})
                ),
                "invalid_request",
            ),
        ] {
            let (_, reply) = send_raw(&socket_path, &payload);
            assert_eq!(reply["ok"], false, "payload={payload:?} reply={reply}");
            assert_eq!(reply["reason"], expected_reason, "payload={payload:?} reply={reply}");
        }
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());

        // 3. Rejects oversized frame (> 256 KiB).
        let huge = format!("{{\"kind\":\"input\",\"text\":\"{}\"}}\n", "あ".repeat(90_000));
        let (_, reply) = send_raw(&socket_path, &huge);
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["reason"], "too_large");

        // 4. Rejects pipelined second frame even when frame 1 is exactly 8192 bytes (BufReader boundary).
        let prefix = r#"{"kind":"input","text":""#;
        let suffix = "\"}\n";
        let pad_len = 8192 - prefix.len() - suffix.len();
        let exact_8192 = format!("{prefix}{}{suffix}", "a".repeat(pad_len));
        assert_eq!(exact_8192.len(), 8192);
        let pipelined_8192 = format!(
            "{exact_8192}{}\n",
            serde_json::json!({"kind": "input", "text": "after-8192"})
        );
        let (_, reply) = send_raw(&socket_path, &pipelined_8192);
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["reason"], "invalid_request");
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());

        // 4b. Accepts a single frame sent across split writes.
        {
            let stream = platform::connect_verified(&socket_path, Duration::from_secs(2)).unwrap();
            let mut reader = BufReader::new(stream);
            let _ = read_ndjson_line(&mut reader, 1024).unwrap().unwrap();
            let full = format!("{}\n", serde_json::json!({"kind": "input", "text": "分割送信"}));
            let (part1, part2) = full.as_bytes().split_at(10);
            reader.get_mut().write_all(part1).unwrap();
            reader.get_mut().flush().unwrap();
            thread::sleep(Duration::from_millis(20));
            reader.get_mut().write_all(part2).unwrap();
            reader.get_mut().flush().unwrap();
            let reply_line = read_ndjson_line(&mut reader, 1024).unwrap().unwrap();
            let reply: serde_json::Value = serde_json::from_str(&reply_line).unwrap();
            assert_eq!(reply, serde_json::json!({"ok": true}));
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "分割送信");
        }

        // 4c. Rejects an 8192-byte frame followed by a split trailing frame when the trailing
        // bytes arrive with the terminating LF (synchronizing arrival before the trailing check).
        {
            let stream = platform::connect_verified(&socket_path, Duration::from_secs(2)).unwrap();
            let mut reader = BufReader::new(stream);
            let _ = read_ndjson_line(&mut reader, 1024).unwrap().unwrap();
            let (first_8191, lf) = exact_8192.as_bytes().split_at(8191);
            assert_eq!(lf, b"\n");
            reader.get_mut().write_all(first_8191).unwrap();
            reader.get_mut().flush().unwrap();
            thread::sleep(Duration::from_millis(20));
            let trailing = format!(
                "\n{}\n",
                serde_json::json!({"kind": "input", "text": "split-after-8192"})
            );
            reader.get_mut().write_all(trailing.as_bytes()).unwrap();
            reader.get_mut().flush().unwrap();
            let reply_line = read_ndjson_line(&mut reader, 1024).unwrap().unwrap();
            let reply: serde_json::Value = serde_json::from_str(&reply_line).unwrap();
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["reason"], "invalid_request");
            assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        }

        // 5. Rejects second live binder on the same fixed socket path without unlinking the first.
        let conflict = TrimaselInputServer::start_at_path(
            &socket_path,
            scope,
            Arc::new(|_, _| {}),
        );
        let err = conflict.err().expect("second live bind must fail");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(socket_path.exists());
        let (_, reply) = send_raw(
            &socket_path,
            &format!("{}\n", serde_json::json!({"kind": "input", "text": "still-alive"})),
        );
        assert_eq!(reply["ok"], true);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "still-alive");

        // 6. Stopping while an idle peer holds a connection wakes promptly and drains before returning.
        let idle_peer = platform::connect_verified(&socket_path, Duration::from_secs(2)).unwrap();
        let mut idle_reader = BufReader::new(idle_peer);
        let idle_ready = read_ndjson_line(&mut idle_reader, 1024).unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&idle_ready).unwrap()["protocol"],
            2
        );
        let stop_started = Instant::now();
        server.stop();
        assert!(stop_started.elapsed() < Duration::from_millis(600));
        assert!(!socket_path.exists());
        drop(idle_reader);

        // 7. Concurrent binders racing on a stale socket serialize via bind lock: exactly one wins.
        let stale = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
        drop(stale);
        assert!(socket_path.exists());
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let results: Vec<io::Result<TrimaselInputServer>> = thread::scope(|s| {
            let mut handles = Vec::new();
            for _ in 0..2 {
                let b = Arc::clone(&barrier);
                let p = &socket_path;
                handles.push(s.spawn(move || {
                    b.wait();
                    TrimaselInputServer::start_at_path(p, scope, Arc::new(|_, _| {}))
                }));
            }
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut winners = Vec::new();
        let mut conflicts = 0usize;
        for res in results {
            match res {
                Ok(srv) => winners.push(srv),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => conflicts += 1,
                Err(err) => panic!("unexpected concurrent bind error: {err:?}"),
            }
        }
        assert_eq!(winners.len(), 1, "exactly one concurrent binder must win");
        assert_eq!(conflicts, 1, "losing binder must get AlreadyExists");
        assert!(socket_path.exists());
        winners.pop().unwrap().stop();
        assert!(!socket_path.exists());
    }
}
