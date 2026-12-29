//! The RVC worker process (`astarot-rvc-worker`, [`rvc_process.py`]) and its pipes.
//!
//! Reads and writes run on threads of their own, so that a stalled worker never blocks the
//! owner: the owner waits on a channel with a deadline, and a stop ends the child, which
//! ends both threads.
//!
//! [`rvc_process.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/rvc_process.py

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use astarot_ops::process::OwnedChild;

use crate::code::Code;
use crate::error::Error;
use crate::protocol::{read_packet, Info};

/// What the worker reads from the runtime folder besides `lib/`.
pub const ASSETS: [&str; 3] = ["hubert_base/config.json", "hubert_base/pytorch_model.bin", "rmvpe/rmvpe.onnx"];

/// ONNX Runtime's library in a runtime's `lib/`.
pub fn ort_library() -> &'static str {
    if cfg!(windows) {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so"
    }
}

/// The worker's file name in the shipped `build/` folder.
pub fn worker_name() -> &'static str {
    if cfg!(windows) {
        "astarot-rvc-worker.exe"
    } else {
        "astarot-rvc-worker"
    }
}

/// The files the worker refuses to start without. A runtime of the earlier Python kind
/// (venv, engine) has none of `lib/` and must be set up again.
pub fn runtime_complete(runtime: &Path) -> bool {
    runtime.join("lib").join(ort_library()).is_file() && ASSETS.iter().all(|name| runtime.join("assets").join(name).is_file())
}

/// One conversion's choices, checked (`RVCProcess`).
#[derive(Debug, Clone, PartialEq)]
pub struct RvcOptions {
    pub runtime: PathBuf,
    pub model: PathBuf,
    /// Empty: no index.
    pub index: String,
    pub pitch: i64,
    pub index_rate: f64,
    pub protect: f64,
    pub filter_radius: u8,
    pub rms_mix_rate: f64,
    /// `auto`, `cuda`, `directml` or `cpu` (the worker's `--device`).
    pub device: String,
    /// The `lib/` of the app's DirectML runtime (the DirectML build of ONNX Runtime and
    /// `DirectML.dll`) when it is set up: the worker's `--directml`. The owner finds it; a start
    /// never names it.
    pub directml: Option<PathBuf>,
    /// CPU threads per network; 0 lets the worker choose.
    pub threads: u32,
    /// The causal input high-pass (`--highpass on|off`).
    pub highpass: bool,
    /// The length of the blocks the microphone is cut into and converted in, in ms
    /// (`--block-ms`; [`crate::protocol::Block`]), or [`AUTO_BLOCK_MS`]: the worker chooses.
    pub block_ms: u32,
    /// Where the worker keeps the lengths it chose ([`BLOCK_CACHE_FILE`] beside the runtime
    /// folder), so it times the GPU once per voice model and GPU (`--block-cache`). Set by the
    /// owner, never by a start.
    pub block_cache: Option<PathBuf>,
}

/// The worker's file of chosen block lengths, beside the RVC runtime folder
/// (`<state>/vc_runtimes/rvc-block-lengths.json`). It holds hashed keys and lengths only.
pub const BLOCK_CACHE_FILE: &str = "rvc-block-lengths.json";
/// Beside [`BLOCK_CACHE_FILE`]: asks the worker to time the GPU again on the next automatic
/// start that would use a kept length (the user chose Automatic again, #531). The worker keeps
/// the new length for that start's voice model and GPU and removes this file.
pub const BLOCK_REMEASURE_FILE: &str = "rvc-block-lengths.remeasure";

/// Asks for the GPU to be timed again at the next automatic start ([`BLOCK_REMEASURE_FILE`] in
/// `runtimes_root`, `<state>/vc_runtimes`).
pub fn ask_block_timing(runtimes_root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(runtimes_root)?;
    std::fs::write(runtimes_root.join(BLOCK_REMEASURE_FILE), b"")
}

/// What the worker's `--device` takes. `directml` runs on Windows with the DirectML runtime.
pub const DEVICES: [&str; 4] = ["auto", "cuda", "directml", "cpu"];
/// The most CPU threads per network a start may ask for.
pub const MAX_THREADS: u32 = 64;
/// A start's `block_ms` that leaves the block to the worker (`--block-ms auto`, #531): on a
/// GPU the shortest it converts in time with room to spare, timed before `ready`, which then
/// says the block. A fixed 40 ms block took longer to convert than it lasts on a slower GPU (an
/// RTX 3060 Ti over Thunderbolt) and was dropped block after block.
pub const AUTO_BLOCK_MS: u32 = 0;
/// The block of a start that does not choose one: the worker's choice (decided 2026-11-20).
pub const DEFAULT_BLOCK_MS: u32 = AUTO_BLOCK_MS;

/// Python's `str()` of the index rate: `0` for an int, `0.5`, `1.0` for floats.
pub fn rate_text(rate: f64, was_integer: bool) -> String {
    if was_integer {
        format!("{}", rate as i64)
    } else if rate.fract() == 0.0 {
        format!("{rate:.1}")
    } else {
        format!("{rate}")
    }
}

/// The worker's arguments.
pub fn arguments(options: &RvcOptions, rate_text: &str, session: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--runtime".into(),
        options.runtime.to_string_lossy().into_owned(),
        "--model".into(),
        options.model.to_string_lossy().into_owned(),
        "--session".into(),
        session.into(),
        "--index".into(),
        options.index.clone(),
        "--pitch".into(),
        options.pitch.to_string(),
        "--index-rate".into(),
        rate_text.into(),
        "--block-ms".into(),
        if options.block_ms == AUTO_BLOCK_MS { "auto".into() } else { options.block_ms.to_string() },
        "--device".into(),
        options.device.clone(),
        "--highpass".into(),
        (if options.highpass { "on" } else { "off" }).into(),
    ];
    // Keep the old command line when the new controls are bypassed.
    if options.protect != 0.5 { args.extend(["--protect".into(), options.protect.to_string()]); }
    if options.filter_radius != 0 { args.extend(["--filter-radius".into(), options.filter_radius.to_string()]); }
    if options.rms_mix_rate != 1.0 { args.extend(["--rms-mix-rate".into(), options.rms_mix_rate.to_string()]); }
    // Without `--threads` the worker picks the count for the device it ends up on.
    if options.threads > 0 {
        args.extend(["--threads".into(), options.threads.to_string()]);
    }
    // Only the worker's own choice is kept.
    if let (AUTO_BLOCK_MS, Some(cache)) = (options.block_ms, &options.block_cache) {
        args.extend(["--block-cache".into(), cache.to_string_lossy().into_owned()]);
    }
    // Given whenever it is set up: `auto` may convert there too.
    if let Some(directml) = &options.directml {
        args.extend(["--directml".into(), directml.to_string_lossy().into_owned()]);
    }
    args
}

/// How long [`WorkerPipe::end`] waits after closing stdin for a clean EOF exit before
/// terminating and killing the worker.
const EOF_GRACE: Duration = Duration::from_millis(250);
/// How long after worker cleanup begins a slow-exiting worker (for example ONNX Runtime DirectML
/// tearing down DX12 handles on Windows, #1949) may take to exit before reporting
/// `vc_cleanup_failed` (matching `speech_server::END_CHECK_LIMIT`, #1786).
pub const END_CHECK_LIMIT: Duration = Duration::from_secs(30);
/// How often [`WorkerPipe::wait_until_gone`] polls `try_wait` while waiting for a late exit.
pub(crate) const END_CHECK_EVERY: Duration = Duration::from_millis(50);

type Packet = Result<(Info, Vec<u8>), Error>;

/// A started worker with its pipes.
pub struct WorkerPipe {
    owned: OwnedChild,
    packets: Receiver<Packet>,
    writes: Option<Sender<Vec<u8>>>,
    write_failed: Arc<AtomicBool>,
    ended: bool,
}

impl WorkerPipe {
    /// Start `binary` with `args`. Its error stream is not kept: it could hold paths.
    pub fn start(binary: &Path, args: &[String], cwd: Option<&Path>) -> std::io::Result<Self> {
        let mut command = Command::new(binary);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        // Under the AppImage, the host's environment rather than the GUI's (#924, item 22).
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        let owned = OwnedChild::spawn(command)?;
        let mut stdout = owned.take_stdout().expect("piped");
        let mut stdin = owned.take_stdin().expect("piped");
        let (packet_sender, packets) = channel();
        thread::Builder::new().name("astarot-vc-read".into()).spawn(move || loop {
            let packet = read_packet(&mut stdout);
            let failed = packet.is_err();
            if packet_sender.send(packet).is_err() || failed {
                return;
            }
        })?;
        let (writes, write_queue) = channel::<Vec<u8>>();
        let write_failed = Arc::new(AtomicBool::new(false));
        let failed = write_failed.clone();
        thread::Builder::new().name("astarot-vc-write".into()).spawn(move || {
            while let Ok(bytes) = write_queue.recv() {
                if stdin.write_all(&bytes).and_then(|()| stdin.flush()).is_err() {
                    failed.store(true, Ordering::SeqCst);
                    return;
                }
            }
            // The queue closed: dropping stdin is the worker's end of input.
        })?;
        Ok(Self { owned, packets, writes: Some(writes), write_failed, ended: false })
    }

    /// The next packet within `timeout`, calling `check` about every 20 ms. `check`'s failure is
    /// the caller's own and comes back as it is; the pipe's are the caller's from [`Error`].
    pub fn read<E: From<Error>>(&self, timeout: Duration, check: &mut dyn FnMut() -> Result<(), E>) -> Result<(Info, Vec<u8>), E> {
        let deadline = Instant::now() + timeout;
        loop {
            check()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::new(Code::VcWorkerStalled).into());
            }
            match self.packets.recv_timeout(remaining.min(Duration::from_millis(20))) {
                Ok(packet) => {
                    check()?;
                    return packet.map_err(E::from);
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(Error::new(Code::VcWorkerEof).into()),
            }
        }
    }

    /// Queue bytes for the worker. Never waits for the pipe.
    pub fn send(&self, bytes: Vec<u8>) -> Result<(), Error> {
        if self.write_failed.load(Ordering::SeqCst) {
            return Err(Code::VcWorkerEof.into());
        }
        match &self.writes {
            Some(writes) if writes.send(bytes).is_ok() => Ok(()),
            _ => Err(Code::VcWorkerEof.into()),
        }
    }

    /// Whether the worker has ended.
    pub fn exited(&mut self) -> bool {
        !self.owned.running()
    }

    /// End the worker: close its input, give it a brief grace window to exit cleanly on EOF, then
    /// terminate and kill. False when its end could not be confirmed yet (it may still exit during
    /// a later wait, see [`Self::wait_until_gone`]).
    pub fn end(&mut self) -> bool {
        self.writes = None;
        self.ended = true;
        if matches!(self.owned.wait_timeout(EOF_GRACE), Ok(Some(_))) {
            return true;
        }
        self.owned.end(Duration::from_millis(500))
    }

    /// Polls until the worker has exited or `deadline` passes. Returns true once reaped.
    pub fn wait_until_gone(&mut self, deadline: Instant) -> bool {
        loop {
            if self.exited() {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            thread::sleep(END_CHECK_EVERY.min(left));
        }
    }

    /// Ends the worker and, if its exit is not yet confirmed, waits up to `limit` from the start
    /// of cleanup for the OS to finish reaping it (#1949).
    pub fn end_within(&mut self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        self.end() || self.wait_until_gone(deadline)
    }
}

impl Drop for WorkerPipe {
    fn drop(&mut self) {
        if !self.ended {
            self.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::rvc_options;
    use serde_json::json;

    fn base() -> serde_json::Value {
        json!({ "engine": "rvc", "runtime": "/r", "model": "/v.pth", "index": "", "pitch": 2, "index_rate": 0 })
    }

    #[test]
    fn older_starts_without_the_worker_choices_keep_the_workers_defaults() {
        let (options, rate) = rvc_options(&base()).unwrap();
        assert_eq!((options.device.as_str(), options.threads, options.highpass), ("auto", 0, true));
        let args = arguments(&options, &rate, "s");
        assert_eq!(args[args.len() - 4..], ["--device", "auto", "--highpass", "on"], "no --threads: the worker picks");
        // The block is always passed: the worker's choice unless the start chose one (#531).
        assert_eq!(args[args.len() - 6..args.len() - 4], ["--block-ms", "auto"]);
        let mut zero = base();
        zero["block_ms"] = json!(0);
        let (options, rate) = rvc_options(&zero).unwrap();
        assert_eq!(options.block_ms, AUTO_BLOCK_MS, "0 asks for the worker's choice");
        assert!(arguments(&options, &rate, "s").windows(2).any(|pair| pair == ["--block-ms", "auto"]));
        // Where the worker keeps its choice: only for its own choice, and only as the owner says.
        assert_eq!(options.block_cache, None, "a start never names the file");
        let mut options = options;
        options.block_cache = Some(PathBuf::from("/state/vc_runtimes").join(BLOCK_CACHE_FILE));
        assert!(arguments(&options, &rate, "s").windows(2).any(|pair| pair[0] == "--block-cache" && pair[1].ends_with(BLOCK_CACHE_FILE)));
        options.block_ms = 80;
        assert!(!arguments(&options, &rate, "s").contains(&"--block-cache".to_string()));
        let mut sneaky = base();
        sneaky["block_cache"] = json!("/elsewhere");
        assert_eq!(rvc_options(&sneaky).unwrap_err(), crate::Code::VcOptionsInvalid);
    }

    #[test]
    fn choosing_automatic_again_asks_the_worker_to_time_the_gpu_again() {
        // The worker finds the request beside its cache file, by the cache file's name (#531).
        assert_eq!(Path::new(BLOCK_CACHE_FILE).with_extension("remeasure"), Path::new(BLOCK_REMEASURE_FILE));
        let root = std::env::temp_dir().join(format!("vc-runtimes-remeasure-{}", std::process::id())).join("vc_runtimes");
        let _ = std::fs::remove_dir_all(&root);
        ask_block_timing(&root).unwrap();
        assert!(root.join(BLOCK_REMEASURE_FILE).is_file(), "made with its folder");
        ask_block_timing(&root).unwrap();
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn the_worker_choices_reach_its_arguments() {
        let mut value = base();
        value["device"] = json!("cpu");
        value["threads"] = json!(6);
        value["highpass"] = json!(false);
        value["block_ms"] = json!(80);
        let (options, rate) = rvc_options(&value).unwrap();
        let args = arguments(&options, &rate, "s");
        assert_eq!(args[args.len() - 8..], ["--block-ms", "80", "--device", "cpu", "--highpass", "off", "--threads", "6"]);
    }

    #[test]
    fn the_directml_runtime_reaches_the_worker_when_the_owner_found_it() {
        let mut value = base();
        value["device"] = json!("directml");
        let (mut options, rate) = rvc_options(&value).unwrap();
        assert_eq!((options.device.as_str(), options.directml.as_deref()), ("directml", None), "a start never names the folder");
        assert!(!arguments(&options, &rate, "s").contains(&"--directml".to_string()));
        options.directml = Some(PathBuf::from("/state/vc_runtimes/onnxruntime-directml/lib"));
        let args = arguments(&options, &rate, "s");
        assert_eq!(args[args.len() - 2..], ["--directml", "/state/vc_runtimes/onnxruntime-directml/lib"]);
        // A start cannot sneak the folder in.
        let mut sneaky = base();
        sneaky["directml"] = json!("/elsewhere");
        assert_eq!(rvc_options(&sneaky).unwrap_err(), crate::Code::VcOptionsInvalid);
    }

    #[test]
    fn bad_worker_choices_are_refused() {
        for (key, bad) in [("device", json!("gpu")), ("device", json!(null)), ("device", json!("DirectML")), ("threads", json!(-1)), ("threads", json!(65)), ("threads", json!(1.5)),
            ("highpass", json!("on")), ("other", json!(1)), ("block_ms", json!(30)), ("block_ms", json!(-40)), ("block_ms", json!(220)),
            ("block_ms", json!(40.0)), ("block_ms", json!(0.0)), ("block_ms", json!("40")), ("block_ms", json!("auto")), ("block_ms", json!(null))]
        {
            let mut value = base();
            value[key] = bad.clone();
            assert_eq!(rvc_options(&value).unwrap_err(), crate::Code::VcOptionsInvalid, "{key}={bad}");
        }
        let mut missing = base();
        missing.as_object_mut().unwrap().remove("pitch");
        assert!(rvc_options(&missing).is_err());
    }

    #[test]
    fn adjustments_keep_the_old_command_until_changed() {
        let old = base();
        let (options, rate) = rvc_options(&old).unwrap();
        let before = arguments(&options, &rate, "s");
        let mut value = old;
        for (key, flag, default, changed, bad) in [
            ("protect", "--protect", json!(0.5), json!(0.33), json!(0.51)),
            ("filter_radius", "--filter-radius", json!(0), json!(7), json!(2.5)),
            ("rms_mix_rate", "--rms-mix-rate", json!(1), json!(0.25), json!(-0.1)),
        ] {
            assert!(!before.iter().any(|arg| arg == flag));
            value[key] = bad;
            assert!(rvc_options(&value).is_err());
            value[key] = default;
            let (options, rate) = rvc_options(&value).unwrap();
            assert_eq!(arguments(&options, &rate, "s"), before);
            value[key] = changed.clone();
            let (options, rate) = rvc_options(&value).unwrap();
            assert!(arguments(&options, &rate, "s").windows(2).any(|p| p[0] == flag && p[1] == changed.to_string()));
            value.as_object_mut().unwrap().remove(key);
        }
    }

    #[test]
    fn the_index_rate_reaches_the_worker_as_python_wrote_it() {
        // `str(index_rate)`: an integer as one, a float with its fraction, a whole float as `1.0`.
        for (rate, text) in [(json!(0), "0"), (json!(1), "1"), (json!(1.0), "1.0"), (json!(0.0), "0.0"), (json!(0.5), "0.5"), (json!(0.75), "0.75")] {
            let mut value = base();
            value["index"] = json!("/v.index");
            value["index_rate"] = rate.clone();
            let (options, written) = rvc_options(&value).unwrap();
            assert_eq!(written, text, "{rate}");
            assert!(arguments(&options, &written, "s").windows(2).any(|pair| pair == ["--index-rate", text]), "{rate}");
        }
    }
}
