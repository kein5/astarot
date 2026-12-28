//! OS-native local IPC transport and discovery for live CLI control (ADR-029).
//!
//! - Linux/Unix: Unix domain socket under `$XDG_RUNTIME_DIR/astarot/live-<hash16>-<pid>.sock`
//!   (`0o700` dir, `0o600` socket, `SO_PEERCRED` UID verification on accept).
//! - Windows: Named Pipe `\\.\pipe\astarot-live-<hash16>-<pid>-<random8>` with
//!   `PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS`,
//!   `FILE_FLAG_FIRST_PIPE_INSTANCE`, and a protected DACL granting only the current user SID.
//! - Framing: UTF-8 NDJSON capped at 256 KiB per line, max 8 concurrent connections,
//!   explicit handshake with constant-time 128-bit `instance` nonce verification.

#[cfg(unix)]
#[path = "unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(windows)]
pub(crate) use platform::protect_directory;

#[path = "trimasel.rs"]
pub mod trimasel;

use super::{
    LIVE_PROTOCOL_VERSION, LiveCapabilities, LiveEvent, LiveRequest, LiveResponse, LiveService,
    LiveStatus, MAX_LIVE_CONNECTIONS, MAX_LIVE_FRAME_BYTES, WatchAckResponse,
};
use crate::config::keys;
use crate::controller::Core;
use crate::controller::messages::plan::graph::{PlanError, Summary};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// Discovery file placed in `<state_dir>/live-endpoint.json` while live acceptance is active.
pub const ENDPOINT_FILE_NAME: &str = "live-endpoint.json";

/// Maximum time a client waits to connect to the live IPC endpoint.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

/// Default per-request read/write timeout for ordinary live requests.
pub const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Extended timeout for Stage 3 feature start requests that may wait on model/server startup.
pub const START_FEATURE_TIMEOUT: Duration = Duration::from_secs(30);

/// Discovery file record written atomically into `<state_dir>/live-endpoint.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointRecord {
    pub protocol: u32,
    pub transport: String,
    pub endpoint: String,
    pub pid: u32,
    pub instance: String,
    pub app_version: String,
}

/// First NDJSON frame sent by a client after connecting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandshakeRequest {
    pub protocol: u32,
    pub instance: String,
}

/// Server reply to [`HandshakeRequest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandshakeReply {
    pub ok: bool,
    pub protocol: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boot_generation: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<LiveCapabilities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<PlanError>,
}

/// NDJSON frame sent by a client after a successful handshake.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClientFrame {
    Request {
        #[serde(default)]
        id: u64,
        request: LiveRequest,
    },
    Watch,
}

/// NDJSON frame sent by the server after a successful handshake.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServerFrame {
    Response {
        id: u64,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<LiveResponse>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<PlanError>,
    },
    Event {
        event: LiveEvent,
    },
}

/// Computes the 16-hex-character SHA-256 prefix of the canonical `state_dir`.
pub fn state_dir_hash16(state_dir: &Path) -> String {
    let canonical = fs::canonicalize(state_dir).unwrap_or_else(|_| state_dir.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    encode_hex(&digest[..8])
}

/// Generates a cryptographically random lowercase hex string of `byte_len * 2` characters.
pub fn random_hex(byte_len: usize) -> io::Result<String> {
    let mut bytes = vec![0u8; byte_len];
    getrandom::fill(&mut bytes)
        .map_err(|err| io::Error::other(format!("random nonce generation failed: {err}")))?;
    Ok(encode_hex(&bytes))
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Constant-time equality comparison for ASCII/UTF-8 secret tokens and nonces.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Builds the protected Windows SDDL granting access strictly to the current user SID.
///
/// Used both on Windows at runtime and unit-tested on all platforms to verify DACL policy.
pub fn build_windows_pipe_sddl(user_sid: &str) -> Result<String, String> {
    validate_windows_sid(user_sid)?;
    // Protected DACL (`D:P`, no inheritance) granting only the current user SID access;
    // combined with `PIPE_REJECT_REMOTE_CLIENTS` and `FILE_FLAG_FIRST_PIPE_INSTANCE`.
    Ok(format!("D:P(A;;GRGW;;;{user_sid})"))
}

/// Builds the protected Windows SDDL for the discovery file (`live-endpoint.json`).
pub fn build_windows_file_sddl(user_sid: &str) -> Result<String, String> {
    validate_windows_sid(user_sid)?;
    Ok(format!("D:P(A;;FA;;;{user_sid})"))
}

fn validate_windows_sid(sid: &str) -> Result<(), String> {
    if !sid.starts_with("S-1-") || sid.len() > 128 {
        return Err(format!("invalid Windows SID format: {sid}"));
    }
    if !sid
        .bytes()
        .all(|b| b.is_ascii_digit() || b == b'-' || b == b'S')
    {
        return Err(format!("invalid characters in Windows SID: {sid}"));
    }
    Ok(())
}

/// Formats the Windows Named Pipe path for `state_dir`, `pid`, and an 8-hex-char random suffix.
pub fn windows_pipe_name(state_dir: &Path, pid: u32, random8: &str) -> String {
    let hash16 = state_dir_hash16(state_dir);
    format!(r"\\.\pipe\astarot-live-{hash16}-{pid}-{random8}")
}

/// Low-level framing errors during NDJSON read/write.
#[derive(Debug)]
pub enum FrameError {
    SizeLimitExceeded,
    Timeout,
    InvalidUtf8,
    InvalidJson(String),
    Io(io::Error),
}

impl From<FrameError> for PlanError {
    fn from(err: FrameError) -> Self {
        match err {
            FrameError::SizeLimitExceeded => PlanError::SizeLimitExceeded,
            FrameError::Timeout => PlanError::Timeout,
            FrameError::InvalidUtf8 | FrameError::InvalidJson(_) => {
                PlanError::ValidationFailed(vec!["invalid live IPC frame".into()])
            }
            FrameError::Io(io_err) => match io_err.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => PlanError::Timeout,
                io::ErrorKind::NotFound
                | io::ErrorKind::ConnectionRefused
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::BrokenPipe
                | io::ErrorKind::UnexpectedEof => PlanError::LiveUnavailable,
                _ => PlanError::Io,
            },
        }
    }
}

/// Reads a single UTF-8 NDJSON line up to `max_bytes` without unbounded buffering.
///
/// Returns `Ok(None)` on clean EOF before any bytes were read.
pub fn read_ndjson_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, FrameError> {
    let mut buf = Vec::new();
    loop {
        let available = match reader.fill_buf() {
            Ok(slice) => slice,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::TimedOut || err.kind() == io::ErrorKind::WouldBlock => {
                return Err(FrameError::Timeout);
            }
            Err(err) => return Err(FrameError::Io(err)),
        };
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(nl_pos) = available.iter().position(|&b| b == b'\n') {
            if buf.len() + nl_pos > max_bytes {
                reader.consume(nl_pos + 1);
                return Err(FrameError::SizeLimitExceeded);
            }
            buf.extend_from_slice(&available[..nl_pos]);
            reader.consume(nl_pos + 1);
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
            let text = String::from_utf8(buf).map_err(|_| FrameError::InvalidUtf8)?;
            return Ok(Some(text));
        }
        let chunk_len = available.len();
        if buf.len() + chunk_len > max_bytes {
            reader.consume(chunk_len);
            return Err(FrameError::SizeLimitExceeded);
        }
        buf.extend_from_slice(available);
        reader.consume(chunk_len);
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    let text = String::from_utf8(buf).map_err(|_| FrameError::InvalidUtf8)?;
    Ok(Some(text))
}

/// Serializes `value` as a single NDJSON line, enforcing `MAX_LIVE_FRAME_BYTES`.
pub fn write_ndjson_line<W: Write>(writer: &mut W, value: &impl Serialize) -> Result<(), FrameError> {
    let mut bytes = serde_json::to_vec(value).map_err(|e| FrameError::InvalidJson(e.to_string()))?;
    if bytes.len() > MAX_LIVE_FRAME_BYTES {
        return Err(FrameError::SizeLimitExceeded);
    }
    bytes.push(b'\n');
    writer.write_all(&bytes).map_err(|err| {
        if err.kind() == io::ErrorKind::TimedOut || err.kind() == io::ErrorKind::WouldBlock {
            FrameError::Timeout
        } else {
            FrameError::Io(err)
        }
    })?;
    writer.flush().map_err(|err| {
        if err.kind() == io::ErrorKind::TimedOut || err.kind() == io::ErrorKind::WouldBlock {
            FrameError::Timeout
        } else {
            FrameError::Io(err)
        }
    })
}

/// Reads and parses `<state_dir>/live-endpoint.json`.
pub fn read_endpoint_record(state_dir: &Path) -> Result<EndpointRecord, PlanError> {
    let path = state_dir.join(ENDPOINT_FILE_NAME);
    let bytes = fs::read(&path).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            PlanError::LiveUnavailable
        } else {
            PlanError::Io
        }
    })?;
    serde_json::from_slice(&bytes).map_err(|_| PlanError::LiveUnavailable)
}

fn write_endpoint_record(state_dir: &Path, record: &EndpointRecord) -> io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let bytes = serde_json::to_vec_pretty(record)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    platform::write_private_atomic(state_dir, ENDPOINT_FILE_NAME, &bytes)
}

/// Removes `<state_dir>/live-endpoint.json` ONLY if its `instance` matches `expected_instance`.
pub fn remove_endpoint_record_if_matching(state_dir: &Path, expected_instance: &str) {
    let path = state_dir.join(ENDPOINT_FILE_NAME);
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let Ok(record) = serde_json::from_slice::<EndpointRecord>(&bytes) else {
        return;
    };
    if constant_time_eq(record.instance.as_bytes(), expected_instance.as_bytes()) {
        let _ = fs::remove_file(&path);
    }
}

/// Running local OS-native IPC server for live CLI control.
pub struct LiveIpcServer {
    state_dir: PathBuf,
    endpoint: String,
    instance: String,
    stopped: Arc<AtomicBool>,
    accept_thread: Mutex<Option<JoinHandle<()>>>,
}

impl LiveIpcServer {
    /// Binds the OS-native endpoint, writes `live-endpoint.json`, and starts accepting connections.
    pub fn start(service: Arc<LiveService>, app_version: String) -> io::Result<Self> {
        let state_dir = service.core().config().environment().state_dir.clone();
        let instance = random_hex(16)?;
        let pid = std::process::id();
        let listener = platform::Listener::bind(&state_dir, pid)?;
        let endpoint = listener.endpoint().to_owned();
        let transport = platform::TRANSPORT_NAME.to_owned();

        let record = EndpointRecord {
            protocol: LIVE_PROTOCOL_VERSION,
            transport,
            endpoint: endpoint.clone(),
            pid,
            instance: instance.clone(),
            app_version: app_version.clone(),
        };
        if let Err(err) = write_endpoint_record(&state_dir, &record) {
            listener.cleanup();
            return Err(err);
        }

        let stopped = Arc::new(AtomicBool::new(false));
        let active_connections = Arc::new(AtomicUsize::new(0));
        let stopped_bg = Arc::clone(&stopped);
        let instance_bg = instance.clone();
        let app_version_bg = app_version;
        let accept_thread = thread::Builder::new()
            .name("astarot-live-ipc".into())
            .spawn(move || {
                accept_loop(
                    listener,
                    service,
                    instance_bg,
                    app_version_bg,
                    stopped_bg,
                    active_connections,
                );
            })?;

        Ok(Self {
            state_dir,
            endpoint,
            instance,
            stopped,
            accept_thread: Mutex::new(Some(accept_thread)),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// Stops accepting connections, signals active workers to exit, and cleans up this
    /// generation's discovery file and socket.
    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        platform::wake_listener(&self.endpoint);
        if let Some(handle) = self.accept_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
        remove_endpoint_record_if_matching(&self.state_dir, &self.instance);
        platform::cleanup_endpoint(&self.endpoint);
    }
}

impl Drop for LiveIpcServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Manages starting and stopping [`LiveIpcServer`] according to live settings and startup flags.
///
/// While live acceptance is off (the default), no server is started, no socket/pipe is opened,
/// and no discovery file is created.
pub struct LiveIpcHost {
    service: Arc<LiveService>,
    app_version: String,
    server: Mutex<Option<LiveIpcServer>>,
}

impl LiveIpcHost {
    pub fn new(core: Arc<Core>, app_version: impl Into<String>) -> Self {
        Self {
            service: Arc::new(LiveService::new(core)),
            app_version: app_version.into(),
            server: Mutex::new(None),
        }
    }

    pub fn service(&self) -> &Arc<LiveService> {
        &self.service
    }

    /// Synchronizes server state with `core.live().effective_policy(...)`.
    /// Returns `Ok(true)` if the IPC server is running after sync, `Ok(false)` if stopped.
    pub fn sync(&self) -> io::Result<bool> {
        let core = self.service.core();
        let (enabled, _, _) = core.live().effective_policy(core.config());
        let should_run = enabled && !core.shutdown_requested();
        let mut guard = self.server.lock().unwrap();
        if should_run {
            if guard.is_none() {
                let server = LiveIpcServer::start(Arc::clone(&self.service), self.app_version.clone())?;
                *guard = Some(server);
            }
            Ok(true)
        } else {
            if let Some(server) = guard.take() {
                server.stop();
            }
            Ok(false)
        }
    }

    pub fn is_running(&self) -> bool {
        self.server.lock().unwrap().is_some()
    }

    pub fn endpoint(&self) -> Option<String> {
        self.server
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.endpoint().to_owned())
    }

    pub fn stop(&self) {
        if let Some(server) = self.server.lock().unwrap().take() {
            server.stop();
        }
    }
}

impl Drop for LiveIpcHost {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ConnectionGuard {
    counter: Arc<AtomicUsize>,
}

impl ConnectionGuard {
    fn try_acquire(counter: &Arc<AtomicUsize>) -> Option<Self> {
        Self::try_acquire_limit(counter, MAX_LIVE_CONNECTIONS)
    }

    pub(super) fn try_acquire_limit(counter: &Arc<AtomicUsize>, limit: usize) -> Option<Self> {
        let mut current = counter.load(Ordering::Acquire);
        loop {
            if current >= limit {
                return None;
            }
            match counter.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Some(Self {
                        counter: Arc::clone(counter),
                    });
                }
                Err(actual) => current = actual,
            }
        }
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept_loop(
    listener: platform::Listener,
    service: Arc<LiveService>,
    instance: String,
    app_version: String,
    stopped: Arc<AtomicBool>,
    active_connections: Arc<AtomicUsize>,
) {
    while !stopped.load(Ordering::Acquire) {
        match listener.accept(&stopped) {
            Ok(Some(stream)) => {
                if stopped.load(Ordering::Acquire) {
                    drop(stream);
                    break;
                }
                let Some(guard) = ConnectionGuard::try_acquire(&active_connections) else {
                    // At MAX_LIVE_CONNECTIONS: drop immediately without spawning a thread.
                    drop(stream);
                    continue;
                };
                let service_c = Arc::clone(&service);
                let instance_c = instance.clone();
                let app_version_c = app_version.clone();
                let stopped_c = Arc::clone(&stopped);
                let _ = thread::Builder::new()
                    .name("astarot-live-conn".into())
                    .spawn(move || {
                        let _guard = guard;
                        handle_connection(stream, service_c, &instance_c, &app_version_c, stopped_c);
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
    service: Arc<LiveService>,
    expected_instance: &str,
    app_version: &str,
    stopped: Arc<AtomicBool>,
) {
    let (reader_stream, mut writer_stream) = match stream.try_clone() {
        Ok(cloned) => (stream, cloned),
        Err(_) => return,
    };
    let _ = reader_stream.set_read_timeout(Some(DEFAULT_IO_TIMEOUT));
    let _ = writer_stream.set_write_timeout(Some(DEFAULT_IO_TIMEOUT));
    let mut reader = BufReader::new(reader_stream);

    // Step 1: Handshake frame.
    let handshake_line = match read_ndjson_line(&mut reader, MAX_LIVE_FRAME_BYTES) {
        Ok(Some(line)) => line,
        Ok(None) => return,
        Err(FrameError::SizeLimitExceeded) => {
            let _ = write_ndjson_line(
                &mut writer_stream,
                &HandshakeReply {
                    ok: false,
                    protocol: LIVE_PROTOCOL_VERSION,
                    app_version: None,
                    boot_generation: None,
                    ui_language: None,
                    capabilities: None,
                    error: Some(PlanError::SizeLimitExceeded),
                },
            );
            return;
        }
        Err(_) => return,
    };

    let hs: HandshakeRequest = match serde_json::from_str(&handshake_line) {
        Ok(hs) => hs,
        Err(_) => {
            let _ = write_ndjson_line(
                &mut writer_stream,
                &HandshakeReply {
                    ok: false,
                    protocol: LIVE_PROTOCOL_VERSION,
                    app_version: None,
                    boot_generation: None,
                    ui_language: None,
                    capabilities: None,
                    error: Some(PlanError::ProtocolMismatch),
                },
            );
            return;
        }
    };

    if hs.protocol != LIVE_PROTOCOL_VERSION
        || !constant_time_eq(hs.instance.as_bytes(), expected_instance.as_bytes())
    {
        let _ = write_ndjson_line(
            &mut writer_stream,
            &HandshakeReply {
                ok: false,
                protocol: LIVE_PROTOCOL_VERSION,
                app_version: None,
                boot_generation: None,
                ui_language: None,
                capabilities: None,
                error: Some(PlanError::ProtocolMismatch),
            },
        );
        return;
    }

    let core = service.core();
    let (enabled, caps, _) = core.live().effective_policy(core.config());
    if !enabled || stopped.load(Ordering::Acquire) || core.shutdown_requested() {
        let _ = write_ndjson_line(
            &mut writer_stream,
            &HandshakeReply {
                ok: false,
                protocol: LIVE_PROTOCOL_VERSION,
                app_version: None,
                boot_generation: None,
                ui_language: None,
                capabilities: None,
                error: Some(PlanError::LiveDisabled),
            },
        );
        return;
    }

    let ui_language = core.config().read(keys::UI_LANGUAGE);
    let reply = HandshakeReply {
        ok: true,
        protocol: LIVE_PROTOCOL_VERSION,
        app_version: Some(app_version.to_owned()),
        boot_generation: Some(core.live().boot_generation()),
        ui_language: Some(ui_language),
        capabilities: Some(caps),
        error: None,
    };
    if write_ndjson_line(&mut writer_stream, &reply).is_err() {
        return;
    }

    // Step 2: Request or Watch loop.
    // Poll read with short intervals so server shutdown or live disable tears down idle clients promptly.
    let _ = reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(250)));

    while !stopped.load(Ordering::Acquire) && !core.shutdown_requested() {
        let line = match read_ndjson_line(&mut reader, MAX_LIVE_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(FrameError::Timeout) => {
                let (still_enabled, _, _) = core.live().effective_policy(core.config());
                if !still_enabled {
                    break;
                }
                continue;
            }
            Err(FrameError::SizeLimitExceeded) => {
                let _ = write_ndjson_line(
                    &mut writer_stream,
                    &ServerFrame::Response {
                        id: 0,
                        ok: false,
                        data: None,
                        error: Some(PlanError::SizeLimitExceeded),
                    },
                );
                break;
            }
            Err(_) => break,
        };

        let frame: ClientFrame = match serde_json::from_str(&line) {
            Ok(frame) => frame,
            Err(_) => {
                let _ = write_ndjson_line(
                    &mut writer_stream,
                    &ServerFrame::Response {
                        id: 0,
                        ok: false,
                        data: None,
                        error: Some(PlanError::ValidationFailed(vec![
                            "malformed client frame".into(),
                        ])),
                    },
                );
                break;
            }
        };

        match frame {
            ClientFrame::Request { id, request } => {
                let write_timeout = match request {
                    LiveRequest::StartFeature { .. } => START_FEATURE_TIMEOUT,
                    _ => DEFAULT_IO_TIMEOUT,
                };
                let _ = writer_stream.set_write_timeout(Some(write_timeout));
                let response = match service.handle(request) {
                    Ok(data) => ServerFrame::Response {
                        id,
                        ok: true,
                        data: Some(data),
                        error: None,
                    },
                    Err(err) => ServerFrame::Response {
                        id,
                        ok: false,
                        data: None,
                        error: Some(err),
                    },
                };
                if write_ndjson_line(&mut writer_stream, &response).is_err() {
                    break;
                }
            }
            ClientFrame::Watch => {
                let (still_enabled, _, _) = core.live().effective_policy(core.config());
                if !still_enabled {
                    let _ = write_ndjson_line(
                        &mut writer_stream,
                        &ServerFrame::Response {
                            id: 0,
                            ok: false,
                            data: None,
                            error: Some(PlanError::LiveDisabled),
                        },
                    );
                    break;
                }
                let rx = core.live().subscribe_events();
                let _ = writer_stream.set_write_timeout(Some(DEFAULT_IO_TIMEOUT));
                if write_ndjson_line(
                    &mut writer_stream,
                    &ServerFrame::Response {
                        id: 0,
                        ok: true,
                        data: Some(LiveResponse::WatchAck(WatchAckResponse { watching: true })),
                        error: None,
                    },
                )
                .is_err()
                {
                    break;
                }
                while !stopped.load(Ordering::Acquire) && !core.shutdown_requested() {
                    let (enabled_now, _, _) = core.live().effective_policy(core.config());
                    if !enabled_now {
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(event) => {
                            if write_ndjson_line(&mut writer_stream, &ServerFrame::Event { event })
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                break;
            }
        }
    }
}

/// Synchronous local IPC client used by `astarot-cli --mode live` and tests.
///
/// Never auto-retries timed-out or failed requests, and never falls back to offline file mode.
pub struct LiveClient {
    reader: BufReader<platform::Stream>,
    writer: platform::Stream,
    handshake: HandshakeReply,
    next_id: u64,
}

impl LiveClient {
    /// Connects to the running app advertised in `<state_dir>/live-endpoint.json` and completes
    /// the protocol + instance handshake.
    pub fn connect(state_dir: &Path) -> Result<Self, PlanError> {
        let record = read_endpoint_record(state_dir)?;
        Self::connect_record(&record)
    }

    /// Connects using an explicit [`EndpointRecord`] (useful for testing protocol/nonce mismatch).
    pub fn connect_record(record: &EndpointRecord) -> Result<Self, PlanError> {
        if record.transport != platform::TRANSPORT_NAME {
            return Err(PlanError::ProtocolMismatch);
        }
        if record.protocol != LIVE_PROTOCOL_VERSION {
            return Err(PlanError::ProtocolMismatch);
        }
        let stream = platform::connect(&record.endpoint, CONNECT_TIMEOUT).map_err(|err| {
            match err.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => PlanError::Timeout,
                _ => PlanError::LiveUnavailable,
            }
        })?;
        let writer = stream.try_clone().map_err(|_| PlanError::Io)?;
        let _ = stream.set_read_timeout(Some(DEFAULT_IO_TIMEOUT));
        let _ = writer.set_write_timeout(Some(DEFAULT_IO_TIMEOUT));
        let mut reader = BufReader::new(stream);
        let mut writer = writer;

        let req = HandshakeRequest {
            protocol: record.protocol,
            instance: record.instance.clone(),
        };
        let map_handshake_err = |err: FrameError| match err {
            FrameError::Io(ref io_err)
                if matches!(
                    io_err.kind(),
                    io::ErrorKind::BrokenPipe
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::UnexpectedEof
                ) =>
            {
                PlanError::LiveUnavailable
            }
            other => PlanError::from(other),
        };
        write_ndjson_line(&mut writer, &req).map_err(map_handshake_err)?;

        let line = match read_ndjson_line(&mut reader, MAX_LIVE_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => return Err(PlanError::LiveUnavailable),
            Err(err) => return Err(map_handshake_err(err)),
        };
        let reply: HandshakeReply =
            serde_json::from_str(&line).map_err(|_| PlanError::ProtocolMismatch)?;
        if !reply.ok {
            return Err(reply.error.unwrap_or(PlanError::ProtocolMismatch));
        }
        if reply.protocol != LIVE_PROTOCOL_VERSION {
            return Err(PlanError::ProtocolMismatch);
        }

        Ok(Self {
            reader,
            writer,
            handshake: reply,
            next_id: 1,
        })
    }

    pub fn handshake(&self) -> &HandshakeReply {
        &self.handshake
    }

    /// Sends one typed [`LiveRequest`] and reads one typed [`LiveResponse`] without ever retrying.
    pub fn request(&mut self, request: LiveRequest) -> Result<LiveResponse, PlanError> {
        let timeout = match request {
            LiveRequest::StartFeature { .. } => START_FEATURE_TIMEOUT,
            _ => DEFAULT_IO_TIMEOUT,
        };
        self.request_with_timeout(request, timeout)
    }

    /// Queries [`LiveRequest::Status`] and returns the typed [`LiveStatus`] payload.
    pub fn status(&mut self) -> Result<LiveStatus, PlanError> {
        match self.request(LiveRequest::Status)? {
            LiveResponse::Status(status) => Ok(status),
            _ => Err(PlanError::ProtocolMismatch),
        }
    }

    /// Queries [`LiveRequest::ListPlans`] and returns the typed workflow summary list.
    pub fn list_plans(&mut self) -> Result<Vec<Summary>, PlanError> {
        match self.request(LiveRequest::ListPlans)? {
            LiveResponse::Plans(plans) => Ok(plans),
            _ => Err(PlanError::ProtocolMismatch),
        }
    }

    /// Sends one typed [`LiveRequest`] with an explicit timeout (no retries).
    pub fn request_with_timeout(
        &mut self,
        request: LiveRequest,
        timeout: Duration,
    ) -> Result<LiveResponse, PlanError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let _ = self.writer.set_write_timeout(Some(timeout));
        let _ = self.reader.get_ref().set_read_timeout(Some(timeout));
        write_ndjson_line(
            &mut self.writer,
            &ClientFrame::Request {
                id,
                request: request.clone(),
            },
        )
        .map_err(PlanError::from)?;

        let line = match read_ndjson_line(&mut self.reader, MAX_LIVE_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => return Err(PlanError::LiveUnavailable),
            Err(err) => return Err(err.into()),
        };
        let frame: ServerFrame =
            serde_json::from_str(&line).map_err(|_| PlanError::ProtocolMismatch)?;
        match frame {
            ServerFrame::Response {
                ok: true,
                data: Some(data),
                ..
            } if data.matches_request(&request) => Ok(data),
            ServerFrame::Response { ok: true, .. } => Err(PlanError::ProtocolMismatch),
            ServerFrame::Response {
                ok: false,
                error,
                ..
            } => Err(error.unwrap_or(PlanError::Io)),
            ServerFrame::Event { .. } => Err(PlanError::ProtocolMismatch),
        }
    }

    /// Sends a raw byte payload directly on the connection (for frame-size limit tests).
    pub fn send_raw_line_for_test(&mut self, raw_line: &[u8]) -> Result<ServerFrame, PlanError> {
        let _ = self.writer.set_write_timeout(Some(DEFAULT_IO_TIMEOUT));
        let _ = self
            .reader
            .get_ref()
            .set_read_timeout(Some(DEFAULT_IO_TIMEOUT));
        self.writer
            .write_all(raw_line)
            .and_then(|()| self.writer.flush())
            .map_err(|err| PlanError::from(FrameError::Io(err)))?;
        let line = match read_ndjson_line(&mut self.reader, MAX_LIVE_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => return Err(PlanError::LiveUnavailable),
            Err(err) => return Err(err.into()),
        };
        serde_json::from_str(&line).map_err(|_| PlanError::ProtocolMismatch)
    }

    /// Switches this connection into streaming watch mode and invokes `on_event` for each event.
    ///
    /// Returns `Ok(())` when the server closes the stream or `on_event` returns `Ok(false)`.
    pub fn watch<F>(self, mut on_event: F) -> Result<(), PlanError>
    where
        F: FnMut(LiveEvent) -> Result<bool, PlanError>,
    {
        let mut stream = self.start_watch()?;
        let _ = stream.reader.get_ref().set_read_timeout(None);

        loop {
            let line = match read_ndjson_line(&mut stream.reader, MAX_LIVE_FRAME_BYTES) {
                Ok(Some(line)) => line,
                Ok(None) => return Ok(()),
                Err(err) => return Err(err.into()),
            };
            let frame: ServerFrame =
                serde_json::from_str(&line).map_err(|_| PlanError::ProtocolMismatch)?;
            match frame {
                ServerFrame::Event { event } => {
                    if !on_event(event)? {
                        return Ok(());
                    }
                }
                ServerFrame::Response {
                    ok: false,
                    error,
                    ..
                } => return Err(error.unwrap_or(PlanError::LiveDisabled)),
                ServerFrame::Response { .. } => return Err(PlanError::ProtocolMismatch),
            }
        }
    }

    /// Switches into watch mode and waits for the server's subscription acknowledgment so callers
    /// cannot miss events emitted immediately after `start_watch` returns.
    pub fn start_watch(mut self) -> Result<WatchStream, PlanError> {
        let _ = self.writer.set_write_timeout(Some(DEFAULT_IO_TIMEOUT));
        let _ = self.reader.get_ref().set_read_timeout(Some(DEFAULT_IO_TIMEOUT));
        write_ndjson_line(&mut self.writer, &ClientFrame::Watch).map_err(PlanError::from)?;
        let line = match read_ndjson_line(&mut self.reader, MAX_LIVE_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => return Err(PlanError::LiveUnavailable),
            Err(err) => return Err(err.into()),
        };
        let ack: ServerFrame =
            serde_json::from_str(&line).map_err(|_| PlanError::ProtocolMismatch)?;
        match ack {
            ServerFrame::Response {
                ok: true,
                data: Some(LiveResponse::WatchAck(WatchAckResponse { watching: true })),
                ..
            } => Ok(WatchStream {
                reader: self.reader,
            }),
            ServerFrame::Response { ok: true, .. } => Err(PlanError::ProtocolMismatch),
            ServerFrame::Response {
                ok: false, error, ..
            } => Err(error.unwrap_or(PlanError::LiveDisabled)),
            ServerFrame::Event { .. } => Err(PlanError::ProtocolMismatch),
        }
    }
}

/// Active watch stream returning monotonic [`LiveEvent`]s.
pub struct WatchStream {
    reader: BufReader<platform::Stream>,
}

impl WatchStream {
    pub fn next_event(&mut self, timeout: Duration) -> Result<Option<LiveEvent>, PlanError> {
        let _ = self
            .reader
            .get_ref()
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))));
        let line = match read_ndjson_line(&mut self.reader, MAX_LIVE_FRAME_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let frame: ServerFrame =
            serde_json::from_str(&line).map_err(|_| PlanError::ProtocolMismatch)?;
        match frame {
            ServerFrame::Event { event } => Ok(Some(event)),
            ServerFrame::Response {
                ok: false,
                error,
                ..
            } => Err(error.unwrap_or(PlanError::LiveDisabled)),
            ServerFrame::Response { .. } => Err(PlanError::ProtocolMismatch),
        }
    }
}

/// Trait implemented by platform streams (`UnixStream` on Unix, overlapped Named Pipe on Windows).
trait PlatformStream: Read + Write + Send {
    fn try_clone(&self) -> io::Result<Self>
    where
        Self: Sized;
    fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()>;
    fn has_pending_bytes(&self) -> io::Result<bool>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn ndjson_framing_enforces_256_kib_limit_without_partial_parse() {
        let oversized = format!("{}\n", "a".repeat(MAX_LIVE_FRAME_BYTES + 1));
        let mut cursor = Cursor::new(oversized.into_bytes());
        let err = read_ndjson_line(&mut cursor, MAX_LIVE_FRAME_BYTES).unwrap_err();
        assert!(matches!(err, FrameError::SizeLimitExceeded));

        let exact = format!("{}\n", "b".repeat(MAX_LIVE_FRAME_BYTES));
        let mut cursor = Cursor::new(exact.into_bytes());
        let line = read_ndjson_line(&mut cursor, MAX_LIVE_FRAME_BYTES)
            .unwrap()
            .unwrap();
        assert_eq!(line.len(), MAX_LIVE_FRAME_BYTES);
    }

    #[test]
    fn windows_sddl_and_pipe_name_enforce_current_user_sid_only() {
        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        let pipe_sddl = build_windows_pipe_sddl(sid).unwrap();
        assert_eq!(pipe_sddl, format!("D:P(A;;GRGW;;;{sid})"));
        assert!(!pipe_sddl.contains("WD"));
        assert!(!pipe_sddl.contains("AU"));
        assert!(!pipe_sddl.contains("AN"));

        let file_sddl = build_windows_file_sddl(sid).unwrap();
        assert_eq!(file_sddl, format!("D:P(A;;FA;;;{sid})"));

        assert!(build_windows_pipe_sddl("WD").is_err());
        assert!(build_windows_pipe_sddl("S-1-5-21;injected").is_err());

        let pipe = windows_pipe_name(Path::new("/tmp/astarot-state"), 4242, "deadbeef");
        assert!(pipe.starts_with(r"\\.\pipe\astarot-live-"));
        assert!(pipe.ends_with("-4242-deadbeef"));
    }

    #[test]
    fn constant_time_eq_compares_bytes_accurately() {
        assert!(constant_time_eq(b"abcdef0123456789", b"abcdef0123456789"));
        assert!(!constant_time_eq(b"abcdef0123456789", b"abcdef0123456780"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }
}
