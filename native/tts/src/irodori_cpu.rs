//! In-app `irodori-cpu` (ADR-029): Japanese read on the CPU by `irodori-cpu worker`, shipped in
//! Linux packages (`build/irodori-cpu/irodori-cpu`). Upstream `irodori-cpu` does not support
//! native Windows; the core refuses starts on other platforms before this module launches a
//! process.
//!
//! One worker reads aloud at a time, driven directly over its JSON Lines stdin/stdout protocol 4
//! (`--parallel 1`). `--codec-decoder fast-24k` is never passed on the command line, and
//! `SPEECH_MODEL_DIR` is pinned to an ASTAROT-owned cache directory, so `irodori-cpu` never
//! triggers an unconsented `curl` download or reads `~/.cache/speech.cpp/`. When the user has
//! downloaded `irodori-fast-24k` (`weights.pth`) through ASTAROT's consent-gated model catalog,
//! [`ensure_fast_24k_gguf`] extracts its verified weights into that cache directory as
//! `fast-24k.gguf` before the worker starts.
//!
//! A message is read sentence by sentence (`engines::split_text`). Because `irodori-cpu worker`
//! runs one request synchronously on its reader thread (`--parallel 1`), cancelling an active
//! synthesis ends the worker process immediately so CPU stops at once and no stale chunk reaches
//! the next utterance. A process whose end a stop could not confirm within its wait is kept until
//! its launcher tells that it has ended ([`IrodoriCpu::left_running`]), so the resource budget
//! counts its RAM meanwhile.
//!
//! Nothing here logs spoken text, audio, or file paths.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::cancel::CancelToken;
use crate::code::Code;
use crate::engines::{put, split_text, EngineFrames, Item, MAX_TEXT};
use crate::error::{SpeechError, TtsError};
use crate::in_app_voicevox::{Exit, Pipes};
use crate::model_options::{SynthesisOptions, SAFE_SEED_MAX};
use crate::playback::Frames;
use crate::scheduler::Synthesizer;
use crate::settings::{
    has_unsafe_control, is_blank, resolved_irodori_cpu_threads, valid_style_tag, valid_voice_caption, IrodoriCpuAsk, IrodoriPrecision, SpeechRequest,
};

/// How long a worker may take to load the model and emit its `ready` line.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a worker is given to end after stdin closes.
const END_GRACE: Duration = Duration::from_millis(500);
/// Audio chunks buffered ahead of playback.
const AHEAD: usize = 8;
/// Default sample rate reported by Irodori-TTS v5 models.
const DEFAULT_RATE: u32 = 48_000;

/// Byte offset and length of the `fast-24k` decoder weights slice inside
/// `Aratako/Semantic-DACVAE-Japanese-32dim-Fast-Decoder`'s `weights.pth` (upstream `irodori-cpu`
/// v0.2.1 `tools/models.cpp`).
pub const FAST_24K_SLICE_OFFSET: u64 = 109_460_032;
pub const FAST_24K_SLICE_LEN: usize = 36_979_464;
pub const FAST_24K_SLICE_SHA256: &str = "33e334342605e2ae3374aea0a0da0b47a51da34c9f883fe07278762a8584db35";
pub const FAST_24K_GGUF_SHA256: &str = "028131a0b7e32c63454a33122a89f585383e84fc6d8dac38aaa89472448ee257";
pub const FAST_24K_GGUF_SIZE: u64 = 36_973_632;
const FAST_24K_REL_DIR: &str = "Aratako--Semantic-DACVAE-Japanese-32dim-Fast-Decoder";
const FAST_24K_FILENAME: &str = "fast-24k.gguf";
/// Maximum line length read from worker stdout (48 kHz * 1 s * 2 B = 96 KB PCM -> ~128 KB base64).
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// The files a start needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// The shipped `irodori-cpu` binary (`build/irodori-cpu/irodori-cpu`).
    pub worker: PathBuf,
    /// The selected Irodori-TTS v5 GGUF model.
    pub model: PathBuf,
    /// Optional reference voice GGUF (`--add-voice custom=<path>`).
    pub voice_file: Option<PathBuf>,
    /// Optional downloaded `irodori-fast-24k` `weights.pth` from ASTAROT's model catalog.
    pub fast_24k_source: Option<PathBuf>,
    /// Isolated absolute cache directory passed as `SPEECH_MODEL_DIR`.
    pub cache_dir: PathBuf,
}

/// Resolves the files for a start, or returns a fixed error code (`irodori_cpu_platform_unsupported`,
/// `irodori_cpu_worker_missing`, `irodori_cpu_model_missing`).
pub type Locate = Arc<dyn Fn() -> Result<Files, &'static str> + Send + Sync>;

/// Starts `irodori-cpu` worker processes with explicit environment variables (`SPEECH_MODEL_DIR`).
pub trait Launcher: Send + Sync {
    fn start(&self, program: &Path, args: &[OsString], env: &[(OsString, OsString)]) -> io::Result<Pipes>;
}

/// Runs the shipped `irodori-cpu` binary as an owned child (`astarot_ops::process`): it cannot
/// outlive the app. Its stderr is discarded so paths or model names never leak.
pub struct OwnedLauncher;

impl Launcher for OwnedLauncher {
    fn start(&self, program: &Path, args: &[OsString], env: &[(OsString, OsString)]) -> io::Result<Pipes> {
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        for (key, value) in env {
            command.env(key, value);
        }
        let (sender, started) = sync_channel(1);
        let exit = Exit::default();
        let watched = exit.clone();
        thread::Builder::new().name("astarot-irodori-cpu".into()).spawn(move || {
            let child = match astarot_ops::process::OwnedChild::spawn(command) {
                Ok(child) => Arc::new(child),
                Err(error) => {
                    let _ = sender.send(Err(error));
                    return;
                }
            };
            let pipes = (child.take_stdin(), child.take_stdout());
            if sender.send(Ok((child.clone(), pipes))).is_err() {
                child.kill();
            }
            while matches!(child.wait_timeout(Duration::from_secs(1)), Ok(None)) {}
            watched.tell();
        })?;
        let (child, (input, output)) = started.recv().map_err(|_| io::Error::other("irodori-cpu worker thread"))??;
        let (Some(input), Some(output)) = (input, output) else { return Err(io::Error::other("irodori-cpu worker pipes")) };
        Ok(Pipes { input: Box::new(input), output: Box::new(output), stop: Box::new(move || child.end(END_GRACE)), exit })
    }
}

/// Processes whose end a stop could not confirm within its wait: each holds its model RAM until it
/// ends, which the resource budget counts meanwhile.
#[derive(Default)]
struct Left {
    processes: Mutex<Vec<Exit>>,
    changed: OnceLock<Arc<dyn Fn() + Send + Sync>>,
}

impl Left {
    fn end(self: &Arc<Self>, stop: &(dyn Fn() -> bool + Send + Sync), exit: &Exit) {
        if stop() {
            return;
        }
        locked(&self.processes).push(exit.clone());
        self.tell();
        let left = Arc::downgrade(self);
        let watched = exit.clone();
        thread::Builder::new().name("astarot-irodori-left".into()).spawn(move || {
            while !watched.told() {
                thread::sleep(Duration::from_millis(50));
            }
            if let Some(left) = left.upgrade() {
                left.running();
                left.tell();
            }
        }).ok();
    }

    fn running(&self) -> usize {
        let mut processes = locked(&self.processes);
        processes.retain(|exit| !exit.told());
        processes.len()
    }

    fn tell(&self) {
        if let Some(changed) = self.changed.get() {
            changed();
        }
    }
}

/// A worker that [`IrodoriCpu::release`] let go of, or none (`default`). Its process ends when
/// dropped.
#[must_use = "the worker's process ends as this ends"]
#[derive(Default)]
pub struct Released(Option<Arc<Worker>>);

impl Released {
    pub fn end(self) {
        drop(self);
    }
}

impl Drop for Released {
    fn drop(&mut self) {
        if let Some(worker) = self.0.take() {
            worker.end();
        }
    }
}

/// What a running or starting worker holds, for the resource budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub model: PathBuf,
    pub fast_24k: bool,
    pub low_memory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkerKey {
    model: PathBuf,
    voice_file: Option<PathBuf>,
    ask: IrodoriCpuAsk,
    fast_24k_ready: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum State {
    #[default]
    Stopped,
    Starting { model: PathBuf, fast_24k: bool, low_memory: bool },
    Ready {
        model: PathBuf,
        precision: IrodoriPrecision,
        threads: u32,
        low_memory: bool,
        fast_24k: bool,
    },
    Failed(String),
}

/// Parsed worker `ready` capabilities.
#[derive(Debug, Clone)]
struct ReadyInfo {
    sample_rate: u32,
    voices: Vec<String>,
    has_voice_caption: bool,
    has_instructions: bool,
    codec_decoders: Vec<String>,
}

/// One JSON Line received from `irodori-cpu worker`'s stdout.
#[derive(Debug)]
enum LineEvent {
    Chunk { id: String, pcm: String },
    End { id: String },
    Error { id: String, option: Option<String> },
    Fatal { code: String },
    Cancelled { id: String },
    Other,
}

struct Worker {
    key: WorkerKey,
    ready: ReadyInfo,
    input: Mutex<Option<Box<dyn Write + Send>>>,
    events: Mutex<Receiver<LineEvent>>,
    stop: Box<dyn Fn() -> bool + Send + Sync>,
    exit: Exit,
    left: Arc<Left>,
    alive: Arc<AtomicBool>,
    ended: AtomicBool,
    next_id: AtomicU64,
}

impl Worker {
    fn send_json(&self, line: &str) -> Result<(), SpeechError> {
        let mut guard = locked(&self.input);
        let Some(writer) = guard.as_mut() else {
            return Err(SpeechError::new(Code::IrodoriCpuWorkerExited));
        };
        writer.write_all(line.as_bytes()).map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerExited))?;
        writer.write_all(b"\n").map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerExited))?;
        writer.flush().map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerExited))
    }

    fn end(&self) {
        if self.ended.swap(true, Ordering::SeqCst) {
            return;
        }
        // Closing stdin lets `irodori-cpu worker` break out of its read loop cleanly when idle.
        locked(&self.input).take();
        self.alive.store(false, Ordering::SeqCst);
        self.left.end(&*self.stop, &self.exit);
    }
}

struct Shared {
    launcher: Arc<dyn Launcher>,
    locate: Locate,
    starting: Mutex<()>,
    worker: Mutex<Option<Arc<Worker>>>,
    state: Mutex<State>,
    stops: AtomicU64,
    left: Arc<Left>,
}

/// In-app `irodori-cpu`. Cheap to clone; every clone drives the same worker.
#[derive(Clone)]
pub struct IrodoriCpu {
    shared: Arc<Shared>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Destination path of `fast-24k.gguf` inside `cache_dir` (`SPEECH_MODEL_DIR`).
pub fn fast_24k_gguf_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(FAST_24K_REL_DIR).join(FAST_24K_SLICE_SHA256).join(FAST_24K_FILENAME)
}

/// Tensor specification matching upstream `nyosegawa/irodori-cpu` v0.2.1 `src/fast-decoder.cpp`
/// (`fast_weights()`).
struct FastWeight {
    name: String,
    ne0: i64,
    ne1: i64,
}

impl FastWeight {
    fn bytes(&self) -> usize {
        (self.ne0 as usize) * (if self.ne1 > 0 { self.ne1 as usize } else { 1 }) * 4
    }
}

fn fast_weights() -> Vec<FastWeight> {
    const DIM: i64 = 256;
    const HIDDEN: i64 = 1152;
    const HEAD: i64 = 32;
    const FFT_PLUS_2: i64 = 1282;

    let mut weights = vec![
        FastWeight { name: "in_proj.weight".into(), ne0: 32, ne1: DIM },
        FastWeight { name: "in_proj.bias".into(), ne0: DIM, ne1: 0 },
    ];
    for i in 0..8 {
        let p = format!("layers.{i}.");
        if matches!(i, 2 | 4 | 6) {
            for (name, out) in [("q", DIM), ("k", 64), ("v", 64), ("o", DIM), ("g", 8)] {
                weights.push(FastWeight { name: format!("{p}self_attn.{name}_proj.weight"), ne0: DIM, ne1: out });
            }
            for name in ["q", "k"] {
                weights.push(FastWeight { name: format!("{p}self_attn.{name}_norm.weight"), ne0: HEAD, ne1: 0 });
            }
        } else {
            weights.push(FastWeight { name: format!("{p}conv.in_proj.weight"), ne0: DIM, ne1: 3 * DIM });
            weights.push(FastWeight { name: format!("{p}conv.conv.weight"), ne0: DIM * 7, ne1: 0 });
            weights.push(FastWeight { name: format!("{p}conv.out_proj.weight"), ne0: DIM, ne1: DIM });
        }
        weights.push(FastWeight { name: format!("{p}feed_forward.w1.weight"), ne0: DIM, ne1: HIDDEN });
        weights.push(FastWeight { name: format!("{p}feed_forward.w3.weight"), ne0: DIM, ne1: HIDDEN });
        weights.push(FastWeight { name: format!("{p}feed_forward.w2.weight"), ne0: HIDDEN, ne1: DIM });
        for name in ["operator", "post_operator", "ffn", "post_ffn"] {
            weights.push(FastWeight { name: format!("{p}{name}_norm.weight"), ne0: DIM, ne1: 0 });
        }
    }
    weights.push(FastWeight { name: "norm.weight".into(), ne0: DIM, ne1: 0 });
    weights.push(FastWeight { name: "head.weight".into(), ne0: DIM, ne1: FFT_PLUS_2 });
    weights.push(FastWeight { name: "head.bias".into(), ne0: FFT_PLUS_2, ne1: 0 });
    weights
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_file_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn pad32(buf: &mut Vec<u8>) {
    let rem = buf.len() % 32;
    if rem != 0 {
        buf.resize(buf.len() + (32 - rem), 0);
    }
}

/// Converts the verified raw weight slice (`FAST_24K_SLICE_LEN` bytes) into `fast-24k.gguf` bytes,
/// matching upstream `irodori-cpu` v0.2.1's `GgufWriter` byte for byte.
pub fn build_fast_24k_gguf(slice: &[u8]) -> Result<Vec<u8>, SpeechError> {
    if slice.len() != FAST_24K_SLICE_LEN || sha256_hex(slice) != FAST_24K_SLICE_SHA256 {
        return Err(SpeechError::new(Code::IrodoriCpuFastDecoderMissing));
    }
    let weights = fast_weights();
    let mut kvs = Vec::new();
    // KV 0: "general.architecture" = "irodori-lfm" (type 8 = GGUF_TYPE_STRING)
    let put_str = |buf: &mut Vec<u8>, s: &str| {
        buf.extend_from_slice(&(s.len() as u64).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    };
    put_str(&mut kvs, "general.architecture");
    kvs.extend_from_slice(&8u32.to_le_bytes());
    put_str(&mut kvs, "irodori-lfm");
    // KV 1: "speech.sample_rate" = 24000u32 (type 4 = GGUF_TYPE_UINT32)
    put_str(&mut kvs, "speech.sample_rate");
    kvs.extend_from_slice(&4u32.to_le_bytes());
    kvs.extend_from_slice(&24_000u32.to_le_bytes());

    let mut tensors = Vec::new();
    let mut data = Vec::with_capacity(FAST_24K_SLICE_LEN);
    let mut cursor = 0usize;
    for w in &weights {
        let len = w.bytes();
        let end = cursor.checked_add(len).ok_or_else(|| SpeechError::new(Code::IrodoriCpuFastDecoderMissing))?;
        if end > slice.len() {
            return Err(SpeechError::new(Code::IrodoriCpuFastDecoderMissing));
        }
        put_str(&mut tensors, &w.name);
        let ndims: u32 = if w.ne1 > 0 { 2 } else { 1 };
        tensors.extend_from_slice(&ndims.to_le_bytes());
        tensors.extend_from_slice(&w.ne0.to_le_bytes());
        if w.ne1 > 0 {
            tensors.extend_from_slice(&w.ne1.to_le_bytes());
        }
        tensors.extend_from_slice(&0u32.to_le_bytes()); // F32
        tensors.extend_from_slice(&(data.len() as u64).to_le_bytes());
        data.extend_from_slice(&slice[cursor..end]);
        pad32(&mut data);
        // Each tensor record in the PyTorch archive is separated by 128 bytes of padding.
        cursor = end.saturating_add(128);
    }

    let mut out = Vec::with_capacity(FAST_24K_GGUF_SIZE as usize);
    out.extend_from_slice(b"GGUF");
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&(weights.len() as i64).to_le_bytes());
    out.extend_from_slice(&2i64.to_le_bytes());
    out.extend_from_slice(&kvs);
    out.extend_from_slice(&tensors);
    pad32(&mut out);
    out.extend_from_slice(&data);

    if out.len() as u64 != FAST_24K_GGUF_SIZE || sha256_hex(&out) != FAST_24K_GGUF_SHA256 {
        return Err(SpeechError::new(Code::IrodoriCpuFastDecoderMissing));
    }
    Ok(out)
}

/// Ensures `fast-24k.gguf` exists and passes its SHA-256 check inside `cache_dir` by extracting it
/// from the consent-downloaded `weights.pth` (`source`). Never touches the network.
pub fn ensure_fast_24k_gguf(source: &Path, cache_dir: &Path) -> Result<PathBuf, SpeechError> {
    let dest = fast_24k_gguf_path(cache_dir);
    if dest.metadata().is_ok_and(|meta| meta.is_file() && meta.len() == FAST_24K_GGUF_SIZE)
        && sha256_file_hex(&dest).is_ok_and(|hash| hash == FAST_24K_GGUF_SHA256)
    {
        return Ok(dest);
    }
    let mut file = File::open(source).map_err(|_| SpeechError::new(Code::IrodoriCpuFastDecoderMissing))?;
    file.seek(SeekFrom::Start(FAST_24K_SLICE_OFFSET)).map_err(|_| SpeechError::new(Code::IrodoriCpuFastDecoderMissing))?;
    let mut slice = vec![0u8; FAST_24K_SLICE_LEN];
    file.read_exact(&mut slice).map_err(|_| SpeechError::new(Code::IrodoriCpuFastDecoderMissing))?;
    let gguf = build_fast_24k_gguf(&slice)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerFailed))?;
    }
    static PART_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = PART_SEQ.fetch_add(1, Ordering::Relaxed);
    let part = dest.with_file_name(format!("{FAST_24K_FILENAME}.part.{}.{seq}", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut out = File::create(&part)?;
        out.write_all(&gguf)?;
        out.sync_all()?;
        fs::rename(&part, &dest)
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&part);
        return Err(SpeechError::new(Code::IrodoriCpuWorkerFailed));
    }
    Ok(dest)
}

/// Returns whether a verified `fast-24k.gguf` is ready in `cache_dir` (extracting from
/// `files.fast_24k_source` when available).
fn prepare_fast_24k(files: &Files) -> bool {
    let dest = fast_24k_gguf_path(&files.cache_dir);
    if dest.metadata().is_ok_and(|meta| meta.is_file() && meta.len() == FAST_24K_GGUF_SIZE) {
        return true;
    }
    let Some(source) = files.fast_24k_source.as_deref() else {
        return false;
    };
    ensure_fast_24k_gguf(source, &files.cache_dir).is_ok()
}

/// Builds the CLI arguments for `irodori-cpu worker`. Never passes `--codec-decoder fast-24k` so
/// the worker can never initiate an unconsented `curl` download.
fn arguments(files: &Files, ask: IrodoriCpuAsk) -> Vec<OsString> {
    let mut args = vec![OsString::from("worker"), files.model.clone().into_os_string()];
    if let Some(voice_file) = &files.voice_file {
        let mut custom = OsString::from("custom=");
        custom.push(voice_file);
        args.push("--add-voice".into());
        args.push(custom);
    }
    args.push("--threads".into());
    args.push(resolved_irodori_cpu_threads(ask.threads).to_string().into());
    args.push("--precision".into());
    args.push(ask.precision.as_str().into());
    if ask.low_memory {
        args.push("--low-memory".into());
    }
    args
}

/// Reads one newline-terminated line with a byte cap so malformed output cannot exhaust memory.
fn read_bounded_line<R: BufRead>(reader: &mut R, limit: usize) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len() + take > limit {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "worker line too long"));
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            break;
        }
        let len = available.len();
        if buf.len() + len > limit {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "worker line too long"));
        }
        buf.extend_from_slice(available);
        reader.consume(len);
    }
    String::from_utf8(buf).map(Some).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-utf8 worker line"))
}

fn parse_ready(value: &Value) -> Result<ReadyInfo, SpeechError> {
    match value.get("type").and_then(Value::as_str) {
        Some("ready") => {}
        Some("fatal") => {
            let code = value.get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("");
            if code == "model_file" {
                return Err(SpeechError::new(Code::IrodoriCpuModelUnsupported));
            }
            return Err(SpeechError::new(Code::IrodoriCpuWorkerFailed));
        }
        _ => return Err(SpeechError::new(Code::IrodoriCpuWorkerFailed)),
    }
    if value.get("protocol").and_then(Value::as_u64) != Some(4) {
        return Err(SpeechError::new(Code::IrodoriCpuWorkerFailed));
    }
    let model = value.get("model").ok_or_else(|| SpeechError::new(Code::IrodoriCpuWorkerFailed))?;
    let sample_rate = model
        .get("sample_rate")
        .and_then(Value::as_u64)
        .and_then(|r| u32::try_from(r).ok())
        .filter(|&r| r > 0)
        .unwrap_or(DEFAULT_RATE);
    let voices = model
        .get("voices")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_else(|| vec!["none".into()]);
    let mut has_voice_caption = false;
    let mut has_instructions = false;
    let mut codec_decoders = Vec::new();
    if let Some(options) = model.get("options").and_then(Value::as_array) {
        for opt in options {
            let name = opt.get("name").and_then(Value::as_str);
            let kind = opt.get("type").and_then(Value::as_str);
            if name == Some("voice_caption") && kind == Some("string") {
                has_voice_caption = true;
            } else if name == Some("instructions") && kind == Some("string") {
                has_instructions = true;
            } else if name == Some("codec_decoder") && kind == Some("string") {
                if let Some(choices) = opt.get("choices").and_then(Value::as_array) {
                    codec_decoders = choices.iter().filter_map(Value::as_str).map(str::to_owned).collect();
                }
            }
        }
    }
    Ok(ReadyInfo { sample_rate, voices, has_voice_caption, has_instructions, codec_decoders })
}

fn parse_event(line: &str) -> LineEvent {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return LineEvent::Other;
    };
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    let id = value.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
    match kind {
        "chunk" => {
            let pcm = value.get("pcm").and_then(Value::as_str).unwrap_or("").to_owned();
            LineEvent::Chunk { id, pcm }
        }
        "end" => LineEvent::End { id },
        "cancelled" => LineEvent::Cancelled { id },
        "error" => {
            let err = value.get("error");
            let option = err.and_then(|e| e.get("option")).and_then(Value::as_str).map(str::to_owned);
            LineEvent::Error { id, option }
        }
        "fatal" => {
            let code = value.get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("").to_owned();
            LineEvent::Fatal { code }
        }
        _ => LineEvent::Other,
    }
}

fn first_ready_line(
    output: Box<dyn Read + Send>,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<(ReadyInfo, BufReader<Box<dyn Read + Send>>), SpeechError> {
    let (sender, received) = channel();
    thread::Builder::new()
        .name("astarot-irodori-start".into())
        .spawn(move || {
            let mut reader = BufReader::new(output);
            let result = loop {
                match read_bounded_line(&mut reader, MAX_LINE_BYTES) {
                    Ok(Some(line)) if line.trim().is_empty() => continue,
                    Ok(Some(line)) => break Ok(line),
                    Ok(None) => break Err(SpeechError::new(Code::IrodoriCpuWorkerExited)),
                    Err(_) => break Err(SpeechError::new(Code::IrodoriCpuWorkerFailed)),
                }
            };
            let _ = sender.send((result, reader));
        })
        .map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerFailed))?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() {
            return Err(SpeechError::new(Code::Cancelled));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(SpeechError::new(Code::IrodoriCpuWorkerStalled));
        }
        match received.recv_timeout(remaining.min(Duration::from_millis(20))) {
            Ok((Ok(line), reader)) => {
                let value: Value = serde_json::from_str(&line).map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerFailed))?;
                let ready = parse_ready(&value)?;
                return Ok((ready, reader));
            }
            Ok((Err(error), _)) => return Err(error),
            Err(RecvTimeoutError::Disconnected) => return Err(SpeechError::new(Code::IrodoriCpuWorkerExited)),
            Err(RecvTimeoutError::Timeout) => continue,
        }
    }
}

impl IrodoriCpu {
    pub fn new(launcher: Arc<dyn Launcher>, locate: Locate) -> Self {
        Self {
            shared: Arc::new(Shared {
                launcher,
                locate,
                starting: Mutex::new(()),
                worker: Mutex::new(None),
                state: Mutex::new(State::Stopped),
                stops: AtomicU64::new(0),
                left: Arc::default(),
            }),
        }
    }

    /// `{state, precision, threads, low_memory, fast_24k, error_code}` for status queries. Never
    /// includes paths or spoken text.
    pub fn status(&self) -> Value {
        match &*locked(&self.shared.state) {
            State::Stopped => json!({ "state": "stopped", "precision": null, "threads": null, "low_memory": null, "fast_24k": null, "error_code": null }),
            State::Starting { low_memory, fast_24k, .. } => {
                json!({ "state": "starting", "precision": null, "threads": null, "low_memory": low_memory, "fast_24k": fast_24k, "error_code": null })
            }
            State::Ready { precision, threads, low_memory, fast_24k, .. } => json!({
                "state": "ready", "precision": precision.as_str(), "threads": threads,
                "low_memory": low_memory, "fast_24k": fast_24k, "error_code": null,
            }),
            State::Failed(code) => json!({ "state": "failed", "precision": null, "threads": null, "low_memory": null, "fast_24k": null, "error_code": code }),
        }
    }

    /// What the worker holds while starting or running, for the resource budget.
    pub fn placement(&self) -> Option<Placement> {
        let worker = locked(&self.shared.worker);
        let runs = worker.as_ref().is_some_and(|w| w.alive.load(Ordering::SeqCst));
        match &*locked(&self.shared.state) {
            State::Starting { model, fast_24k, low_memory } => Some(Placement { model: model.clone(), fast_24k: *fast_24k, low_memory: *low_memory }),
            State::Ready { model, fast_24k, low_memory, .. } if runs => Some(Placement { model: model.clone(), fast_24k: *fast_24k, low_memory: *low_memory }),
            State::Ready { .. } | State::Stopped | State::Failed(_) => None,
        }
    }

    /// How many stopped worker processes have not yet confirmed their exit.
    pub fn left_running(&self) -> usize {
        self.shared.left.running()
    }

    /// Registers a callback fired whenever [`left_running`](Self::left_running) changes.
    pub fn on_left_change(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.shared.left.changed.set(changed);
    }

    /// Ends the running worker, if any.
    pub fn stop(&self) {
        self.release().end();
    }

    /// Detaches the running worker without blocking; its process ends when [`Released`] drops.
    pub fn release(&self) -> Released {
        let mut worker = locked(&self.shared.worker);
        let mut state = locked(&self.shared.state);
        self.shared.stops.fetch_add(1, Ordering::SeqCst);
        if !matches!(*state, State::Failed(_)) {
            *state = State::Stopped;
        }
        Released(worker.take())
    }

    /// Pre-starts the worker for `ask` (and checks `fast-24k` when `require_fast_24k` is true).
    pub fn prepare(&self, ask: IrodoriCpuAsk, require_fast_24k: bool, cancelled: &dyn Fn() -> bool) -> Result<(), SpeechError> {
        self.worker(ask, require_fast_24k, cancelled).map(|_| ())
    }

    fn worker(&self, ask: IrodoriCpuAsk, require_fast_24k: bool, cancelled: &dyn Fn() -> bool) -> Result<Arc<Worker>, SpeechError> {
        let shared = &self.shared;
        let stops = shared.stops.load(Ordering::SeqCst);
        let overtaken = || shared.stops.load(Ordering::SeqCst) != stops;
        let files = (shared.locate)().map_err(SpeechError::from_code)?;
        let fast_24k_ready = prepare_fast_24k(&files);
        if require_fast_24k && !fast_24k_ready {
            return Err(SpeechError::new(Code::IrodoriCpuFastDecoderMissing));
        }
        let key = WorkerKey { model: files.model.clone(), voice_file: files.voice_file.clone(), ask, fast_24k_ready };
        let _one = locked(&shared.starting);
        if cancelled() {
            return Err(SpeechError::new(Code::Cancelled));
        }
        let old = {
            let mut current = locked(&shared.worker);
            let mut state = locked(&shared.state);
            if overtaken() {
                return Err(SpeechError::new(Code::Cancelled));
            }
            if let Some(worker) = current.as_ref()
                && worker.alive.load(Ordering::SeqCst)
                && worker.key == key
            {
                return Ok(worker.clone());
            }
            *state = State::Starting { model: files.model.clone(), fast_24k: fast_24k_ready, low_memory: ask.low_memory };
            current.take()
        };
        if let Some(old) = old {
            old.end();
        }
        let started = self.start(&files, key, &|| overtaken() || cancelled());
        let mut current = locked(&shared.worker);
        let mut state = locked(&shared.state);
        if overtaken() {
            drop((state, current));
            if let Ok(worker) = started {
                worker.end();
            }
            return Err(SpeechError::new(Code::Cancelled));
        }
        match started {
            Ok(worker) => {
                let fast_24k = worker.ready.codec_decoders.iter().any(|name| name == "fast-24k");
                *state = State::Ready {
                    model: worker.key.model.clone(),
                    precision: worker.key.ask.precision,
                    threads: resolved_irodori_cpu_threads(worker.key.ask.threads),
                    low_memory: worker.key.ask.low_memory,
                    fast_24k,
                };
                *current = Some(worker.clone());
                Ok(worker)
            }
            Err(error) => {
                *state = if error.code() == "cancelled" { State::Stopped } else { State::Failed(error.code().to_owned()) };
                Err(error)
            }
        }
    }

    fn start(&self, files: &Files, key: WorkerKey, cancelled: &dyn Fn() -> bool) -> Result<Arc<Worker>, SpeechError> {
        let launcher = &self.shared.launcher;
        let left = &self.shared.left;
        let args = arguments(files, key.ask);
        // Pin SPEECH_MODEL_DIR to an absolute ASTAROT-owned cache dir so irodori-cpu never touches
        // `~/.cache/speech.cpp/`.
        let env = vec![(OsString::from("SPEECH_MODEL_DIR"), files.cache_dir.clone().into_os_string())];
        let Pipes { input, output, stop, exit } = launcher
            .start(&files.worker, &args, &env)
            .map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerFailed))?;
        let end = || left.end(&*stop, &exit);
        let (ready, reader_stream) = match first_ready_line(output, READY_TIMEOUT, cancelled) {
            Ok(pair) => pair,
            Err(error) => {
                drop(input);
                end();
                return Err(error);
            }
        };
        let (sender, events) = channel();
        let alive = Arc::new(AtomicBool::new(true));
        let reading = alive.clone();
        let reader = thread::Builder::new().name("astarot-irodori-read".into()).spawn(move || {
            let mut reader = reader_stream;
            while let Ok(Some(line)) = read_bounded_line(&mut reader, MAX_LINE_BYTES) {
                if line.trim().is_empty() {
                    continue;
                }
                if sender.send(parse_event(&line)).is_err() {
                    break;
                }
            }
            reading.store(false, Ordering::SeqCst);
        });
        if reader.is_err() {
            drop(input);
            end();
            return Err(SpeechError::new(Code::IrodoriCpuWorkerFailed));
        }
        Ok(Arc::new(Worker {
            key,
            ready,
            input: Mutex::new(Some(input)),
            events: Mutex::new(events),
            stop,
            exit,
            left: left.clone(),
            alive,
            ended: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
        }))
    }

    /// Synthesizes one message sentence by sentence and yields PCM frames as chunks arrive.
    pub fn synthesize(&self, request: &SpeechRequest, token: &CancelToken, options: &SynthesisOptions) -> Result<Frames, SpeechError> {
        if request.language != "ja" {
            return Err(SpeechError::new(Code::TtsEngineLanguage));
        }
        if is_blank(&request.text) || request.text.chars().count() > MAX_TEXT {
            return Err(SpeechError::new(Code::InvalidText));
        }
        if options.seed.is_some_and(|seed| seed > SAFE_SEED_MAX) {
            return Err(SpeechError::new(Code::InvalidSeed));
        }
        if options.instructions.chars().count() > 4000 || has_unsafe_control(&options.instructions) {
            return Err(SpeechError::new(Code::InvalidInstructions));
        }
        if !valid_voice_caption(&options.voice_caption) {
            return Err(SpeechError::new(Code::InvalidVoiceCaption));
        }
        if !valid_style_tag(&options.style_tag) {
            return Err(SpeechError::new(Code::InvalidStyleTag));
        }
        let pieces = split_text(&request.text);
        if pieces.is_empty() {
            return Err(SpeechError::new(Code::InvalidText));
        }
        let ask = request.irodori_cpu.unwrap_or_default();
        let require_fast_24k = options.codec_decoder.as_deref() == Some("fast-24k");
        let starting = token.clone();
        let worker = self.worker(ask, require_fast_24k, &move || starting.is_set())?;
        token.check()?;

        let voice = request.voice.clone();
        if !worker.ready.voices.iter().any(|v| v == &voice) {
            return Err(SpeechError::new(Code::TtsEngineVoiceMissing));
        }
        let codec_decoder = match options.codec_decoder.as_deref() {
            Some("fast-24k") => {
                if !worker.ready.codec_decoders.iter().any(|c| c == "fast-24k") {
                    return Err(SpeechError::new(Code::IrodoriCpuFastDecoderMissing));
                }
                Some("fast-24k".to_owned())
            }
            Some(name) if worker.ready.codec_decoders.iter().any(|c| c == name) => Some(name.to_owned()),
            _ => None,
        };
        let voice_caption = if voice == "none" && !is_blank(&options.voice_caption) && worker.ready.has_voice_caption {
            Some(options.voice_caption.clone())
        } else {
            None
        };
        let instructions = if !is_blank(&options.instructions) && worker.ready.has_instructions {
            Some(options.instructions.clone())
        } else {
            None
        };
        let style_tag = (!is_blank(&options.style_tag)).then(|| options.style_tag.trim().to_owned());
        let seed = options.seed;

        let inner = CancelToken::new();
        let stopper = inner.clone();
        token.register(move || stopper.cancel());
        let (sender, receiver) = sync_channel::<Item>(AHEAD);
        let producer = inner.clone();
        let shared = self.shared.clone();
        let job = SpeakJob { pieces, voice, seed, instructions, voice_caption, style_tag, codec_decoder };
        thread::Builder::new()
            .name("astarot-irodori-speak".into())
            .spawn(move || produce(&shared, &worker, job, &sender, &producer))
            .map_err(|_| SpeechError::new(Code::IrodoriCpuWorkerFailed))?;
        Ok(Box::new(EngineFrames::new(receiver, token.clone(), inner)))
    }
}

struct SpeakJob {
    pieces: Vec<String>,
    voice: String,
    seed: Option<u64>,
    instructions: Option<String>,
    voice_caption: Option<String>,
    style_tag: Option<String>,
    codec_decoder: Option<String>,
}

fn map_worker_error(option: Option<&str>, requested_fast_24k: bool) -> SpeechError {
    match option {
        Some("voice_caption") => SpeechError::new(Code::TtsVoiceCaptionRefused),
        Some("instructions") => SpeechError::new(Code::TtsInstructionsRefused),
        Some("text") => SpeechError::new(Code::TtsTextRefused),
        Some("voice") => SpeechError::new(Code::TtsEngineVoiceMissing),
        Some("codec_decoder") if requested_fast_24k => SpeechError::new(Code::IrodoriCpuFastDecoderMissing),
        _ => SpeechError::new(Code::TtsEngineSynthesisFailed),
    }
}

fn detach_worker(shared: &Shared, worker: &Worker, fail_code: Option<&'static str>) -> Option<Arc<Worker>> {
    let mut current = locked(&shared.worker);
    if current.as_ref().is_some_and(|w| std::ptr::eq(Arc::as_ptr(w), worker)) {
        let taken = current.take();
        let mut state = locked(&shared.state);
        *state = match fail_code {
            Some(code) => State::Failed(code.to_owned()),
            None => State::Stopped,
        };
        return taken;
    }
    None
}

fn produce(shared: &Shared, worker: &Worker, job: SpeakJob, sender: &SyncSender<Item>, token: &CancelToken) {
    let events = locked(&worker.events);
    let requested_fast_24k = job.codec_decoder.as_deref() == Some("fast-24k");
    for piece in job.pieces {
        if token.is_set() {
            return;
        }
        let id = worker.next_id.fetch_add(1, Ordering::SeqCst).to_string();
        let text = match &job.style_tag {
            Some(tag) => format!("[{tag}]{piece}"),
            None => piece,
        };
        let mut req = Map::new();
        req.insert("type".into(), json!("synthesize"));
        req.insert("id".into(), json!(id));
        req.insert("text".into(), json!(text));
        req.insert("voice".into(), json!(job.voice));
        req.insert("language".into(), json!("ja"));
        if let Some(seed) = job.seed {
            req.insert("seed".into(), json!(seed));
        }
        if let Some(instructions) = &job.instructions {
            req.insert("instructions".into(), json!(instructions));
        }
        if let Some(caption) = &job.voice_caption {
            req.insert("voice_caption".into(), json!(caption));
        }
        if let Some(decoder) = &job.codec_decoder {
            req.insert("codec_decoder".into(), json!(decoder));
        }
        let line = Value::Object(req).to_string();
        if let Err(error) = worker.send_json(&line) {
            if let Some(detached) = detach_worker(shared, worker, Some(Code::IrodoriCpuWorkerExited.as_str())) {
                detached.end();
            }
            put(sender, Item::Error(error), token);
            return;
        }
        loop {
            if token.is_set() {
                // `irodori-cpu worker` (--parallel 1) runs `speak()` synchronously on its stdin
                // thread, so cancelling ends the worker immediately to halt CPU and prevent stale
                // chunks from leaking into a subsequent utterance.
                let detached = detach_worker(shared, worker, None);
                drop(events);
                if let Some(detached) = detached {
                    detached.end();
                } else {
                    worker.end();
                }
                return;
            }
            match events.recv_timeout(Duration::from_millis(20)) {
                Ok(LineEvent::Chunk { id: of, pcm }) if of == id => {
                    let Ok(bytes) = BASE64.decode(pcm.as_bytes()) else {
                        put(sender, Item::Error(SpeechError::new(Code::ExpectedPcm)), token);
                        return;
                    };
                    if bytes.len() % 2 != 0 {
                        put(sender, Item::Error(SpeechError::new(Code::TruncatedPcm)), token);
                        return;
                    }
                    if !bytes.is_empty() && !put(sender, Item::Pcm(bytes, worker.ready.sample_rate), token) {
                        let detached = detach_worker(shared, worker, None);
                        drop(events);
                        if let Some(detached) = detached {
                            detached.end();
                        } else {
                            worker.end();
                        }
                        return;
                    }
                }
                Ok(LineEvent::End { id: of }) if of == id => break,
                Ok(LineEvent::Cancelled { id: of }) if of == id => return,
                Ok(LineEvent::Error { id: of, option, .. }) if of == id => {
                    put(sender, Item::Error(map_worker_error(option.as_deref(), requested_fast_24k)), token);
                    return;
                }
                Ok(LineEvent::Fatal { code }) => {
                    let mapped = if code == "model_file" { Code::IrodoriCpuModelUnsupported } else { Code::IrodoriCpuWorkerFailed };
                    if let Some(detached) = detach_worker(shared, worker, Some(mapped.as_str())) {
                        detached.end();
                    }
                    put(sender, Item::Error(SpeechError::new(mapped)), token);
                    return;
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    if let Some(detached) = detach_worker(shared, worker, Some(Code::IrodoriCpuWorkerExited.as_str())) {
                        detached.end();
                    }
                    put(sender, Item::Error(SpeechError::new(Code::IrodoriCpuWorkerExited)), token);
                    return;
                }
            }
        }
    }
    put(sender, Item::End, token);
}

impl Synthesizer for IrodoriCpu {
    fn synthesize_stream(&self, request: &SpeechRequest, token: &CancelToken, options: &SynthesisOptions) -> Result<Frames, TtsError> {
        Ok(self.synthesize(request, token, options)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicUsize;

    struct QueuePipe {
        chunks: Mutex<VecDeque<Vec<u8>>>,
        closed: AtomicBool,
    }

    impl QueuePipe {
        fn new() -> Arc<Self> {
            Arc::new(Self { chunks: Mutex::new(VecDeque::new()), closed: AtomicBool::new(false) })
        }

        fn push(&self, data: &[u8]) {
            locked(&self.chunks).push_back(data.to_vec());
        }

        fn close(&self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    struct PipeRead {
        pipe: Arc<QueuePipe>,
        current: Vec<u8>,
        pos: usize,
    }

    impl Read for PipeRead {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            loop {
                if self.pos < self.current.len() {
                    let n = buf.len().min(self.current.len() - self.pos);
                    buf[..n].copy_from_slice(&self.current[self.pos..self.pos + n]);
                    self.pos += n;
                    return Ok(n);
                }
                if let Some(next) = locked(&self.pipe.chunks).pop_front() {
                    self.current = next;
                    self.pos = 0;
                    continue;
                }
                if self.pipe.closed.load(Ordering::SeqCst) {
                    return Ok(0);
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    struct PipeWrite {
        pipe: Arc<QueuePipe>,
        on_line: Arc<dyn Fn(&str) + Send + Sync>,
        line: Vec<u8>,
    }

    impl Write for PipeWrite {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.line.extend_from_slice(buf);
            while let Some(pos) = self.line.iter().position(|&b| b == b'\n') {
                let raw: Vec<u8> = self.line.drain(..=pos).collect();
                let text = String::from_utf8_lossy(&raw).trim().to_owned();
                if !text.is_empty() {
                    (self.on_line)(&text);
                }
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for PipeWrite {
        fn drop(&mut self) {
            self.pipe.close();
        }
    }

    type Handler = Arc<dyn Fn(usize, &[OsString], &[(OsString, OsString)], &Arc<QueuePipe>) -> Arc<dyn Fn(&str) + Send + Sync> + Send + Sync>;

    struct FakeLauncher {
        starts: AtomicUsize,
        seen_args: Mutex<Vec<Vec<OsString>>>,
        seen_env: Mutex<Vec<Vec<(OsString, OsString)>>>,
        handler: Handler,
    }

    impl FakeLauncher {
        fn new(handler: Handler) -> Arc<Self> {
            Arc::new(Self {
                starts: AtomicUsize::new(0),
                seen_args: Mutex::new(Vec::new()),
                seen_env: Mutex::new(Vec::new()),
                handler,
            })
        }
    }

    impl Launcher for FakeLauncher {
        fn start(&self, _program: &Path, args: &[OsString], env: &[(OsString, OsString)]) -> io::Result<Pipes> {
            let n = self.starts.fetch_add(1, Ordering::SeqCst);
            locked(&self.seen_args).push(args.to_vec());
            locked(&self.seen_env).push(env.to_vec());
            let out = QueuePipe::new();
            let on_line = (self.handler)(n, args, env, &out);
            let exit = Exit::default();
            let stop_out = out.clone();
            let stop_exit = exit.clone();
            Ok(Pipes {
                input: Box::new(PipeWrite { pipe: out.clone(), on_line, line: Vec::new() }),
                output: Box::new(PipeRead { pipe: out, current: Vec::new(), pos: 0 }),
                stop: Box::new(move || {
                    stop_out.close();
                    stop_exit.tell();
                    true
                }),
                exit,
            })
        }
    }

    fn ready_json(voices: &[&str], decoders: &[&str]) -> String {
        json!({
            "type": "ready",
            "protocol": 4,
            "model": {
                "name": "irodori-tts-v5-pdd4",
                "sample_rate": 48000,
                "voices": voices,
                "low_memory": false,
                "precision": "int8",
                "parallel": 1,
                "options": [
                    { "name": "instructions", "type": "string" },
                    { "name": "voice_caption", "type": "string" },
                    { "name": "codec_decoder", "type": "string", "default": "original", "choices": decoders }
                ]
            }
        })
        .to_string()
            + "\n"
    }

    fn test_files(cache: &Path) -> Files {
        Files {
            worker: PathBuf::from("/fake/irodori-cpu"),
            model: PathBuf::from("/fake/irodori-v5.gguf"),
            voice_file: None,
            fast_24k_source: None,
            cache_dir: cache.to_path_buf(),
        }
    }

    fn test_request(text: &str) -> SpeechRequest {
        SpeechRequest {
            url: String::new(),
            voice: "none".into(),
            language: "ja",
            text: text.into(),
            engine: crate::settings::IRODORI_CPU,
            engine_voice: None,
            coeiroink: None,
            audio_query: None,
            voicevox_device: None,
            irodori_cpu: Some(IrodoriCpuAsk::default()),
        }
    }

    #[test]
    fn synthesizes_sentences_and_passes_options_and_isolated_cache_env() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let received = Arc::new(Mutex::new(Vec::<Value>::new()));
        let seen = received.clone();
        let launcher = FakeLauncher::new(Arc::new(move |_n, _args, _env, out| {
            out.push(ready_json(&["none"], &["original", "w384-48k"]).as_bytes());
            let out = out.clone();
            let seen = seen.clone();
            Arc::new(move |line| {
                let req: Value = serde_json::from_str(line).unwrap();
                let id = req["id"].as_str().unwrap().to_owned();
                locked(&seen).push(req);
                let pcm = BASE64.encode([1u8, 0, 2, 0, 3, 0, 4, 0]);
                out.push((json!({"type": "chunk", "id": id, "seq": 0, "pcm": pcm}).to_string() + "\n").as_bytes());
                out.push((json!({"type": "end", "id": id, "samples": 4, "stop": "complete"}).to_string() + "\n").as_bytes());
            })
        }));
        let files = test_files(&cache);
        let engine = IrodoriCpu::new(launcher.clone(), Arc::new(move || Ok(files.clone())));
        let options = SynthesisOptions {
            saved: true,
            codec_decoder: Some("w384-48k".into()),
            seed: Some(42),
            instructions: String::new(),
            voice_caption: "落ち着いた声".into(),
            style_tag: "calm".into(),
        };
        let frames = engine.synthesize(&test_request("こんにちは。元気ですか。"), &CancelToken::new(), &options).unwrap();
        let got: Vec<_> = frames.collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(got.len(), 2, "two sentences yield two frames");
        assert!(got.iter().all(|f| f.sample_rate() == 48_000 && f.pcm().len() == 8));

        let reqs = locked(&received);
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0]["text"], "[calm]こんにちは。");
        assert_eq!(reqs[1]["text"], "[calm]元気ですか。");
        assert_eq!(reqs[0]["voice"], "none");
        assert_eq!(reqs[0]["seed"], 42);
        assert_eq!(reqs[0]["voice_caption"], "落ち着いた声");
        assert_eq!(reqs[0]["codec_decoder"], "w384-48k");

        let args = &locked(&launcher.seen_args)[0];
        assert!(args.iter().all(|a| a != "--codec-decoder"), "never pass --codec-decoder on CLI");
        let env = &locked(&launcher.seen_env)[0];
        assert_eq!(env, &[(OsString::from("SPEECH_MODEL_DIR"), cache.into_os_string())]);
        engine.stop();
    }

    #[test]
    fn fast_24k_without_downloaded_model_fails_before_starting_worker() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = FakeLauncher::new(Arc::new(|_, _, _, _| Arc::new(|_| {})));
        let files = test_files(dir.path());
        let engine = IrodoriCpu::new(launcher.clone(), Arc::new(move || Ok(files.clone())));
        let options = SynthesisOptions { codec_decoder: Some("fast-24k".into()), ..SynthesisOptions::default() };
        let err = engine.synthesize(&test_request("テスト"), &CancelToken::new(), &options).err().unwrap();
        assert_eq!(err.code(), "irodori_cpu_fast_decoder_missing");
        assert_eq!(launcher.starts.load(Ordering::SeqCst), 0, "no worker launched when fast-24k is missing");
    }

    #[test]
    fn maps_worker_option_errors_and_fatal_model_error() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = FakeLauncher::new(Arc::new(|n, _, _, out| {
            if n == 0 {
                out.push((json!({"type": "fatal", "error": {"code": "model_file", "message": "not v5"}}).to_string() + "\n").as_bytes());
                return Arc::new(|_| {});
            }
            out.push(ready_json(&["none"], &["original"]).as_bytes());
            let out = out.clone();
            Arc::new(move |line| {
                let req: Value = serde_json::from_str(line).unwrap();
                let id = req["id"].as_str().unwrap().to_owned();
                out.push((json!({"type": "error", "id": id, "error": {"code": "invalid_argument", "option": "voice_caption", "message": "too long"}}).to_string() + "\n").as_bytes());
            })
        }));
        let files = test_files(dir.path());
        let engine = IrodoriCpu::new(launcher, Arc::new(move || Ok(files.clone())));
        let err = engine.prepare(IrodoriCpuAsk::default(), false, &|| false).unwrap_err();
        assert_eq!(err.code(), "irodori_cpu_model_unsupported");

        let frames = engine.synthesize(&test_request("テスト"), &CancelToken::new(), &SynthesisOptions::default()).unwrap();
        let err = frames.collect::<Result<Vec<_>, _>>().unwrap_err();
        assert_eq!(err.code(), "tts_voice_caption_refused");
        engine.stop();
    }

    #[test]
    fn cancel_stops_worker_immediately_so_stale_chunks_never_leak() {
        let dir = tempfile::tempdir().unwrap();
        let (sent_tx, sent_rx) = channel();
        let sent_tx = Mutex::new(Some(sent_tx));
        let launcher = FakeLauncher::new(Arc::new(move |_n, _, _, out| {
            out.push(ready_json(&["none"], &["original"]).as_bytes());
            let tx = locked(&sent_tx).take();
            Arc::new(move |_line| {
                if let Some(tx) = &tx {
                    let _ = tx.send(());
                }
                // Intentionally never answers: simulates long CPU synthesis when Stop is pressed.
            })
        }));
        let files = test_files(dir.path());
        let engine = IrodoriCpu::new(launcher.clone(), Arc::new(move || Ok(files.clone())));
        let token = CancelToken::new();
        let mut frames = engine.synthesize(&test_request("テスト"), &token, &SynthesisOptions::default()).unwrap();
        sent_rx.recv_timeout(Duration::from_secs(2)).expect("worker received synthesize request");
        token.cancel();
        let err = frames.next().unwrap().unwrap_err();
        assert_eq!(err.code(), "cancelled");
        for _ in 0..50 {
            if engine.placement().is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(engine.placement().is_none(), "cancelled worker is stopped and detached");
    }

    #[test]
    fn restarts_worker_when_parameters_change() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = FakeLauncher::new(Arc::new(|_n, _, _, out| {
            out.push(ready_json(&["none"], &["original"]).as_bytes());
            Arc::new(|_| {})
        }));
        let files = test_files(dir.path());
        let engine = IrodoriCpu::new(launcher.clone(), Arc::new(move || Ok(files.clone())));
        engine.prepare(IrodoriCpuAsk { precision: IrodoriPrecision::Int8, threads: Some(4), low_memory: false }, false, &|| false).unwrap();
        assert_eq!(launcher.starts.load(Ordering::SeqCst), 1);
        // Same parameters reuse the running worker.
        engine.prepare(IrodoriCpuAsk { precision: IrodoriPrecision::Int8, threads: Some(4), low_memory: false }, false, &|| false).unwrap();
        assert_eq!(launcher.starts.load(Ordering::SeqCst), 1);
        // Changed low_memory restarts the worker.
        engine.prepare(IrodoriCpuAsk { precision: IrodoriPrecision::Int8, threads: Some(4), low_memory: true }, false, &|| false).unwrap();
        assert_eq!(launcher.starts.load(Ordering::SeqCst), 2);
        let second_args = &locked(&launcher.seen_args)[1];
        assert!(second_args.iter().any(|a| a == "--low-memory"));
        engine.stop();
    }

    #[test]
    fn fast_weights_layout_matches_upstream_count_and_slice_size() {
        let weights = fast_weights();
        // 2 (in_proj) + 3*(5+2+3+4) + 5*(3+3+4) + 3 (norm + head) = 2 + 42 + 50 + 3 = 97 tensors
        assert_eq!(weights.len(), 97);
        let expected_slice: usize = weights.iter().map(|w| w.bytes() + 128).sum::<usize>() - 128;
        assert_eq!(expected_slice, FAST_24K_SLICE_LEN);
    }
}
