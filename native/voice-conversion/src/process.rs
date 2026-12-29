//! One conversion session: the worker's owner ([`process.py`], [`rvc_process.py`], [`isolated.py`]).
//!
//! The microphone is captured in blocks of the session's length (`block_ms` of the start; when
//! the start leaves it, the RVC worker chooses and says so in `ready`; Python's were 80 ms),
//! each block goes to the worker, and only its checked,
//! fresh answer reaches the output. No original-audio fallback exists. Capture never waits for
//! the worker.
//!
//! Python ran this in a router process of its own, to keep its garbage collector and global
//! lock away from the app. Here it runs on a thread of the app; the worker is still a process.
//!
//! [`process.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/process.py
//! [`rvc_process.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/rvc_process.py
//! [`isolated.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/isolated.py

use std::borrow::Cow;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use astarot_audio_routing::Group;
use astarot_audio_routing::graph::Endpoint;
use astarot_error_codes::DiagnosticCause;
use astarot_audio_routing::managed_vc::{self, ManagedVcDevices};
use astarot_audio_routing::monitor::{MonitorFactory, MonitorOptions, MonitorSpec, MonitorTee};
use astarot_audio_routing::router::{CancelToken, Output, PlaybackToken};
use astarot_audio_routing::sync::monotonic_ns;
use astarot_audio_routing::volume::{UNITY, VolumeLevel, VolumeStage};
use astarot_audio_routing::windows_route::{Capture, CaptureCallbacks, RouteDevices, WindowsRoute};

use crate::code::Code;
use crate::error::{self, Error};
use crate::protocol as p;
use crate::worker::{arguments, rate_text, runtime_complete, RvcOptions, WorkerPipe, AUTO_BLOCK_MS, BLOCK_CACHE_FILE, DEFAULT_BLOCK_MS, DEVICES, END_CHECK_EVERY, END_CHECK_LIMIT, MAX_THREADS};

/// Device route: a block older than this is dropped instead of sent. More than half of the
/// blocks of the last six seconds late means the PC cannot keep up, and the voice stops.
pub const LATE_NS: i64 = 240_000_000;
const LATE_WINDOW_NS: i64 = 6_000_000_000;
/// 20 ms parts of the microphone at 48 kHz mono s16le; a block is a whole number of them.
pub const PART: usize = 1920;
const PART_NS: i64 = 20_000_000;
/// Speech through the conversion (ADR-007): what may wait to replace the microphone (2 s).
const SPEECH_LIMIT: usize = 2 * p::RATE as usize * 2;
/// 80 ms of speech per send, at most this far ahead of real time, waited out by about two
/// conversion blocks.
const SPEECH_FRAME: usize = 7680;

/// The blocks of the last six seconds: what the lateness and the round trips are judged on.
pub fn late_window(block: p::Block) -> usize {
    (LATE_WINDOW_NS / block.ns()) as usize
}
const SPEECH_LEAD_NS: i64 = 400_000_000;
const SPEECH_TAIL_NS: i64 = 250_000_000;

/// Where a conversion captures and plays.
pub trait VcRoute: Send + Sync {
    /// Mute is applied here by writing silence (no OS gate behind the output).
    fn gates_output(&self) -> bool;
    fn drops_late_blocks(&self) -> bool;
    fn ready_timeout(&self) -> Duration;
    fn input_blocks(&self) -> usize;
    /// The output for `source`; `wait` checks the devices (slow), otherwise the binding only.
    fn bind(&self, source: &Endpoint, wait: bool) -> astarot_audio_routing::Result<Endpoint>;
    fn output(&self, sink: &Endpoint) -> astarot_audio_routing::Result<Box<dyn Output>>;
    fn capture(&self, source: &Endpoint, callbacks: CaptureCallbacks) -> Box<dyn Capture>;
    /// How the converted voice's monitor opens its device.
    fn monitor_factory(&self) -> MonitorFactory;
    /// How old a block may be when its answer is written.
    fn max_age_ns(&self) -> i64 {
        p::MANAGED_MAX_AGE_NS
    }
    /// The clock that stamps the captured audio and tells its age.
    fn now_ns(&self) -> i64 {
        monotonic_ns() as i64
    }
}

/// A chosen output device in place of the managed sink (Windows, [`windows_route.py`]).
///
/// [`windows_route.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/windows_route.py
pub struct DeviceRoute {
    route: WindowsRoute,
    devices: Arc<dyn RouteDevices>,
    monitor: MonitorFactory,
}

impl DeviceRoute {
    pub fn new(output: &str, devices: Arc<dyn RouteDevices>, monitor: MonitorFactory) -> Self {
        Self { route: WindowsRoute::new(output, devices.clone()), devices, monitor }
    }
}

impl VcRoute for DeviceRoute {
    fn gates_output(&self) -> bool {
        WindowsRoute::GATES_OUTPUT
    }
    fn drops_late_blocks(&self) -> bool {
        WindowsRoute::DROPS_LATE_BLOCKS
    }
    fn ready_timeout(&self) -> Duration {
        Duration::from_secs(astarot_audio_routing::windows_route::READY_TIMEOUT_S)
    }
    fn input_blocks(&self) -> usize {
        astarot_audio_routing::windows_route::INPUT_BLOCKS
    }
    fn bind(&self, source: &Endpoint, wait: bool) -> astarot_audio_routing::Result<Endpoint> {
        self.route.bind(source, wait)
    }
    fn output(&self, sink: &Endpoint) -> astarot_audio_routing::Result<Box<dyn Output>> {
        Ok(Box::new(self.route.output(sink)?))
    }
    fn capture(&self, source: &Endpoint, callbacks: CaptureCallbacks) -> Box<dyn Capture> {
        self.devices.capture(source, callbacks)
    }
    fn monitor_factory(&self) -> MonitorFactory {
        self.monitor.clone()
    }
    fn max_age_ns(&self) -> i64 {
        p::DEVICE_MAX_AGE_NS
    }
}

/// The managed VC input on Linux (`_PipeWireRoute`, decision 11): the microphone is captured
/// from PipeWire and the converted voice goes into `astarot.managed.vc`, whose OS gate mutes it, so
/// nothing is silenced here. One block waits for the worker; a second is an overrun.
pub struct ManagedRoute {
    devices: Arc<dyn ManagedVcDevices>,
    monitor: MonitorFactory,
}

impl ManagedRoute {
    pub fn new(devices: Arc<dyn ManagedVcDevices>, monitor: MonitorFactory) -> Self {
        Self { devices, monitor }
    }
}

impl VcRoute for ManagedRoute {
    fn gates_output(&self) -> bool {
        managed_vc::GATES_OUTPUT
    }
    fn drops_late_blocks(&self) -> bool {
        managed_vc::DROPS_LATE_BLOCKS
    }
    fn ready_timeout(&self) -> Duration {
        Duration::from_secs(managed_vc::READY_TIMEOUT_S)
    }
    fn input_blocks(&self) -> usize {
        managed_vc::INPUT_BLOCKS
    }
    fn bind(&self, source: &Endpoint, wait: bool) -> astarot_audio_routing::Result<Endpoint> {
        self.devices.bind(source, wait)
    }
    fn output(&self, sink: &Endpoint) -> astarot_audio_routing::Result<Box<dyn Output>> {
        self.devices.open_output(sink)
    }
    fn capture(&self, source: &Endpoint, callbacks: CaptureCallbacks) -> Box<dyn Capture> {
        self.devices.capture(source, callbacks)
    }
    fn monitor_factory(&self) -> MonitorFactory {
        self.monitor.clone()
    }
    fn now_ns(&self) -> i64 {
        self.devices.now_ns()
    }
}

/// What the owner reports (`VCProcess.health`). `error` and `monitor_error` are the codes the
/// status shows ([`Error::code`], the monitor's code).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Health {
    pub requested: bool,
    pub active: bool,
    pub pending: bool,
    pub stopping: bool,
    pub conversion_verified: bool,
    pub error: Option<String>,
    pub state: String,
    pub converted_blocks: u64,
    pub monitor_error: Option<String>,
    pub round_trip_ms: Option<i64>,
    /// `gpu` or `cpu`, from the worker's ready packet.
    pub device: Option<String>,
    pub latency_ms: Option<i64>,
    /// The session's block, once the worker has confirmed it.
    pub block_ms: Option<i64>,
}

/// Hears the microphone as a conversion captures it (#1563): each piece the capture hands over,
/// 48 kHz mono s16le ([`p::RATE`]), before speech through the conversion takes its place
/// (ADR-007). So it hears the user's own voice, never the speech. It is called on the capture's
/// thread and must return at once. Nothing of what it hears is kept here.
pub type MicrophoneTap = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// Why speech could not go through the conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeakFailure {
    /// No conversion runs (`vc_speech_unavailable`).
    Unavailable,
    /// The caller's own code (its cancellation, its stream's failure), carried back as it was:
    /// the conversion never reads it.
    Caller(String),
}

/// Runs on the conversion worker. Return a guard for the corresponding reply.
pub type MicrophoneFilter = Arc<dyn Fn(&mut [u8], Instant) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> + Send + Sync>;

struct Block {
    captured: Instant,
    microphone: Vec<bool>,
    info: p::Info,
    pcm: Vec<u8>,
    speech: bool,
}

struct State {
    requested: bool,
    active: bool,
    pending: bool,
    verified: bool,
    error: Option<String>,
    state: &'static str,
    device: Option<String>,
    latency_ms: Option<i64>,
    blocks: u64,
    monitor_error: Option<String>,
    rounds: VecDeque<i64>,
    late: VecDeque<bool>,
    partial: Vec<u8>,
    remainder: Vec<u8>,
    first: i64,
    last: i64,
    /// The last block's start: the next one starts later.
    block_start: i64,
    sequence: u64,
    sent: u64,
    speech: VecDeque<u8>,
    speech_open: bool,
    speech_part: bool,
    microphone: Vec<bool>,
    direct_suppressed: bool,
    queue: VecDeque<Block>,
    capture: Option<Arc<Mutex<Box<dyn Capture>>>>,
    thread: Option<thread::JoinHandle<()>>,
    finished: bool,
    cleanup_ok: bool,
}

struct MonitorState {
    muted: bool,
    after_ns: i64,
    tee: Option<MonitorTee>,
    retiring: bool,
    sink: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    monitor: Mutex<MonitorState>,
    token: CancelToken,
    route: Arc<dyn VcRoute>,
    monitor_choice: Option<MonitorSpec>,
    worker: PathBuf,
    args: Vec<String>,
    session: String,
    /// The session's block: set at the start when the start chose one, otherwise from the
    /// worker's `ready` (`--block-ms auto`, #531). The capture starts only after `ready`.
    block: OnceLock<p::Block>,
    /// Who hears the microphone as it is captured ([`VcProcess::set_microphone_tap`]).
    tap: Mutex<Option<MicrophoneTap>>,
    filter: Mutex<Option<MicrophoneFilter>>,
    /// The converted voice's volume ([`VcProcess::set_output_volume`]).
    volume: Mutex<Option<VolumeLevel>>,
    /// How long after worker cleanup begins a slow-exiting worker may take to go before
    /// `vc_cleanup_failed` (#1949).
    end_check_limit: Duration,
    /// For tests: while true, the worker is reported as still alive after [`WorkerPipe::end`],
    /// simulating slow Windows DirectML teardown (#1949). None in the app.
    slow_end: Option<Arc<AtomicBool>>,
}

impl Shared {
    fn block(&self) -> p::Block {
        *self.block.get().expect("the block is known before the capture starts")
    }

    fn late_window(&self) -> usize {
        late_window(self.block())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn median_ms(values: &VecDeque<i64>) -> Option<i64> {
    if values.is_empty() {
        return None;
    }
    let mut ordered: Vec<i64> = values.iter().copied().collect();
    ordered.sort_unstable();
    Some((ordered[ordered.len() / 2] as f64 / 1e6).round() as i64)
}

/// The conversion's own session id: 32 hex digits.
fn new_session() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The checked options of an RVC start (`start_options('converted', ...)` with engine `rvc`).
/// `device` (`auto`), `threads` (0: the worker's choice), `highpass` (true) and `block_ms`
/// ([`DEFAULT_BLOCK_MS`]: the worker's choice) may be left out.
pub fn rvc_options(options: &Value) -> error::Result<(RvcOptions, String)> {
    let invalid = || Error::new(Code::VcOptionsInvalid);
    let object = options.as_object().ok_or_else(invalid)?;
    const REQUIRED: [&str; 6] = ["engine", "index", "index_rate", "model", "pitch", "runtime"];
    const OPTIONAL: [&str; 7] = ["device", "threads", "highpass", "block_ms", "protect", "filter_radius", "rms_mix_rate"];
    if !REQUIRED.iter().all(|key| object.contains_key(*key)) || object.keys().any(|key| !REQUIRED.contains(&key.as_str()) && !OPTIONAL.contains(&key.as_str())) || object["engine"] != "rvc" {
        return Err(invalid());
    }
    let device = match object.get("device") {
        None => "auto".to_owned(),
        Some(Value::String(device)) if DEVICES.contains(&device.as_str()) => device.clone(),
        Some(_) => return Err(invalid()),
    };
    let threads = match object.get("threads") {
        None => 0,
        Some(value) => value.as_u64().filter(|n| value.is_u64() && *n <= u64::from(MAX_THREADS)).ok_or_else(invalid)? as u32,
    };
    let highpass = match object.get("highpass") {
        None => true,
        Some(Value::Bool(on)) => *on,
        Some(_) => return Err(invalid()),
    };
    // 0 (`AUTO_BLOCK_MS`): the worker chooses (#531).
    let block_ms = match object.get("block_ms") {
        None => DEFAULT_BLOCK_MS,
        Some(value) if value.is_u64() && value.as_u64() == Some(u64::from(AUTO_BLOCK_MS)) => AUTO_BLOCK_MS,
        Some(value) => value.as_u64().filter(|_| value.is_u64()).and_then(|ms| u32::try_from(ms).ok()).and_then(p::Block::from_ms).ok_or_else(invalid)?.ms(),
    };
    let text = |key: &str| -> error::Result<String> {
        let value = object[key].as_str().ok_or_else(invalid)?;
        if value.chars().count() > 4096 || value.chars().any(|c| (c as u32) < 32) {
            return Err(invalid());
        }
        Ok(value.to_owned())
    };
    let (runtime, model, index) = (text("runtime")?, text("model")?, text("index")?);
    let pitch = object["pitch"].as_i64().filter(|p| object["pitch"].is_i64() && (-24..=24).contains(p)).ok_or_else(invalid)?;
    let protect = object.get("protect").map_or(Some(0.5), Value::as_f64).filter(|n| (0.0..=0.5).contains(n)).ok_or_else(invalid)?;
    let filter_radius = object.get("filter_radius").map_or(Some(0), Value::as_u64).filter(|n| *n <= 7).ok_or_else(invalid)? as u8;
    let rms_mix_rate = object.get("rms_mix_rate").map_or(Some(1.0), Value::as_f64).filter(|n| (0.0..=1.0).contains(n)).ok_or_else(invalid)?;
    let rate = &object["index_rate"];
    let index_rate = rate.as_f64().filter(|r| rate.is_number() && r.is_finite() && (0.0..=1.0).contains(r)).ok_or_else(invalid)?;
    if runtime.trim().is_empty() || !model.to_lowercase().ends_with(".pth") || (!index.is_empty() && !index.to_lowercase().ends_with(".index")) || (index_rate != 0.0 && index.is_empty()) {
        return Err(invalid());
    }
    let rate = rate_text(index_rate, !rate.is_f64());
    Ok((RvcOptions { runtime: PathBuf::from(runtime), directml: None, model: PathBuf::from(model), index, pitch, index_rate, protect, filter_radius, rms_mix_rate, device, threads, highpass, block_ms, block_cache: None }, rate))
}

fn resolve(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok().map(|path| PathBuf::from(without_verbatim_prefix(&path.to_string_lossy())))
}

/// Windows' canonical form starts with `\\?\`, which the worker does not need. A share (a NAS,
/// or a mapped drive, which canonicalizes to its share) is `\\?\UNC\server\share\...`: it goes
/// back to `\\server\share\...`, as dropping only `\\?\` would leave the relative path
/// `UNC\server\...`.
fn without_verbatim_prefix(text: &str) -> String {
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(text).to_owned()
}

/// A checked RVC start: the worker, its arguments and session, and the block (`None` when the
/// worker chooses it and says so in `ready`).
#[derive(Debug, Clone)]
pub struct PreparedRvc {
    pub worker: PathBuf,
    pub args: Vec<String>,
    pub session: String,
    pub block: Option<p::Block>,
}

/// Check the files before anything starts (`RVCProcess.__init__`): the worker, the runtime the
/// worker loads and the user's model and index. `directml` is the `lib/` of the app's DirectML
/// runtime when it is set up ([`crate::runtime::directml_libraries`]): the worker is told where
/// it is, and DirectML cannot be chosen without it.
pub fn prepare_rvc(options: &Value, worker: &Path, directml: Option<&Path>) -> error::Result<PreparedRvc> {
    let (mut options, rate) = rvc_options(options)?;
    if !worker.is_file() {
        return Err(Code::VcEngineUnavailable.into());
    }
    let missing = || Error::new(Code::VcRuntimeMissing);
    options.runtime = resolve(&options.runtime).unwrap_or(options.runtime);
    options.model = resolve(&options.model).filter(|p| p.is_file()).ok_or_else(missing)?;
    if !options.index.is_empty() {
        options.index = resolve(Path::new(&options.index)).filter(|p| p.is_file()).ok_or_else(missing)?.to_string_lossy().into_owned();
    }
    if !runtime_complete(&options.runtime) {
        return Err(missing());
    }
    options.directml = directml.map(Path::to_path_buf);
    // Beside the runtime folder: it outlives a runtime set up again.
    options.block_cache = options.runtime.parent().map(|folder| folder.join(BLOCK_CACHE_FILE));
    if options.device == "directml" && options.directml.is_none() {
        return Err(Code::VcDirectmlMissing.into());
    }
    let session = new_session();
    let args = arguments(&options, &rate, &session);
    let block = match options.block_ms {
        AUTO_BLOCK_MS => None,
        ms => Some(p::Block::from_ms(ms).ok_or(Error::new(Code::VcOptionsInvalid))?),
    };
    Ok(PreparedRvc { worker: worker.to_path_buf(), args, session, block })
}

/// A started conversion is single use: start once, stop, close.
pub struct VcProcess {
    shared: Arc<Shared>,
}

impl VcProcess {
    /// A conversion of the microphone on `route`, after [`prepare_rvc`]'s checks.
    pub fn rvc(options: &Value, worker: &Path, directml: Option<&Path>, route: Arc<dyn VcRoute>, monitor: Option<MonitorSpec>) -> error::Result<Self> {
        let PreparedRvc { worker, args, session, block } = prepare_rvc(options, worker, directml)?;
        Ok(Self::with(worker, args, session, route, monitor, block))
    }

    /// Configures a shorter end-check limit and an optional slow-exit hold for tests (#1949).
    /// Must be called before [`Self::start`].
    pub fn with_end_check_for_test(mut self, limit: Duration, slow_end: Option<Arc<AtomicBool>>) -> Self {
        let shared = Arc::get_mut(&mut self.shared).expect("configured before start");
        shared.end_check_limit = limit;
        shared.slow_end = slow_end;
        self
    }

    /// `block`: `None` when the worker chooses it and says so in `ready`.
    fn with(worker: PathBuf, args: Vec<String>, session: String, route: Arc<dyn VcRoute>, monitor_choice: Option<MonitorSpec>, block: Option<p::Block>) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    requested: false,
                    active: false,
                    pending: false,
                    verified: false,
                    error: None,
                    state: "off",
                    device: None,
                    latency_ms: None,
                    blocks: 0,
                    monitor_error: None,
                    rounds: VecDeque::new(),
                    late: VecDeque::new(),
                    partial: Vec::new(),
                    remainder: Vec::new(),
                    first: 0,
                    last: 0,
                    block_start: 0,
                    sequence: 0,
                    sent: 0,
                    speech: VecDeque::new(),
                    speech_open: false,
                    speech_part: false,
                    microphone: Vec::new(),
                    direct_suppressed: false,
                    queue: VecDeque::new(),
                    capture: None,
                    thread: None,
                    finished: false,
                    cleanup_ok: true,
                }),
                changed: Condvar::new(),
                monitor: Mutex::new(MonitorState { muted: true, after_ns: 0, tee: None, retiring: false, sink: None }),
                token: CancelToken::default(),
                route,
                monitor_choice,
                worker,
                args,
                session,
                block: block.map(OnceLock::from).unwrap_or_default(),
                tap: Mutex::new(None),
                filter: Mutex::new(None),
                volume: Mutex::new(None),
                end_check_limit: END_CHECK_LIMIT,
                slow_end: None,
            }),
        }
    }

    /// Start capturing `source` and converting. Single use.
    pub fn start(&self, source: Endpoint) -> error::Result<()> {
        let mut state = lock(&self.shared.state);
        if state.thread.is_some() || self.shared.token.is_set() {
            return Err(Code::VcSingleUse.into());
        }
        state.requested = true;
        state.pending = true;
        state.state = "preparing";
        let shared = self.shared.clone();
        let handle = thread::Builder::new()
            .name("astarot-vc".into())
            .spawn(move || run(&shared, &source))
            .map_err(|error| Error::caused(Code::VcStartFailed, DiagnosticCause::io("voice_conversion.session", "thread_spawn_failed", &error)))?;
        state.thread = Some(handle);
        Ok(())
    }

    /// Ask to stop; never waits.
    pub fn stop(&self) {
        stop(&self.shared);
    }

    /// Stop and wait up to `timeout` for the session to end and clean up.
    pub fn close(&self, timeout: Duration) -> bool {
        self.stop();
        let deadline = std::time::Instant::now() + timeout;
        let mut state = lock(&self.shared.state);
        while state.thread.is_some() && !state.finished {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.shared.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        if let Some(handle) = state.thread.take() {
            drop(state);
            let _ = handle.join();
            let mut state = lock(&self.shared.state);
            let ok = state.cleanup_ok;
            state.thread = None;
            return ok;
        }
        state.cleanup_ok
    }

    /// True once the session has ended without confirming its worker's end
    /// (`vc_cleanup_failed`): [`Self::close`] says false from then on.
    pub fn cleanup_failed(&self) -> bool {
        let state = lock(&self.shared.state);
        state.finished && !state.cleanup_ok
    }

    pub fn health(&self) -> Health {
        let state = lock(&self.shared.state);
        Health {
            requested: state.requested,
            active: state.active,
            pending: state.pending,
            stopping: state.thread.is_some() && !state.finished && !state.requested,
            conversion_verified: state.verified,
            error: state.error.clone(),
            state: state.state.to_owned(),
            converted_blocks: state.blocks,
            monitor_error: state.monitor_error.clone(),
            round_trip_ms: median_ms(&state.rounds),
            device: state.device.clone(),
            latency_ms: state.latency_ms,
            // Known once the worker's ready packet has confirmed or chosen it.
            block_ms: state.device.as_ref().and(self.shared.block.get()).map(|block| i64::from(block.ms())),
        }
    }

    /// Mute intent of the route; with a device route, the output is silenced here.
    pub fn set_monitor_muted(&self, muted: bool) {
        let mut monitor = lock(&self.shared.monitor);
        // Every control is a boundary: never reuse a cancelled monitor or its queue.
        monitor.muted = muted;
        monitor.after_ns = self.shared.route.now_ns();
        if let Some(tee) = &monitor.tee {
            tee.close(false);
            monitor.retiring = true;
        }
    }

    /// Silence the microphone's blocks only; converted speech still plays (ADR-007).
    pub fn set_direct_suppressed(&self, suppressed: bool) {
        lock(&self.shared.state).direct_suppressed = suppressed;
    }

    /// Who hears the microphone while this session captures it (`None`: nobody). Proxy
    /// conversation hears the user's voice this way instead of opening a second capture of the
    /// microphone (#1563).
    pub fn set_microphone_tap(&self, tap: Option<MicrophoneTap>) {
        *lock(&self.shared.tap) = tap;
    }

    /// Where the converted voice's volume is read, once for each block (#1835, decision 2 (a) of
    /// 2026-12-04). The output and its monitor hear the voice at it, speech through the
    /// conversion too. Without it, the voice plays as the worker made it.
    pub fn set_output_volume(&self, volume: VolumeLevel) {
        *lock(&self.shared.volume) = Some(volume);
    }

    /// True while a conversion runs that speech can be sent through.
    pub fn speaking_available(&self) -> bool {
        lock(&self.shared.state).active && !self.shared.token.is_set()
    }

    fn speech_check(&self, check: &dyn Fn() -> Result<(), String>) -> Result<(), SpeakFailure> {
        check().map_err(SpeakFailure::Caller)?;
        let state = lock(&self.shared.state);
        if self.shared.token.is_set() || !state.active {
            return Err(SpeakFailure::Unavailable);
        }
        Ok(())
    }

    /// Send speech (48 kHz mono s16le chunks) to be converted in place of the microphone, in
    /// real time: at most 0.4 s ahead of what plays. Returns once all of it had time to play.
    pub fn speak(
        &self,
        chunks: &mut dyn Iterator<Item = Result<Vec<u8>, String>>,
        check: &dyn Fn() -> Result<(), String>,
        on_first_audio: &mut dyn FnMut(i64, u32) -> Result<(), String>,
    ) -> Result<(), SpeakFailure> {
        let mut start: Option<i64> = None;
        let mut sent_ns: i64 = 0;
        let result = (|| -> Result<(), SpeakFailure> {
            let mut send = |chunk: &[u8], start: &mut Option<i64>, sent_ns: &mut i64| -> Result<(), SpeakFailure> {
                let begun = *start.get_or_insert_with(|| monotonic_ns() as i64);
                while monotonic_ns() as i64 - begun < *sent_ns - SPEECH_LEAD_NS {
                    self.speech_check(check)?;
                    thread::sleep(Duration::from_millis(10));
                }
                self.speech_check(check)?;
                self.speech_chunk(chunk);
                if *sent_ns == 0 {
                    on_first_audio(monotonic_ns() as i64, p::RATE).map_err(SpeakFailure::Caller)?;
                }
                *sent_ns += chunk.len() as i64 * 1_000_000_000 / (2 * i64::from(p::RATE));
                Ok(())
            };
            let mut pending: Vec<u8> = Vec::new();
            for chunk in chunks {
                self.speech_check(check)?;
                pending.extend(chunk.map_err(SpeakFailure::Caller)?);
                while pending.len() >= SPEECH_FRAME {
                    let frame: Vec<u8> = pending.drain(..SPEECH_FRAME).collect();
                    send(&frame, &mut start, &mut sent_ns)?;
                }
            }
            if pending.len() >= 2 {
                let whole = pending.len() - pending.len() % 2;
                send(&pending[..whole], &mut start, &mut sent_ns)?;
            }
            lock(&self.shared.state).speech_open = false;
            while let Some(begun) = start {
                if monotonic_ns() as i64 - begun >= sent_ns + SPEECH_TAIL_NS {
                    break;
                }
                self.speech_check(check)?;
                thread::sleep(Duration::from_millis(10));
            }
            Ok(())
        })();
        if result.is_err() {
            let mut state = lock(&self.shared.state);
            state.speech.clear();
            state.speech_open = false;
        }
        result
    }

    /// Converted speech to come; dropped when it would overflow.
    fn speech_chunk(&self, pcm: &[u8]) -> bool {
        let mut state = lock(&self.shared.state);
        if !state.requested || state.speech.len() + pcm.len() > SPEECH_LIMIT {
            return false;
        }
        state.speech.extend(pcm);
        state.speech_open = true;
        true
    }

    /// Process microphone parts on the worker before conversion.
    pub fn set_microphone_filter(&self, filter: MicrophoneFilter) {
        *lock(&self.shared.filter) = Some(filter);
    }

    /// The capture callback: microphone audio of any length.
    pub fn offer_audio(&self, pcm: &[u8]) -> bool {
        audio(&self.shared, pcm)
    }
}

impl Drop for VcProcess {
    fn drop(&mut self) {
        stop(&self.shared);
    }
}

fn stop(shared: &Shared) {
    let capture = {
        let mut state = lock(&shared.state);
        state.requested = false;
        state.active = false;
        state.verified = false;
        shared.token.cancel();
        state.partial.clear();
        shared.changed.notify_all();
        state.capture.clone()
    };
    if let Some(capture) = capture
        && let Ok(capture) = capture.try_lock()
    {
        capture.request_stop();
    }
}

/// Ends the session with `error`, unless it was stopped first. Why it failed, when the code alone
/// does not say, goes to the diagnostic log.
fn fail(shared: &Shared, error: &Error) {
    let failed = {
        let mut state = lock(&shared.state);
        let failed = !shared.token.is_set();
        if failed {
            state.error = Some(error.code().to_owned());
            state.state = "failed";
        }
        failed
    };
    if failed {
        error::log_cause(error);
    }
    stop(shared);
}

fn too_late(state: &mut State, late: bool, window: usize) -> bool {
    state.late.push_back(late);
    while state.late.len() > window {
        state.late.pop_front();
    }
    state.late.iter().filter(|&&late| late).count() > window / 2
}

/// Capture thread: cut the audio into 20 ms parts and the parts into the session's blocks.
fn audio(shared: &Shared, pcm: &[u8]) -> bool {
    // The microphone as it was captured, before speech takes its place below.
    let tap = lock(&shared.tap).clone();
    if let Some(tap) = tap
        && !shared.token.is_set()
    {
        tap(pcm);
    }
    let mut fault = None;
    {
        let mut state = lock(&shared.state);
        if !state.requested || shared.token.is_set() {
            return false;
        }
        state.remainder.extend_from_slice(pcm);
        // The last sample arrived now. A capture can hand over several parts at once (PipeWire
        // in quanta of its own), so each part is stamped back from now by what came after it:
        // a block that ended as it arrived is never stamped as ending in the future.
        let arrived = shared.route.now_ns();
        while state.remainder.len() >= PART {
            let part: Vec<u8> = state.remainder.drain(..PART).collect();
            // A part is stamped with when it began.
            let after = state.remainder.len() as i64 * 1_000_000_000 / (2 * i64::from(p::RATE));
            let stamp = (arrived - after - PART_NS).max(state.last + 1);
            state.last = stamp;
            if state.partial.is_empty() {
                state.first = stamp;
            }
            let mic = state.speech.is_empty() && !state.speech_open;
            state.microphone.push(mic);
            let part = if !mic {
                // Speech replaces the microphone part for part; underrun inside an utterance
                // is silence, never the microphone.
                let take = state.speech.len().min(PART);
                let mut speech: Vec<u8> = state.speech.drain(..take).collect();
                speech.resize(PART, 0);
                state.speech_part = true;
                speech
            } else {
                part
            };
            state.partial.extend_from_slice(&part);
            if state.partial.len() == shared.block().pcm_bytes() {
                // The block ends no later than its last part arrived. Its first part can have
                // been handed over later after it began than this one (WASAPI read every 10 ms,
                // then two packets at once): stamped from that part alone, the block would end
                // in the future, which is refused as vc_block_expired.
                let start = state.first.min(arrived - after - shared.block().ns()).max(state.block_start + 1);
                state.block_start = start;
                let info = match p::input_info(&shared.session, state.sequence, start, shared.block()) {
                    Ok(mut info) => {
                        info.insert("pcm_bytes".into(), json!(shared.block().pcm_bytes()));
                        info
                    }
                    Err(error) => {
                        fault = Some(error);
                        break;
                    }
                };
                let speech = std::mem::replace(&mut state.speech_part, false);
                let captured = Instant::now().checked_sub(Duration::from_nanos((arrived-start).max(0) as u64)).unwrap_or_else(Instant::now);
                let block = Block { captured, microphone: std::mem::take(&mut state.microphone), info, pcm: std::mem::take(&mut state.partial), speech };
                if state.queue.len() < shared.route.input_blocks() {
                    state.queue.push_back(block);
                } else if !shared.route.drops_late_blocks() {
                    fault = Some(Code::VcCaptureOverrun.into());
                    break;
                } else {
                    state.queue.pop_front();
                    state.queue.push_back(block);
                    if too_late(&mut state, true, shared.late_window()) {
                        fault = Some(Code::VcCaptureOverrun.into());
                        break;
                    }
                }
                state.sequence += 1;
                shared.changed.notify_all();
            }
        }
    }
    if let Some(error) = fault {
        fail(shared, &error);
        return false;
    }
    true
}

/// Device route: this block as the worker's next one, or `None` when it came too late.
fn next_block(shared: &Shared, info: p::Info) -> error::Result<Option<p::Info>> {
    let mut state = lock(&shared.state);
    let end = info.get("end_ns").and_then(Value::as_i64).unwrap_or(0);
    let age = shared.route.now_ns() - end;
    let late = age > LATE_NS;
    if too_late(&mut state, late, shared.late_window()) {
        return Err(Code::VcCaptureOverrun.into());
    }
    if late {
        return Ok(None);
    }
    let mut info = info;
    info.insert("sequence".into(), json!(state.sent));
    state.sent += 1;
    Ok(Some(info))
}

/// The write's token: the session's cancellation and the block's freshness.
struct Deadline<'a> {
    token: &'a CancelToken,
    route: &'a dyn VcRoute,
    end_ns: i64,
    max_age_ns: i64,
}

impl Deadline<'_> {
    fn fresh(&self) -> error::Result<()> {
        if self.token.is_set() {
            return Err(astarot_audio_routing::Code::Cancelled.into());
        }
        p::require_fresh(self.end_ns, self.route.now_ns(), self.max_age_ns)
    }
}

impl PlaybackToken for Deadline<'_> {
    fn check(&self) -> astarot_audio_routing::Result<()> {
        self.token.check()?;
        self.fresh().map_err(Error::into_speech)
    }
    fn is_set(&self) -> bool {
        self.token.is_set()
    }
    fn wait(&self, timeout: Duration) -> bool {
        self.token.wait(timeout)
    }
    fn begin_playback(&self) -> astarot_audio_routing::Result<()> {
        self.check()
    }
}

fn audible(shared: &Shared, converted: Vec<u8>, speech: bool) -> Vec<u8> {
    if lock(&shared.state).direct_suppressed && !speech {
        return vec![0; converted.len()];
    }
    if !shared.route.gates_output() {
        return converted;
    }
    if lock(&shared.monitor).muted {
        vec![0; converted.len()]
    } else {
        converted
    }
}

/// `audible` at the volume asked for now ([`VcProcess::set_output_volume`]): what the output and
/// its monitor are given.
fn leveled(shared: &Shared, stage: &mut VolumeStage, audible: Vec<u8>) -> Vec<u8> {
    // Read outside the lock: the reader may take locks of its own.
    let volume = lock(&shared.volume).clone();
    let percent = volume.map_or(UNITY, |volume| volume());
    let changed = match stage.apply(&audible, 1, percent) {
        Cow::Owned(pcm) => Some(pcm),
        Cow::Borrowed(_) => None,
    };
    changed.unwrap_or(audible)
}

fn offer_monitor(shared: &Arc<Shared>, converted: &[u8], start_ns: i64) {
    let mut monitor = lock(&shared.monitor);
    if monitor.muted || start_ns < monitor.after_ns {
        return;
    }
    if monitor.retiring {
        // Never wait for a device on the conversion path.
        if !monitor.tee.as_ref().is_none_or(|tee| tee.join(Duration::ZERO)) {
            return;
        }
        monitor.tee = None;
        monitor.retiring = false;
    }
    if monitor.tee.is_none() {
        let (Some(choice), Some(sink)) = (&shared.monitor_choice, monitor.sink.clone()) else { return };
        let failed = Arc::downgrade(shared);
        let ready = Arc::downgrade(shared);
        let options = MonitorOptions {
            exclude: vec![sink],
            factory: shared.route.monitor_factory(),
            on_error: Some(Arc::new(move |code: &str| {
                if let Some(shared) = failed.upgrade() {
                    lock(&shared.state).monitor_error = Some(code.to_owned());
                }
            })),
            on_ready: Some(Arc::new(move || {
                if let Some(shared) = ready.upgrade() {
                    lock(&shared.state).monitor_error = None;
                }
            })),
            max_buffer_ms: 500,
        };
        monitor.tee = Some(MonitorTee::new(&choice.device, choice.volume, options));
    }
    if let Some(tee) = &monitor.tee {
        tee.offer(converted, p::RATE, 1);
    }
}

/// `_capture_failed`: how a capture's failure ends the conversion. One of the capture's fixed
/// codes is shown as it is, as Python showed it (the settings explain some of them); a code it
/// does not know, or its generic `asr_capture_failed`, is `vc_capture_failed`. A conversion's own
/// code ([`Group::Conversion`]) is kept. The code is what the capture said, read back against the
/// route's table of codes.
fn capture_failure(code: &str) -> Error {
    use astarot_audio_routing::Code as Route;
    match Route::from_wire(code) {
        Some(own) if own.group() == Group::Conversion => own.into(),
        _ => match Route::from_wire(astarot_audio_routing::windows_route::capture_code(code)) {
            Some(Route::AsrCaptureFailed) | None => Code::VcCaptureFailed.into(),
            Some(known) => known.into(),
        },
    }
}

/// How an output's failure ends the conversion: a code of the conversion, the source bridge or
/// the output is shown as it is; any other is `vc_worker_failed`, with the output's own code left
/// in the diagnostic log.
fn code_of(error: astarot_audio_routing::Error) -> Error {
    match error.group() {
        Group::Conversion | Group::SourceBridge | Group::Output => error.into(),
        Group::Capture | Group::Other => {
            astarot_audio_routing::report::shown_as("voice_conversion.output", Code::VcWorkerFailed.as_str(), &error);
            Code::VcWorkerFailed.into()
        }
    }
}

fn run(shared: &Arc<Shared>, source: &Endpoint) {
    let mut worker: Option<WorkerPipe> = None;
    let mut output: Option<Box<dyn Output>> = None;
    let result = session(shared, source, &mut worker, &mut output);
    if let Err(error) = result {
        fail(shared, &error);
    }
    stop(shared);
    let mut cleanup_ok = true;
    let capture = lock(&shared.state).capture.take();
    if let Some(capture) = capture {
        lock(&capture).stop();
    }
    if let Some(mut output) = output {
        let _ = output.close(false, &shared.token);
    }
    {
        // After the output. The monitor's own thread reaps its device; a slow monitor never
        // marks the conversion's cleanup as incomplete.
        let tee = {
            let mut monitor = lock(&shared.monitor);
            monitor.muted = true;
            monitor.tee.take()
        };
        if let Some(tee) = tee {
            tee.close(false);
            tee.join(Duration::from_millis(1500));
        }
    }
    if let Some(mut worker) = worker {
        let deadline = Instant::now() + shared.end_check_limit;
        let held = || shared.slow_end.as_ref().is_some_and(|flag| flag.load(Ordering::SeqCst));
        cleanup_ok = worker.end() && !held();
        if !cleanup_ok {
            // A worker tearing down GPU/DirectML resources on Windows can take longer than the
            // initial kill wait (#1949). Keep this thread in `stopping` while polling `try_wait`
            // up to `end_check_limit` so `stop()` stays non-blocking and `close(timeout)` stays
            // bounded by the caller's timeout.
            cleanup_ok = wait_worker_gone(&mut worker, deadline, &held);
        }
        if !cleanup_ok {
            error::log_cause(&Error::caused(
                Code::VcCleanupFailed,
                DiagnosticCause::new("voice_conversion.cleanup", "worker_not_gone_by_limit"),
            ));
        }
    }
    let mut state = lock(&shared.state);
    if !cleanup_ok {
        state.cleanup_ok = false;
        state.error = Some(state.error.clone().unwrap_or_else(|| Code::VcCleanupFailed.as_str().into()));
    }
    state.pending = false;
    state.state = if state.error.is_some() { "failed" } else { "stopped" };
    state.queue.clear();
    state.finished = true;
    shared.changed.notify_all();
}

fn wait_worker_gone(worker: &mut WorkerPipe, deadline: Instant, held: &dyn Fn() -> bool) -> bool {
    loop {
        if worker.exited() && !held() {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        thread::sleep(END_CHECK_EVERY.min(left));
    }
}

fn cancelled(shared: &Shared) -> error::Result<()> {
    if shared.token.is_set() {
        Err(astarot_audio_routing::Code::Cancelled.into())
    } else {
        Ok(())
    }
}

fn session(shared: &Arc<Shared>, source: &Endpoint, worker_slot: &mut Option<WorkerPipe>, output_slot: &mut Option<Box<dyn Output>>) -> error::Result<()> {
    let route = &shared.route;
    let sink = route.bind(source, true)?;
    cancelled(shared)?;
    let started = WorkerPipe::start(&shared.worker, &shared.args, None).map_err(|error| Error::caused(Code::VcWorkerFailed, DiagnosticCause::io("voice_conversion.worker", "spawn_failed", &error)))?;
    let worker = worker_slot.insert(started);
    let (info, pcm) = worker.read(route.ready_timeout(), &mut || cancelled(shared))?;
    // A start that left the block to the worker learns it here (`--block-ms auto`, #531); the
    // rest of the packet is checked against it as against a block the start chose.
    let block = shared.block.get().copied().or_else(|| p::ready_block(&info)).unwrap_or_default();
    let (device, latency) = p::require_ready(&info, &pcm, &shared.session, block)?;
    let _ = shared.block.set(block);
    {
        let mut state = lock(&shared.state);
        state.device = Some(device.to_owned());
        state.latency_ms = Some(latency);
    }
    cancelled(shared)?;
    if route.bind(source, true)? != sink {
        return Err(Code::VcSinkChanged.into());
    }
    let output = output_slot.insert(route.output(&sink)?);
    lock(&shared.monitor).sink = Some(sink.name.clone());
    cancelled(shared)?;
    let (audio_to, errors_to) = (Arc::downgrade(shared), Arc::downgrade(shared));
    let callbacks = CaptureCallbacks {
        on_audio: Box::new(move |pcm| audio_to.upgrade().is_some_and(|shared| audio(&shared, pcm))),
        on_error: Box::new(move |code| {
            if let Some(shared) = errors_to.upgrade() {
                fail(&shared, &capture_failure(code));
            }
        }),
    };
    let capture = Arc::new(Mutex::new(route.capture(source, callbacks)));
    {
        let mut state = lock(&shared.state);
        state.capture = Some(capture.clone());
        if shared.token.is_set() {
            lock(&capture).request_stop();
        }
    }
    cancelled(shared)?;
    lock(&capture).start().map_err(|error| capture_failure(error.code()))?;
    {
        let mut state = lock(&shared.state);
        cancelled(shared)?;
        state.active = true;
        state.pending = false;
        state.state = "ready";
    }
    let check_binding = || -> error::Result<()> {
        if route.bind(source, false)? != sink {
            return Err(Code::VcSinkChanged.into());
        }
        Ok(())
    };
    let mut volume = VolumeStage::new(p::RATE);
    loop {
        cancelled(shared)?;
        if worker.exited() {
            return Err(Code::VcWorkerEof.into());
        }
        check_binding()?;
        let block = {
            let mut state = lock(&shared.state);
            if state.queue.is_empty() {
                state = shared.changed.wait_timeout(state, Duration::from_millis(20)).unwrap_or_else(|e| e.into_inner()).0;
            }
            state.queue.pop_front()
        };
        let Some(Block { info, mut pcm, speech, captured, microphone }) = block else { continue };
        let info = if route.drops_late_blocks() {
            match next_block(shared, info)? {
                Some(info) => info,
                None => continue,
            }
        } else {
            info
        };
        let end_ns = info.get("end_ns").and_then(Value::as_i64).unwrap_or(0);
        let start_ns = info.get("start_ns").and_then(Value::as_i64).unwrap_or(0);
        let deadline = Deadline { token: &shared.token, route: route.as_ref(), end_ns, max_age_ns: route.max_age_ns() };
        let fresh = || -> error::Result<()> {
            deadline.fresh()?;
            check_binding()
        };
        fresh()?;
        let mut guards = Vec::new();
        if let Some(filter) = lock(&shared.filter).clone() {
            for (part, mic) in pcm.chunks_exact_mut(PART).zip(microphone) {
                if mic && let Some(guard) = filter(part, captured) {
                    guards.push(guard);
                }
            }
            fresh()?;
        }
        let sent_at = monotonic_ns() as i64;
        let mut wire_info = info.clone();
        wire_info.remove("pcm_bytes");
        worker.send(p::encode_packet(&wire_info, &pcm)?)?;
        let (result, converted) = worker.read(Duration::from_secs(1), &mut || fresh())?;
        {
            let mut state = lock(&shared.state);
            state.rounds.push_back(monotonic_ns() as i64 - sent_at);
            while state.rounds.len() > shared.late_window() {
                state.rounds.pop_front();
            }
        }
        let converted_state = p::require_output(&result, &converted, &info, &pcm, route.now_ns(), route.max_age_ns(), shared.block())?;
        fresh()?;
        let audible = if guards.iter().all(|current| current()) {
            leveled(shared, &mut volume, audible(shared, converted, speech))
        } else {
            vec![0; converted.len()]
        };
        output.write(&audible, &deadline).map_err(code_of)?;
        // Queue only, after the main write: the same block, no added wait.
        offer_monitor(shared, &audible, start_ns);
        fresh()?;
        let mut state = lock(&shared.state);
        cancelled(shared)?;
        if converted_state == "converted" {
            state.verified = true;
            state.blocks += 1;
        }
        state.state = if converted_state == "converted" { "converted" } else { "idle" };
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use astarot_audio_routing::monitor::MonitorSpec;
    use astarot_audio_routing::router::{CancelToken, PlaybackToken};
    use astarot_audio_routing::sync::monotonic_ns;
    use astarot_test_fakes::output::{Played, Recorder};

    use super::{late_window, rvc_options, without_verbatim_prefix, PART};
    use crate::code::Code as Own;
    use crate::protocol::Block;

    #[test]
    fn blocks_are_judged_on_six_seconds_whatever_their_length() {
        // 75 blocks of 80 ms, as before the block could be chosen.
        assert_eq!(late_window(Block::default()), 75);
        assert_eq!(late_window(Block::from_ms(40).unwrap()), 150);
        assert_eq!(late_window(Block::from_ms(200).unwrap()), 30);
    }

    #[test]
    fn a_start_leaves_the_block_to_the_worker_unless_it_chooses_a_length() {
        let base = serde_json::json!({ "engine": "rvc", "runtime": "/r", "model": "/v.pth", "index": "", "pitch": 0, "index_rate": 0 });
        assert_eq!(rvc_options(&base).unwrap().0.block_ms, crate::worker::AUTO_BLOCK_MS);
        let mut chosen = base.clone();
        chosen["block_ms"] = serde_json::json!(120);
        assert_eq!(rvc_options(&chosen).unwrap().0.block_ms, 120);
        // Every block holds whole 20 ms capture parts.
        for ms in [20, 40, 120, 200] {
            assert_eq!(Block::from_ms(ms).unwrap().pcm_bytes() % PART, 0, "{ms}");
        }
    }

    #[test]
    fn a_share_keeps_its_double_backslash_and_a_drive_loses_the_verbatim_prefix() {
        assert_eq!(without_verbatim_prefix(r"\\?\UNC\nas\voices\model.pth"), r"\\nas\voices\model.pth");
        assert_eq!(without_verbatim_prefix(r"\\?\C:\voices\model.pth"), r"C:\voices\model.pth");
        assert_eq!(without_verbatim_prefix("/home/user/voices/model.pth"), "/home/user/voices/model.pth");
    }

    /// A route whose sink cannot be found: a session fails at once, without a worker. With
    /// `gates`, mute is written as silence here, as on a device route. With `drops`, a full queue
    /// of eight blocks loses its oldest, as on a device route; without, one block waits, as on the
    /// managed route. The monitor's devices record what they are given in `monitors`, with the
    /// devices they were told to leave out, or fail to open while `monitor_fails` is set.
    struct Unbound {
        gates: bool,
        drops: bool,
        monitors: Monitors,
        monitor_fails: Arc<AtomicBool>,
    }

    type Monitors = Arc<Mutex<Vec<(Vec<String>, Arc<Mutex<Played>>)>>>;

    fn unbound() -> Unbound {
        Unbound { gates: false, drops: true, monitors: Arc::default(), monitor_fails: Arc::default() }
    }

    impl super::VcRoute for Unbound {
        fn gates_output(&self) -> bool {
            self.gates
        }
        fn drops_late_blocks(&self) -> bool {
            self.drops
        }
        fn ready_timeout(&self) -> std::time::Duration {
            std::time::Duration::from_millis(100)
        }
        fn input_blocks(&self) -> usize {
            if self.drops {
                8
            } else {
                1
            }
        }
        fn bind(&self, _: &astarot_audio_routing::graph::Endpoint, _: bool) -> astarot_audio_routing::Result<astarot_audio_routing::graph::Endpoint> {
            Err(astarot_audio_routing::Code::VcOutputMissing.into())
        }
        fn output(&self, _: &astarot_audio_routing::graph::Endpoint) -> astarot_audio_routing::Result<Box<dyn astarot_audio_routing::router::Output>> {
            Err(astarot_audio_routing::Code::VcOutputMissing.into())
        }
        fn capture(&self, _: &astarot_audio_routing::graph::Endpoint, _: astarot_audio_routing::windows_route::CaptureCallbacks) -> Box<dyn astarot_audio_routing::windows_route::Capture> {
            unreachable!("a session without a sink captures nothing")
        }
        fn monitor_factory(&self) -> astarot_audio_routing::monitor::MonitorFactory {
            let (monitors, fails) = (self.monitors.clone(), self.monitor_fails.clone());
            Arc::new(move |device: &str, rate: u32, channels: u16, exclude: &[String]| {
                if fails.load(Ordering::SeqCst) {
                    return Err(astarot_audio_routing::Error::reported_speech("output_missing"));
                }
                let played = Arc::new(Mutex::new(Played { device: device.into(), rate, channels, ..Played::default() }));
                monitors.lock().unwrap().push((exclude.to_vec(), played.clone()));
                Ok(Box::new(Recorder::new(played)) as Box<dyn astarot_audio_routing::router::Output>)
            })
        }
    }

    fn process(block_ms: u32) -> super::VcProcess {
        on(unbound(), block_ms)
    }

    fn on(route: Unbound, block_ms: u32) -> super::VcProcess {
        with_monitor(route, block_ms, None)
    }

    fn with_monitor(route: Unbound, block_ms: u32, monitor: Option<MonitorSpec>) -> super::VcProcess {
        let session = "0123456789abcdef0123456789abcdef".to_owned();
        super::VcProcess::with("/nonexistent-worker".into(), Vec::new(), session, std::sync::Arc::new(route), monitor, Some(Block::from_ms(block_ms).unwrap()))
    }

    /// The clock the blocks are stamped with, started a while ago, as the app's has been.
    fn clock_running() {
        monotonic_ns();
        std::thread::sleep(Duration::from_millis(100));
    }

    /// The process as a running session sees its capture: requested, nothing started.
    fn requested(block_ms: u32) -> super::VcProcess {
        let process = process(block_ms);
        process.shared.state.lock().unwrap().requested = true;
        process
    }

    fn queued(process: &super::VcProcess) -> Vec<(Vec<u8>, bool)> {
        process.shared.state.lock().unwrap().queue.iter().map(|b| (b.pcm.clone(), b.speech)).collect()
    }

    #[test]
    fn plugin_filter_distinguishes_speech_and_mic_inside_one_block() {
        let process = requested(40);
        assert!(process.speech_chunk(&vec![9; PART]));
        assert!(process.offer_audio(&vec![1; PART]));
        process.shared.state.lock().unwrap().speech_open = false;
        assert!(process.offer_audio(&vec![2; PART]));
        let state = process.shared.state.lock().unwrap();
        assert_eq!(state.queue[0].microphone, [false, true]);
    }

    #[test]
    fn speech_replaces_the_microphone_part_for_part_and_an_underrun_inside_it_is_silence() {
        // `test_vc_speech_through.py`: speech in place of the microphone, a gap inside an
        // utterance as silence, never the microphone, and the microphone again after it.
        let process = requested(40);
        let microphone = vec![7u8; PART];
        // One and a half parts of speech; the utterance is still open.
        assert!(process.speech_chunk(&vec![9u8; PART + PART / 2]));
        assert!(process.offer_audio(&microphone));
        assert!(process.offer_audio(&microphone));
        let blocks = queued(&process);
        assert_eq!(blocks.len(), 1);
        let (pcm, speech) = &blocks[0];
        assert!(speech, "a block that carried speech says so");
        assert!(pcm[..PART + PART / 2].iter().all(|&b| b == 9));
        assert!(pcm[PART + PART / 2..].iter().all(|&b| b == 0), "the rest of the part is silence, not the microphone");
        // Still open with nothing to say: silence.
        assert!(process.offer_audio(&microphone));
        assert!(process.offer_audio(&microphone));
        let (pcm, speech) = &queued(&process)[1];
        assert!(*speech && pcm.iter().all(|&b| b == 0));
        // The utterance ends: the microphone again.
        process.shared.state.lock().unwrap().speech_open = false;
        assert!(process.offer_audio(&microphone));
        assert!(process.offer_audio(&microphone));
        let (pcm, speech) = &queued(&process)[2];
        assert!(!*speech && pcm.iter().all(|&b| b == 7));
    }

    #[test]
    fn speech_waits_only_while_a_session_runs_and_never_beyond_two_seconds() {
        let idle = process(40);
        assert!(!idle.speech_chunk(&[1, 2]), "no session, no speech");
        assert!(!idle.offer_audio(&[0u8; PART]), "no session, no capture");
        let process = requested(40);
        let two_seconds = 2 * 48000 * 2;
        assert!(process.speech_chunk(&vec![1u8; two_seconds - 2]));
        assert!(!process.speech_chunk(&[1u8; 4]), "over the limit");
        assert!(process.speech_chunk(&[1u8; 2]));
    }

    #[test]
    fn the_microphone_is_cut_into_whole_blocks_of_the_sessions_length() {
        // Any length in, blocks of 40 ms out, in order, stamped one after another.
        let process = requested(40);
        let pcm: Vec<u8> = (0..PART * 5).map(|i| (i % 251) as u8).collect();
        for piece in pcm.chunks(1000) {
            assert!(process.offer_audio(piece));
        }
        let blocks = queued(&process);
        assert_eq!(blocks.len(), 2, "five parts make two blocks of two and one part waits");
        assert_eq!(blocks[0].0, pcm[..PART * 2]);
        assert_eq!(blocks[1].0, pcm[PART * 2..PART * 4]);
        let state = process.shared.state.lock().unwrap();
        let starts: Vec<i64> = state.queue.iter().map(|b| b.info["start_ns"].as_i64().unwrap()).collect();
        assert!(starts[1] > starts[0]);
        assert_eq!(state.queue.iter().map(|b| b.info["sequence"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn parts_handed_over_together_are_stamped_back_from_their_arrival() {
        // PipeWire hands the microphone over in quanta of its own (decision 11): a whole block
        // can come in one go. It ended as it arrived, so its end is now, never in the future.
        astarot_audio_routing::sync::monotonic_ns();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let process = requested(40);
        assert!(process.offer_audio(&vec![0u8; PART * 2 + 100]));
        let arrived = astarot_audio_routing::sync::monotonic_ns() as i64;
        let state = process.shared.state.lock().unwrap();
        let block = &state.queue[0];
        let (start, end) = (block.info["start_ns"].as_i64().unwrap(), block.info["end_ns"].as_i64().unwrap());
        assert!(end <= arrived, "the block ends {} ns in the future", end - arrived);
        // 100 bytes (about 1 ms) came after the block.
        assert!(arrived - end >= 1_000_000 && arrived - end < 20_000_000, "{}", arrived - end);
        assert_eq!(end - start, 40_000_000);
        crate::protocol::require_fresh(end, arrived, crate::protocol::MANAGED_MAX_AGE_NS).expect("a block handed over whole is fresh");
    }

    #[test]
    fn a_block_whose_first_part_came_late_ends_when_its_last_part_arrived() {
        // WASAPI is read every 10 ms: a part can be handed over late and the next one at once.
        // Stamped from the late part alone, the block ended about 18 ms in the future and the
        // conversion stopped with vc_block_expired on its second block (#531).
        astarot_audio_routing::sync::monotonic_ns();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let process = requested(40);
        assert!(process.offer_audio(&vec![0u8; PART]));
        std::thread::sleep(std::time::Duration::from_millis(2));
        // The last part, and 100 bytes (about 1 ms) after it.
        assert!(process.offer_audio(&vec![0u8; PART + 100]));
        let arrived = astarot_audio_routing::sync::monotonic_ns() as i64;
        let state = process.shared.state.lock().unwrap();
        let block = &state.queue[0];
        let (start, end) = (block.info["start_ns"].as_i64().unwrap(), block.info["end_ns"].as_i64().unwrap());
        let after = 100 * 1_000_000_000 / 96_000;
        assert!(end <= arrived - after, "the block ends {} ns after the audio that came after it began", end - (arrived - after));
        assert_eq!(end - start, 40_000_000);
        crate::protocol::require_fresh(end, arrived, crate::protocol::DEVICE_MAX_AGE_NS).expect("the block is fresh when it is queued");
    }

    #[test]
    fn a_block_whose_last_part_came_late_is_stamped_from_when_its_first_part_began() {
        // A part handed over late does not move the block's stamps forward: the block's age
        // counts from when its audio began, so a block held up on its way is judged as old as it
        // is.
        clock_running();
        let process = requested(40);
        let before = monotonic_ns() as i64;
        // A part, and 100 bytes (about 1 ms) after it.
        assert!(process.offer_audio(&vec![0u8; PART + 100]));
        let after = monotonic_ns() as i64;
        std::thread::sleep(Duration::from_millis(60));
        assert!(process.offer_audio(&vec![0u8; PART - 100]));
        let start = process.shared.state.lock().unwrap().queue[0].info["start_ns"].as_i64().unwrap();
        // The first part began 20 ms, and the 100 bytes, before it arrived.
        let back = 20_000_000 + 100 * 1_000_000_000 / 96_000;
        assert!((before - back..=after - back).contains(&start), "{} ns off", start - (after - back));
    }

    #[test]
    fn an_output_failure_keeps_a_code_of_the_conversion_the_bridge_or_the_output_only() {
        use astarot_audio_routing::{Code, Error};
        for (error, shown) in [
            (Error::new(Code::VcOutputFailed), "vc_output_failed"),
            (Error::new(Code::SourceBridgeOutputFailed), "source_bridge_output_failed"),
            (Error::new(Code::OutputDisconnected), "output_disconnected"),
            // The playback token's own code, reported through the route's error.
            (Error::reported_speech("vc_block_expired"), "vc_block_expired"),
            (Error::new(Code::ManagedSetupTimeout), "vc_worker_failed"),
            (Error::new(Code::AsrCaptureStalled), "vc_worker_failed"),
            (Error::reported_speech("request_timeout"), "vc_worker_failed"),
        ] {
            assert_eq!(super::code_of(error.clone()).code(), shown, "{error}");
        }
    }

    #[test]
    fn a_capture_failure_is_shown_by_the_captures_own_code_as_python_showed_it() {
        // `_capture_failed` over `capture_error_code` (decision 3 of #733).
        assert_eq!(super::capture_failure("asr_capture_start_timeout").code(), "asr_capture_start_timeout");
        assert_eq!(super::capture_failure("asr_capture_stream_create_failed").code(), "asr_capture_stream_create_failed");
        assert_eq!(super::capture_failure("asr_capture_stalled").code(), "asr_capture_stalled");
        assert_eq!(super::capture_failure("asr_capture_failed").code(), "vc_capture_failed");
        assert_eq!(super::capture_failure("asr_capture_endpoint_invalid").code(), "vc_capture_failed");
        assert_eq!(super::capture_failure("a driver's own words").code(), "vc_capture_failed");
        assert_eq!(super::capture_failure("vc_source_changed").code(), "vc_source_changed");
    }

    #[test]
    fn a_session_starts_once_and_a_failed_one_ends_with_its_code() {
        // `test_vc_isolated.py`: `stop` never waits, a second start is refused (`vc_single_use`),
        // and `close` reports how the session ended.
        let process = process(40);
        let source = astarot_audio_routing::graph::Endpoint { cookie: 1, serial: 2, name: "mic".into(), media_class: "Audio/Source".into() };
        process.start(source.clone()).unwrap();
        assert_eq!(process.start(source.clone()).unwrap_err(), Own::VcSingleUse);
        // The session fails on its own (no sink); a close before that would only stop it.
        let began = std::time::Instant::now();
        while process.health().pending {
            assert!(began.elapsed() < std::time::Duration::from_secs(5), "the session did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let health = process.health();
        assert_eq!((health.state.as_str(), health.error.as_deref(), health.requested, health.active), ("failed", Some("vc_output_missing"), false, false));
        assert!(process.close(std::time::Duration::from_secs(5)));
        // Stopped, it does not start again either.
        assert_eq!(process.start(source).unwrap_err(), Own::VcSingleUse);
        let stopped = super::VcProcess::with("/nonexistent-worker".into(), Vec::new(), "0123456789abcdef0123456789abcdef".into(), std::sync::Arc::new(unbound()), None, Some(Block::default()));
        let began = std::time::Instant::now();
        stopped.stop();
        assert!(began.elapsed() < std::time::Duration::from_millis(100), "stop waits for nothing");
        assert_eq!(stopped.start(astarot_audio_routing::graph::Endpoint { cookie: 1, serial: 2, name: "mic".into(), media_class: "Audio/Source".into() }).unwrap_err(), Own::VcSingleUse);
    }

    #[test]
    fn a_session_whose_worker_end_was_not_confirmed_never_says_it_closed() {
        // How `run` leaves a session whose worker's end could not be confirmed
        // (`vc_cleanup_failed`): it has ended, so it is not stopping, and no close says otherwise.
        let process = process(40);
        assert!(!process.cleanup_failed(), "nothing has run");
        {
            let mut state = process.shared.state.lock().unwrap();
            state.finished = true;
            state.cleanup_ok = false;
        }
        assert!(process.cleanup_failed());
        for _ in 0..2 {
            assert!(!process.close(Duration::ZERO));
        }
        assert!(!process.health().stopping);
    }

    #[test]
    fn options_outside_the_contract_are_refused_before_anything_starts() {
        // `test_rvc_integration.py`: `invalid_rvc_options`.
        let base = serde_json::json!({ "engine": "rvc", "runtime": "/r", "model": "/v.pth", "index": "", "pitch": 0, "index_rate": 0 });
        assert!(rvc_options(&base).is_ok());
        let with = |key: &str, value: serde_json::Value| {
            let mut options = base.clone();
            options[key] = value;
            options
        };
        let without = |key: &str| {
            let mut options = base.clone();
            options.as_object_mut().unwrap().remove(key);
            options
        };
        let refused = [
            with("engine", serde_json::json!("seed-vc")),
            with("pitch", serde_json::json!(25)),
            with("pitch", serde_json::json!(-25)),
            with("pitch", serde_json::json!(1.5)),
            with("index_rate", serde_json::json!(1.5)),
            with("index_rate", serde_json::json!(-0.1)),
            // An index rate needs an index, and an index is a .index file.
            with("index_rate", serde_json::json!(0.5)),
            with("index", serde_json::json!("/v.bin")),
            with("model", serde_json::json!("/v.onnx")),
            with("runtime", serde_json::json!("  ")),
            with("model", serde_json::json!("/v\u{1}.pth")),
            with("model", serde_json::json!(format!("/{}.pth", "a".repeat(4096)))),
            with("device", serde_json::json!("npu")),
            with("threads", serde_json::json!(-1)),
            with("threads", serde_json::json!(super::MAX_THREADS + 1)),
            with("highpass", serde_json::json!("yes")),
            with("block_ms", serde_json::json!(30)),
            with("block_ms", serde_json::json!(220)),
            with("other", serde_json::json!(1)),
            without("model"),
            without("index_rate"),
            serde_json::json!([]),
        ];
        for options in refused {
            assert_eq!(rvc_options(&options).unwrap_err(), Own::VcOptionsInvalid, "{options}");
        }
        let mut indexed = with("index", serde_json::json!("/v.INDEX"));
        indexed["index_rate"] = serde_json::json!(0.75);
        let (options, rate) = rvc_options(&indexed).unwrap();
        assert_eq!((options.index.as_str(), options.index_rate, rate.as_str()), ("/v.INDEX", 0.75, "0.75"));
    }

    #[test]
    fn a_start_checks_the_worker_the_runtime_and_the_users_files() {
        // `test_rvc_integration.py`: `missing_runtime` and the files of the start.
        let dir = std::env::temp_dir().join(format!("vrct-vc-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let worker = dir.join("worker");
        let model = dir.join("voice.pth");
        std::fs::write(&model, b"model").unwrap();
        let options = |model: &std::path::Path, index: &str| {
            serde_json::json!({ "engine": "rvc", "runtime": dir.join("runtime"), "model": model, "index": index, "pitch": 0, "index_rate": 0 })
        };
        let route = || -> std::sync::Arc<dyn super::VcRoute> { std::sync::Arc::new(unbound()) };
        let code = |result: crate::Result<super::VcProcess>| result.err().map(|error| error.code().to_owned()).unwrap_or_default();
        // No worker.
        assert_eq!(code(super::VcProcess::rvc(&options(&model, ""), &worker, None, route(), None)), "vc_engine_unavailable");
        std::fs::write(&worker, b"worker").unwrap();
        // No model, no index file, then no runtime.
        assert_eq!(code(super::VcProcess::rvc(&options(&dir.join("absent.pth"), ""), &worker, None, route(), None)), "vc_runtime_missing");
        let absent_index = dir.join("absent.index").to_string_lossy().into_owned();
        assert_eq!(code(super::VcProcess::rvc(&options(&model, &absent_index), &worker, None, route(), None)), "vc_runtime_missing");
        assert_eq!(code(super::VcProcess::rvc(&options(&model, ""), &worker, None, route(), None)), "vc_runtime_missing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn directml_needs_its_runtime_and_the_worker_is_told_where_it_is() {
        let dir = std::env::temp_dir().join(format!("vrct-vc-directml-{}", std::process::id()));
        let runtime = dir.join("runtime");
        for name in crate::worker::ASSETS {
            let path = runtime.join("assets").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"asset").unwrap();
        }
        std::fs::create_dir_all(runtime.join("lib")).unwrap();
        std::fs::write(runtime.join("lib").join(crate::worker::ort_library()), b"ort").unwrap();
        let (worker, model) = (dir.join("worker"), dir.join("voice.pth"));
        std::fs::write(&worker, b"worker").unwrap();
        std::fs::write(&model, b"model").unwrap();
        let options = |device: &str| serde_json::json!({ "engine": "rvc", "runtime": runtime, "model": model, "index": "", "pitch": 0, "index_rate": 0, "device": device });
        let route = || -> std::sync::Arc<dyn super::VcRoute> { std::sync::Arc::new(unbound()) };
        let lib = dir.join("onnxruntime-directml").join("lib");
        // Asked for without the DirectML runtime: refused before the worker starts.
        assert_eq!(super::VcProcess::rvc(&options("directml"), &worker, None, route(), None).err().and_then(|error| error.own()), Some(Own::VcDirectmlMissing));
        // Every other device starts without it, and any start is told where it is when it is set up.
        for device in ["auto", "cuda", "cpu", "directml"] {
            assert!(super::VcProcess::rvc(&options(device), &worker, Some(&lib), route(), None).is_ok(), "{device}");
        }
        for device in ["auto", "cuda", "cpu"] {
            assert!(super::VcProcess::rvc(&options(device), &worker, None, route(), None).is_ok(), "{device}");
        }
        // Left to the worker, the block it chooses is kept beside the runtime folder (#531); a
        // length the start chose is not.
        let args = |block_ms: u32| {
            let mut value = options("auto");
            value["block_ms"] = serde_json::json!(block_ms);
            super::VcProcess::rvc(&value, &worker, None, route(), None).unwrap().shared.args.clone()
        };
        let cache = std::fs::canonicalize(&runtime).unwrap().parent().unwrap().join(super::BLOCK_CACHE_FILE);
        let auto = args(0);
        let at = auto.iter().position(|arg| arg == "--block-cache").expect("the cache is named");
        assert_eq!(std::path::Path::new(&auto[at + 1]).file_name(), cache.file_name());
        assert!(!args(80).contains(&"--block-cache".to_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_round_trip_shown_is_the_upper_middle_of_the_recent_ones_in_whole_ms() {
        // `_median_ms`: `sorted(values)[len(values) // 2]`, in ms.
        let median = |values: &[i64]| super::median_ms(&values.iter().copied().collect());
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[30_000_000, 10_000_000, 20_000_000]), Some(20));
        assert_eq!(median(&[40_000_000, 10_000_000, 30_000_000, 20_000_000]), Some(30));
        assert_eq!(median(&[1_499_999]), Some(1));
        assert_eq!(median(&[1_500_001]), Some(2));
    }

    #[test]
    fn the_voice_stops_once_more_than_half_of_the_recent_blocks_came_late() {
        let process = process(40);
        let mut state = process.shared.state.lock().unwrap();
        let window = 4;
        assert!(!super::too_late(&mut state, true, window));
        assert!(!super::too_late(&mut state, true, window), "half is not more than half");
        assert!(super::too_late(&mut state, true, window));
        // Blocks in time push the late ones out of the window.
        assert!(super::too_late(&mut state, false, window));
        assert!(!super::too_late(&mut state, false, window));
        assert_eq!(state.late.len(), window);
        // Six seconds of 40 ms blocks: 75 late ones of 150 are not yet too many.
        state.late.clear();
        let window = late_window(Block::from_ms(40).unwrap());
        for late in (0..window).map(|n| n % 2 == 1) {
            assert!(!super::too_late(&mut state, late, window));
        }
        assert!(super::too_late(&mut state, true, window), "the 76th late block of the last 150");
    }

    #[test]
    fn what_is_heard_follows_the_suppression_and_on_a_device_route_the_mute() {
        // `_audible`: the microphone's blocks are silenced while speech is suppressed, converted
        // speech never is; a device route has no OS gate, so its mute is written as silence.
        let converted = || vec![7u8; 8];
        let silence = vec![0u8; 8];
        let managed = process(40);
        assert_eq!(super::audible(&managed.shared, converted(), false), converted(), "the managed route's OS gate mutes it");
        managed.set_direct_suppressed(true);
        assert_eq!(super::audible(&managed.shared, converted(), false), silence);
        assert_eq!(super::audible(&managed.shared, converted(), true), converted());
        let device = on(Unbound { gates: true, ..unbound() }, 40);
        assert_eq!(super::audible(&device.shared, converted(), false), silence, "muted until told otherwise");
        device.set_monitor_muted(false);
        assert_eq!(super::audible(&device.shared, converted(), false), converted());
        device.set_direct_suppressed(true);
        assert_eq!(super::audible(&device.shared, converted(), false), silence);
        assert_eq!(super::audible(&device.shared, converted(), true), converted());
        device.set_monitor_muted(true);
        assert_eq!(super::audible(&device.shared, converted(), true), silence, "mute silences speech too");
    }

    #[test]
    fn each_block_plays_at_the_volume_read_for_it() {
        // #1835, decision 2 (a) of 2026-12-04: the converted voice's volume is read for each
        // block; a change is spread over the block it first applies to. Without a reader, the
        // block is left as the worker made it.
        use astarot_audio_routing::volume::VolumeStage;
        let samples = |pcm: &[u8]| pcm.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect::<Vec<_>>();
        let block: Vec<u8> = [1000i16, -2000, 3].iter().flat_map(|s| s.to_le_bytes()).collect();
        let process = process(40);
        let shared = &process.shared;
        assert_eq!(super::leveled(shared, &mut VolumeStage::new(crate::protocol::RATE), block.clone()), block);
        let percent = Arc::new(AtomicU16::new(200));
        let read = percent.clone();
        process.set_output_volume(Arc::new(move || read.load(Ordering::SeqCst)));
        let mut stage = VolumeStage::new(crate::protocol::RATE);
        assert_eq!(samples(&super::leveled(shared, &mut stage, block.clone())), [2000, -4000, 6], "a session starts at the volume");
        percent.store(50, Ordering::SeqCst);
        assert_eq!(samples(&super::leveled(shared, &mut stage, block.clone())), [1500, -2000, 2]);
        assert_eq!(samples(&super::leveled(shared, &mut stage, block.clone())), [500, -1000, 2]);
        percent.store(100, Ordering::SeqCst);
        super::leveled(shared, &mut stage, block.clone());
        assert_eq!(super::leveled(shared, &mut stage, block.clone()), block, "back at 100, as the worker made it");
    }

    #[test]
    fn speech_goes_on_only_while_the_conversion_runs_and_the_caller_lets_it() {
        use super::SpeakFailure::{Caller, Unavailable};
        let process = requested(40);
        let fine = || Ok(());
        let cancelled = || Err("tts_cancelled".to_owned());
        assert!(!process.speaking_available());
        assert_eq!(process.speech_check(&fine), Err(Unavailable), "not converting yet");
        assert_eq!(process.speech_check(&cancelled), Err(Caller("tts_cancelled".into())), "the caller's own code first");
        process.shared.state.lock().unwrap().active = true;
        assert!(process.speaking_available());
        assert_eq!(process.speech_check(&fine), Ok(()));
        assert_eq!(process.speech_check(&cancelled), Err(Caller("tts_cancelled".into())));
        // Stopped, it takes no more, even before the session has wound down.
        process.stop();
        process.shared.state.lock().unwrap().active = true;
        assert!(!process.speaking_available());
        assert_eq!(process.speech_check(&fine), Err(Unavailable));
    }

    #[test]
    fn a_device_route_loses_its_oldest_block_when_full_and_stops_once_most_were_lost() {
        // `_on_audio` of the device route: a full queue drops its oldest block, a late one; more
        // than half of the last six seconds late is an overrun.
        let process = requested(40);
        let block = 2 * PART;
        for n in 1..=9u8 {
            assert!(process.offer_audio(&vec![n; block]));
        }
        let blocks = queued(&process);
        assert_eq!(blocks.iter().map(|(pcm, _)| pcm[0]).collect::<Vec<_>>(), [2, 3, 4, 5, 6, 7, 8, 9], "the first block was dropped");
        assert_eq!(process.shared.state.lock().unwrap().late.iter().filter(|late| **late).count(), 1);
        let mut offered = 9;
        while process.offer_audio(&vec![1; block]) {
            offered += 1;
            assert!(offered < 1000, "never too late");
        }
        // 75 of the window of 150 are not yet too many; the 76th is.
        assert_eq!(offered - 8, late_window(Block::from_ms(40).unwrap()) / 2);
        let health = process.health();
        assert_eq!((health.state.as_str(), health.error.as_deref(), health.requested), ("failed", Some("vc_capture_overrun"), false));
        assert!(!process.offer_audio(&vec![1; block]), "a stopped conversion takes no more audio");
    }

    #[test]
    fn on_the_managed_route_a_second_waiting_block_is_an_overrun() {
        // One block waits for the worker; a second one means the worker cannot keep up.
        let process = on(Unbound { drops: false, ..unbound() }, 40);
        process.shared.state.lock().unwrap().requested = true;
        assert!(process.offer_audio(&vec![1; 2 * PART]));
        assert!(!process.offer_audio(&vec![1; 2 * PART]));
        assert_eq!(process.health().error.as_deref(), Some("vc_capture_overrun"));
    }

    #[test]
    fn a_device_route_sends_its_fresh_blocks_numbered_in_order_and_drops_the_late_ones() {
        clock_running();
        let process = requested(80);
        let shared = &process.shared;
        let ending = |end: i64| -> crate::protocol::Info { [("end_ns".to_owned(), end.into()), ("sequence".to_owned(), 41.into())].into_iter().collect() };
        let now = || monotonic_ns() as i64;
        let sent = |end: i64| super::next_block(shared, ending(end)).unwrap().map(|info| info["sequence"].as_u64().unwrap());
        // Numbered again as the worker receives them, from 0.
        assert_eq!((sent(now()), sent(now())), (Some(0), Some(1)));
        // Older than 240 ms: dropped, and the next one sent takes the next number.
        assert_eq!(sent(now() - super::LATE_NS - 10_000_000), None);
        assert_eq!(sent(now()), Some(2));
        // More than half of the last six seconds late: the voice stops.
        let window = shared.late_window();
        let late = || super::next_block(shared, ending(now() - 1_000_000_000));
        for _ in 0..window / 2 - 1 {
            assert_eq!(late().unwrap(), None);
        }
        assert_eq!(late().unwrap_err(), Own::VcCaptureOverrun);
    }

    #[test]
    fn a_converted_block_plays_only_while_it_is_fresh_and_the_session_runs() {
        // The playback token an output is given: the session's cancellation and the block's age.
        clock_running();
        let token = CancelToken::default();
        let now = monotonic_ns() as i64;
        let route = unbound();
        let fresh = super::Deadline { token: &token, route: &route, end_ns: now, max_age_ns: 1_000_000_000 };
        let old = super::Deadline { token: &token, route: &route, end_ns: now - 2_000_000_000, max_age_ns: 1_000_000_000 };
        assert!(fresh.check().is_ok() && fresh.begin_playback().is_ok());
        assert!(!fresh.is_set() && !fresh.wait(Duration::from_millis(1)));
        assert_eq!(old.check().unwrap_err().code(), "vc_block_expired");
        assert_eq!(old.begin_playback().unwrap_err().code(), "vc_block_expired");
        token.cancel();
        assert_eq!(fresh.check().unwrap_err().code(), "cancelled");
        assert_eq!(fresh.fresh().unwrap_err().code(), "cancelled");
        assert!(fresh.is_set() && fresh.wait(Duration::from_secs(5)));
    }

    #[test]
    fn the_monitor_hears_the_conversion_once_unmuted_and_opens_again_after_each_control() {
        // `_offer_monitor`: muted until told otherwise, nothing from before the last control,
        // never the conversion's own sink, and a new device after each control.
        let route = unbound();
        let (monitors, fails) = (route.monitors.clone(), route.monitor_fails.clone());
        let process = with_monitor(route, 40, Some(MonitorSpec { device: "headphones".into(), volume: 100 }));
        let shared = &process.shared;
        let converted: Vec<u8> = (0..PART as u16).flat_map(|n| (n as i16).to_le_bytes()).collect();
        let offer = |start_ns: i64| super::offer_monitor(shared, &converted, start_ns);
        offer(i64::MAX);
        assert!(shared.monitor.lock().unwrap().tee.is_none(), "muted");
        process.set_monitor_muted(false);
        let after = shared.monitor.lock().unwrap().after_ns;
        offer(after - 1);
        offer(after);
        assert!(shared.monitor.lock().unwrap().tee.is_none(), "no sink yet to leave out");
        shared.monitor.lock().unwrap().sink = Some("astarot.managed.vc".into());
        offer(after - 1);
        assert!(shared.monitor.lock().unwrap().tee.is_none(), "a block from before the control");
        offer(after);
        let heard = || monitors.lock().unwrap().iter().map(|(_, played)| played.lock().unwrap().clone()).collect::<Vec<_>>();
        eventually(|| heard().first().is_some_and(|played| played.bytes == converted));
        let (excluded, _) = monitors.lock().unwrap()[0].clone();
        assert_eq!((heard()[0].device.as_str(), heard()[0].rate, heard()[0].channels, excluded), ("headphones", 48000, 1, vec!["astarot.managed.vc".to_owned()]));
        // A control ends that device; the next block opens another once it has gone.
        process.set_monitor_muted(false);
        assert!(shared.monitor.lock().unwrap().retiring);
        let after = shared.monitor.lock().unwrap().after_ns;
        eventually(|| {
            offer(after);
            heard().len() == 2
        });
        assert!(!shared.monitor.lock().unwrap().retiring);
        // A device that does not open is shown, and one that opens later clears it.
        fails.store(true, Ordering::SeqCst);
        process.set_monitor_muted(false);
        let after = shared.monitor.lock().unwrap().after_ns;
        eventually(|| {
            offer(after);
            process.health().monitor_error.as_deref() == Some("monitor_output_missing")
        });
        fails.store(false, Ordering::SeqCst);
        process.set_monitor_muted(false);
        let after = shared.monitor.lock().unwrap().after_ns;
        eventually(|| {
            offer(after);
            process.health().monitor_error.is_none()
        });
        // Muted again: nothing more is offered.
        process.set_monitor_muted(true);
        let count = heard().len();
        offer(i64::MAX);
        assert_eq!(heard().len(), count);
    }

    /// Waits until `condition` holds, at most ten seconds.
    fn eventually(mut condition: impl FnMut() -> bool) {
        let began = std::time::Instant::now();
        while !condition() {
            assert!(began.elapsed() < Duration::from_secs(10), "the condition never held");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
