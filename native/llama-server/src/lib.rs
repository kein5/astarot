//! One owned llama.cpp server (`llama-server`) that runs a translation LLM such as
//! TranslateGemma (ADR-015, stage 3 of docs/records/translation-llm-runtime-plan.md).
//!
//! The translation's server is hosted here, apart from the speech.cpp servers of
//! `astarot-speech-server` and their profiles (#1349). It is owned the way a speech.cpp server is
//! (`astarot_speech_server::server`), with the same loopback client, start environment and server
//! states, which both take from `astarot-server-runner` (#1478): a separate process on the numeric
//! loopback address, port 0 (the port is read from the line the server prints when it listens),
//! checked with `/health`, stopped with the app, and watched until it ends. The executable is not
//! bundled: the app fetches it after the user's consent
//! (`astarot_voice_conversion::runtime::llamacpp_runtime`).
//!
//! The device is named the way the speech.cpp servers name theirs: `cpu`, `auto`, `gpu` or a
//! Vulkan device (`Vulkan1`). `auto` and `gpu` take the GPU speech.cpp would take
//! ([`astarot_server_runner::devices::preferred_gpu`]), found in llama.cpp's own list by its name
//! and description, so that both servers use the same GPU even where the two number them apart.
//!
//! Each start has its own API key (`LLAMA_API_KEY`, never on the command line): the server
//! answers others on the PC only at `/health`. Nothing here logs or returns what the server
//! prints, the model's path, the key or any text; a failure is one of the fixed codes of [`Code`]
//! (`code.rs`), and why it happened goes to the diagnostic log as fixed names and numbers only
//! (`cause.rs`, #1796).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use astarot_error_codes::{Detail, DiagnosticCause};
use astarot_ops::process::{run, Keep, OwnedChild};
use serde_json::Value;

use astarot_server_runner::devices::{is_named_gpu, not_a_compute_gpu, preferred_gpu};
use astarot_server_runner::http::{request, Body};
use astarot_server_runner::{command, Environment};

/// The states of a server, the ones the speech.cpp servers go through.
pub use astarot_server_runner::State;

mod cause;
pub mod code;

use cause::{Failure, CLEANUP, LAUNCH, OUTPUT, READY};
pub use code::Code;

/// How long a server may take from its start to its first answer: it reads the whole model
/// (about 3 GB for TranslateGemma 4B in 4 bits) before it listens.
pub const START_TIMEOUT: Duration = Duration::from_secs(300);
/// The context a translation needs: TranslateGemma takes 2K tokens of input.
pub const CONTEXT: u32 = 2048;
const LINE_LIMIT: usize = 65536;

/// Where the model runs: llama.cpp's device name (`Vulkan1`), or the CPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Device {
    Cpu,
    Gpu(String),
}

/// A GPU in what `llama-server --list-devices` prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub description: String,
}

/// The lines `  Vulkan0: NVIDIA GeForce RTX 3060 Ti (8238 MiB, 7460 MiB free)`.
pub fn parse_list(text: &str) -> Vec<Listed> {
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.trim().split_once(": ")?;
            if !is_named_gpu(name) {
                return None;
            }
            let description = rest.rsplit_once(" (").map_or(rest, |(description, _)| description).trim();
            Some(Listed { name: name.to_owned(), description: description.to_owned() })
        })
        .collect()
}

/// The GPUs `binary --list-devices` prints, or None when it did not run to its end.
pub fn list_devices(binary: &Path, environment: &Environment) -> Option<Vec<Listed>> {
    let mut command = command(binary, environment);
    command.arg("--list-devices");
    let output = run(command, Keep::First(256 * 1024), Keep::First(256 * 1024), Duration::from_secs(30)).ok()?;
    let text = [output.stdout.bytes, output.stderr.bytes].concat();
    output.status.success().then(|| parse_list(&String::from_utf8_lossy(&text)))
}

/// The device for a setting as the speech.cpp servers name it.
///
/// - `cpu`: the CPU.
/// - `Vulkan<N>`: that device of speech.cpp's list, found in llama.cpp's by name and description
///   (by description alone when the two number it apart). Missing:
///   [`Code::LlamaServerDeviceMissing`].
/// - `auto` and `gpu`: the GPU speech.cpp would choose ([`preferred_gpu`]: a separate GPU, the
///   one with the most memory), found the same way. Without one, `auto` is the CPU and `gpu`
///   fails. Without speech.cpp's list (`speech` None), the first GPU llama.cpp lists that can
///   compute; llama.cpp lists separate GPUs only when there are any.
///
/// `speech` is the rows of `speech devices --json`; `listed`, llama.cpp's own list.
pub fn choose_device(asked: &str, speech: Option<&[Value]>, listed: &[Listed]) -> Result<Device, Code> {
    let described = |name: &str| -> Option<String> {
        speech?.iter().find(|row| row.get("name").and_then(Value::as_str) == Some(name))?.get("description")?.as_str().map(str::to_owned)
    };
    // speech.cpp's device in llama.cpp's list.
    let found = |name: &str| -> Option<Device> {
        match described(name) {
            Some(description) => listed
                .iter()
                .find(|gpu| gpu.name == name && gpu.description == description)
                .or_else(|| listed.iter().find(|gpu| gpu.description == description))
                .map(|gpu| Device::Gpu(gpu.name.clone())),
            None if speech.is_none() => listed.iter().find(|gpu| gpu.name == name).map(|gpu| Device::Gpu(gpu.name.clone())),
            None => None,
        }
    };
    match asked {
        "cpu" => Ok(Device::Cpu),
        "auto" | "gpu" => {
            let chosen = match speech {
                Some(rows) => preferred_gpu(rows).and_then(|name| found(&name)),
                None => listed.iter().find(|gpu| !not_a_compute_gpu(&gpu.description)).map(|gpu| Device::Gpu(gpu.name.clone())),
            };
            match chosen {
                Some(device) => Ok(device),
                None if asked == "auto" => Ok(Device::Cpu),
                None => Err(Code::LlamaServerDeviceMissing),
            }
        }
        name if is_named_gpu(name) => found(name).ok_or(Code::LlamaServerDeviceMissing),
        _ => Err(Code::LlamaServerDeviceMissing),
    }
}

/// What a server is started with.
#[derive(Clone, Debug)]
pub struct Options {
    pub binary: PathBuf,
    pub model: PathBuf,
    pub device: Device,
    /// Sent as `LLAMA_API_KEY`; every request but `/health` must carry it.
    pub api_key: String,
    pub environment: Environment,
    pub start_timeout: Duration,
}

/// What the owner is told when the server ends: None after a stop it asked for, else the code.
pub type OnEnd = Box<dyn Fn(Option<Code>) + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    pub state: State,
    /// `http://127.0.0.1:<port>` while the server is ready.
    pub base_url: Option<String>,
    pub error_code: Option<Code>,
}

struct Shared {
    health: Health,
    started: bool,
    /// The run has ended and told it: its state, its child, its hook. A `close` waits for this,
    /// within its time limit.
    finished: bool,
    /// After `finished`: the run has also written its causes, and its thread is about to return.
    written: bool,
    thread: Option<(ThreadId, JoinHandle<()>)>,
    child: Option<Arc<OwnedChild>>,
    cleanup_ok: bool,
}

struct Inner {
    options: Options,
    on_end: Option<OnEnd>,
    stop: AtomicBool,
    shared: Mutex<Shared>,
    changed: Condvar,
}

/// A llama.cpp server that is started at most once. A restart is a new `LlamaServer`.
pub struct LlamaServer {
    inner: Arc<Inner>,
}

impl LlamaServer {
    pub fn new(options: Options, on_end: Option<OnEnd>) -> LlamaServer {
        let health = Health { state: State::Stopped, base_url: None, error_code: None };
        LlamaServer {
            inner: Arc::new(Inner {
                options,
                on_end,
                stop: AtomicBool::new(false),
                shared: Mutex::new(Shared { health, started: false, finished: false, written: false, thread: None, child: None, cleanup_ok: true }),
                changed: Condvar::new(),
            }),
        }
    }

    pub fn health(&self) -> Health {
        self.inner.shared.lock().unwrap().health.clone()
    }

    pub fn device(&self) -> &Device {
        &self.inner.options.device
    }

    pub fn start(&self) -> Result<(), Code> {
        let mut shared = self.inner.shared.lock().unwrap();
        if shared.started || self.inner.stop.load(Ordering::SeqCst) {
            return Err(Code::LlamaServerSingleUse);
        }
        shared.started = true;
        shared.health.state = State::Preparing;
        let inner = self.inner.clone();
        match std::thread::Builder::new().name("astarot-llama-server".into()).spawn(move || inner.run()) {
            Ok(thread) => shared.thread = Some((thread.thread().id(), thread)),
            Err(error) => {
                shared.health = Health { state: State::Failed, base_url: None, error_code: Some(Code::LlamaServerLaunchFailed) };
                shared.finished = true;
                shared.written = true;
                self.inner.changed.notify_all();
                drop(shared);
                Failure::io(Code::LlamaServerLaunchFailed, LAUNCH, "thread_spawn_failed", &error).report();
            }
        }
        Ok(())
    }

    /// Waits until the server is ready (its base URL) or has ended (its code).
    pub fn wait_ready(&self, timeout: Duration) -> Result<String, Code> {
        let shared = self.inner.shared.lock().unwrap();
        let (shared, _) = self
            .inner
            .changed
            .wait_timeout_while(shared, timeout, |shared| shared.health.state == State::Preparing)
            .unwrap();
        match (&shared.health.state, &shared.health.base_url) {
            (State::Ready, Some(url)) => Ok(url.clone()),
            (State::Preparing, _) => Err(Code::LlamaServerStartTimeout),
            _ => Err(shared.health.error_code.unwrap_or(Code::LlamaServerExited)),
        }
    }

    /// Asks the server to end. It returns at once; `close` waits for the end.
    pub fn stop(&self) {
        let mut shared = self.inner.shared.lock().unwrap();
        self.inner.stop.store(true, Ordering::SeqCst);
        shared.health.base_url = None;
        if matches!(shared.health.state, State::Preparing | State::Ready) {
            shared.health.state = State::Stopping;
        }
        self.inner.changed.notify_all();
    }

    /// Stops and waits. True when the run ended within `timeout`, its hook included, and the
    /// server's child is known to be gone. The causes the run writes after its end do not change
    /// the answer: its thread is joined once they are written within the time left, and is left
    /// to end by itself otherwise.
    pub fn close(&self, timeout: Duration) -> bool {
        self.stop();
        let deadline = Instant::now() + timeout;
        let thread = {
            let shared = self.inner.shared.lock().unwrap();
            match &shared.thread {
                Some((id, _)) if *id == std::thread::current().id() => return false,
                _ => {}
            }
            let (shared, _) = self.inner.changed.wait_timeout_while(shared, timeout, |shared| shared.started && !shared.finished).unwrap();
            if shared.started && !shared.finished {
                return false;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let (mut shared, _) = self.inner.changed.wait_timeout_while(shared, left, |shared| shared.thread.is_some() && !shared.written).unwrap();
            let written = shared.written;
            shared.thread.take().filter(|_| written)
        };
        if let Some((_, thread)) = thread {
            let _ = thread.join();
        }
        self.inner.shared.lock().unwrap().cleanup_ok
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        // The child must not outlive its owner; the watch ends it.
        self.stop();
    }
}

/// `\x1b[...m` colour codes removed.
fn strip_ansi(line: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(line);
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            while chars.peek().is_some_and(|c| c.is_ascii_digit() || *c == ';') {
                chars.next();
            }
            if chars.peek() == Some(&'m') {
                chars.next();
                continue;
            }
        }
        clean.push(c);
    }
    clean.into_bytes()
}

/// The port in `... listening on http://127.0.0.1:<port>`, which ends the line.
fn ready_port(line: &[u8]) -> Option<Result<u16, Code>> {
    const MARK: &[u8] = b"listening on http://127.0.0.1:";
    let at = line.windows(MARK.len()).position(|window| window == MARK)?;
    let rest = &line[at + MARK.len()..];
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits == 0 || digits > 5 || rest[digits..].iter().any(|byte| !byte.is_ascii_whitespace()) {
        return None;
    }
    let port: u32 = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
    Some(u16::try_from(port).ok().filter(|port| *port != 0).ok_or(Code::LlamaServerProtocol))
}

/// What a failing server's line says, as one of the fixed codes. The line goes nowhere else.
fn failure(line: &[u8]) -> Option<Code> {
    let text = String::from_utf8_lossy(line).to_ascii_lowercase();
    if ["out of memory", "outofdevicememory", "failed to allocate", "unable to allocate"].iter().any(|mark| text.contains(mark)) {
        return Some(Code::LlamaServerOutOfMemory);
    }
    if ["error loading model", "failed to load model"].iter().any(|mark| text.contains(mark)) {
        return Some(Code::LlamaServerModelInvalid);
    }
    None
}

impl Inner {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn arguments(&self) -> Vec<String> {
        let options = &self.options;
        let mut args: Vec<String> = vec!["-m".into(), options.model.to_string_lossy().into_owned()];
        args.extend(["--host", "127.0.0.1", "--port", "0", "--no-webui", "--parallel", "1"].map(str::to_owned));
        args.extend(["--ctx-size".to_owned(), CONTEXT.to_string()]);
        // Each translation is a prompt of its own: no prompt cache in RAM (llama.cpp keeps up to
        // 8 GiB by default, measured growing to 11 GB on 800 sentences).
        args.extend(["--cache-ram", "0"].map(str::to_owned));
        match &options.device {
            Device::Cpu => args.extend(["--device", "none", "--n-gpu-layers", "0"].map(str::to_owned)),
            Device::Gpu(name) => args.extend(["--device".to_owned(), name.clone(), "--n-gpu-layers".to_owned(), "999".to_owned()]),
        }
        args
    }

    /// `/health` until it says ok: the server may listen before the model is in place.
    fn ready(&self, port: u16, deadline: Instant) -> Result<(), Failure> {
        loop {
            if self.stopping() {
                return Ok(());
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())
                .ok_or(Failure::new(Code::LlamaServerStartTimeout, READY, "deadline_passed"))?;
            let answer = request(port, "GET", "/health", None, Body::Keep(65536), Instant::now() + left.min(Duration::from_secs(2)), None)
                .map_err(|error| Failure::io(Code::LlamaServerReadiness, READY, "request_failed", &error))?;
            match answer.status {
                200 if serde_json::from_slice::<Value>(&answer.body).ok() == Some(serde_json::json!({"status": "ok"})) => return Ok(()),
                200 => return Err(Failure::new(Code::LlamaServerReadiness, READY, "health_not_ok")),
                // "Loading model".
                503 => std::thread::sleep(Duration::from_millis(200)),
                status => {
                    let cause = DiagnosticCause::new(READY, "status").with(Detail::HttpStatus(status));
                    return Err(Failure { code: Code::LlamaServerReadiness, cause });
                }
            }
        }
    }

    fn watch(self: &Arc<Self>) -> Result<(), Failure> {
        let deadline = Instant::now() + self.options.start_timeout;
        let mut command = command(&self.options.binary, &self.options.environment);
        command.args(self.arguments()).env("LLAMA_API_KEY", &self.options.api_key).stdout(Stdio::null()).stderr(Stdio::piped());
        // Owned by this thread, which watches it until it ends (`run` ends it).
        let launched = OwnedChild::spawn(command).map_err(|error| Failure::io(Code::LlamaServerLaunchFailed, LAUNCH, "spawn_failed", &error));
        let child = Arc::new(launched?);
        let stderr = child.take_stderr();
        self.shared.lock().unwrap().child = Some(child.clone());

        // The pipe is read on its own thread: a read of it cannot be bounded in time.
        let (sender, receiver) = sync_channel::<Vec<u8>>(64);
        std::thread::Builder::new()
            .name("astarot-llama-output".into())
            .spawn(move || {
                let Some(mut stderr) = stderr else { return };
                let mut block = [0u8; 8192];
                while let Ok(read) = stderr.read(&mut block) {
                    if read == 0 || sender.send(block[..read].to_vec()).is_err() {
                        break;
                    }
                }
            })
            .map_err(|error| Failure::io(Code::LlamaServerLaunchFailed, LAUNCH, "thread_spawn_failed", &error))?;

        let mut exit_error = Code::LlamaServerExited;
        let mut pending: Vec<u8> = Vec::new();
        let mut open = true;
        while !self.stopping() {
            let status = child.try_wait().map_err(|error| Failure::io(Code::LlamaServerLaunchFailed, LAUNCH, "wait_failed", &error))?;
            let exited = status.is_some();
            let ready = self.shared.lock().unwrap().health.state == State::Ready;
            if !exited && !ready && Instant::now() >= deadline {
                return Err(Failure::new(Code::LlamaServerStartTimeout, READY, "not_listening"));
            }
            if exited {
                // What it wrote before it ended: a bounded amount, with its last partial line.
                let until = Instant::now() + Duration::from_millis(500);
                while open && pending.len() <= LINE_LIMIT {
                    match receiver.recv_timeout(until.saturating_duration_since(Instant::now())) {
                        Ok(data) => pending.extend(data),
                        Err(_) => break,
                    }
                }
                if !pending.is_empty() && !pending.ends_with(b"\n") {
                    pending.push(b'\n');
                }
            } else if open {
                match receiver.recv_timeout(Duration::from_millis(50)) {
                    Ok(data) => pending.extend(data),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => open = false,
                }
            } else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                let mut line: Vec<u8> = pending.drain(..=end).collect();
                line.pop();
                if line.len() > LINE_LIMIT {
                    return Err(Failure::new(Code::LlamaServerProtocol, OUTPUT, "line_too_long"));
                }
                let mut line = strip_ansi(&line);
                while line.last() == Some(&b'\r') {
                    line.pop();
                }
                if let Some(code) = failure(&line) {
                    if exit_error != Code::LlamaServerOutOfMemory {
                        exit_error = code;
                    }
                }
                if exited || self.shared.lock().unwrap().health.state == State::Ready {
                    continue;
                }
                if let Some(port) = ready_port(&line) {
                    let port = port.map_err(|code| Failure::new(code, OUTPUT, "port_invalid"))?;
                    self.ready(port, deadline)?;
                    let mut shared = self.shared.lock().unwrap();
                    if !self.stopping() {
                        shared.health.state = State::Ready;
                        shared.health.base_url = Some(format!("http://127.0.0.1:{port}"));
                        self.changed.notify_all();
                    }
                }
            }
            if pending.len() > LINE_LIMIT {
                return Err(Failure::new(Code::LlamaServerProtocol, OUTPUT, "line_too_long"));
            }
            if let Some(status) = status {
                return Err(Failure { code: exit_error, cause: DiagnosticCause::exit(LAUNCH, "exited", status) });
            }
        }
        Ok(())
    }

    fn run(self: Arc<Self>) {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.watch()));
        let watched = match outcome {
            Ok(result) => result.err(),
            Err(_) => Some(Failure::new(Code::LlamaServerLaunchFailed, LAUNCH, "panicked")),
        };
        let child = self.shared.lock().unwrap().child.clone();
        let cleanup_ok = child.is_none_or(|child| child.end(Duration::from_secs(1)));
        // What the diagnostic log is told, in order, once the end has been told.
        let mut causes = Vec::new();
        let failure = {
            let mut shared = self.shared.lock().unwrap();
            shared.cleanup_ok = cleanup_ok;
            let stopped = self.stopping();
            // What a run that was stopped saw is the stop's doing, not a failure.
            causes.extend(watched.filter(|_| !stopped));
            let failure = if !cleanup_ok {
                causes.push(Failure::new(Code::LlamaServerCleanupUnconfirmed, CLEANUP, "child_not_ended"));
                Some(Code::LlamaServerCleanupUnconfirmed)
            } else if stopped {
                None
            } else {
                watched.map(|failure| failure.code)
            };
            shared.health = Health { state: if failure.is_some() { State::Failed } else { State::Stopped }, base_url: None, error_code: failure };
            self.changed.notify_all();
            failure
        };
        if let Some(hook) = &self.on_end {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hook(failure)));
        }
        let child = {
            let mut shared = self.shared.lock().unwrap();
            shared.finished = true;
            shared.child.take()
        };
        self.changed.notify_all();
        // The child goes before the causes are written, so that a thread a `close` leaves to end
        // by itself does not keep it. Its drop kills one that could not be ended.
        drop(child);
        // The thread's last step, once the end was told to all (the state, the hook, a `close`).
        // A slow write changes no answer: a `close` joins this thread only once it has written,
        // within its time limit (`docs/spec/error-convention.md`, "Causes").
        for failure in causes {
            failure.report();
        }
        self.shared.lock().unwrap().written = true;
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_listening_line_gives_its_port_and_nothing_else_does() {
        assert_eq!(ready_port(b"0.00.096.112 I srv  server_on_li: listening on http://127.0.0.1:56576"), Some(Ok(56576)));
        assert_eq!(ready_port(b"main: listening on http://127.0.0.1:8080  "), Some(Ok(8080)));
        assert_eq!(ready_port(b"listening on http://127.0.0.1:0"), Some(Err(Code::LlamaServerProtocol)));
        assert_eq!(ready_port(b"listening on http://127.0.0.1:70000"), Some(Err(Code::LlamaServerProtocol)));
        assert_eq!(ready_port(b"listening on http://127.0.0.1:8080/v1"), None);
        assert_eq!(ready_port(b"listening on http://0.0.0.0:8080"), None);
        assert_eq!(ready_port(b"loading model 'listening on http://127.0.0.1:1x'"), None);
    }

    #[test]
    fn only_the_fixed_failures_are_named() {
        assert_eq!(failure(b"E llama_model_load: error loading model: llama_model_loader: failed to load model from /private/x.gguf"), Some(Code::LlamaServerModelInvalid));
        assert_eq!(failure(b"E ggml_vulkan: Device memory allocation of size 1 failed: ErrorOutOfDeviceMemory"), Some(Code::LlamaServerOutOfMemory));
        assert_eq!(failure(b"W srv  server_setup: security: no API key is set"), None);
        assert_eq!(strip_ansi(b"\x1b[31mE error loading model\x1b[0m"), b"E error loading model");
    }

    #[test]
    fn llama_cpp_list_of_devices_is_read() {
        let text = "Available devices:\n  Vulkan0: Intel(R) Iris(R) Xe Graphics (16296 MiB, 15527 MiB free)\n  Vulkan1: NVIDIA GeForce RTX 3060 Ti (8238 MiB, 7460 MiB free)\n";
        assert_eq!(
            parse_list(text),
            [
                Listed { name: "Vulkan0".into(), description: "Intel(R) Iris(R) Xe Graphics".into() },
                Listed { name: "Vulkan1".into(), description: "NVIDIA GeForce RTX 3060 Ti".into() }
            ]
        );
        assert!(parse_list("Available devices:\n").is_empty());
    }

    fn speech_rows() -> Vec<Value> {
        vec![
            json!({"name": "Vulkan0", "kind": "igpu", "description": "Intel(R) Iris(R) Xe Graphics", "memory_total": 17087397888u64}),
            json!({"name": "Vulkan1", "kind": "gpu", "description": "NVIDIA GeForce RTX 3060 Ti", "memory_total": 8638169088u64}),
        ]
    }

    fn listed(rows: &[(&str, &str)]) -> Vec<Listed> {
        rows.iter().map(|(name, description)| Listed { name: (*name).into(), description: (*description).into() }).collect()
    }

    #[test]
    fn the_device_is_the_one_speech_cpp_would_use() {
        let rows = speech_rows();
        let both = listed(&[("Vulkan0", "Intel(R) Iris(R) Xe Graphics"), ("Vulkan1", "NVIDIA GeForce RTX 3060 Ti")]);
        // auto and gpu: the separate GPU, not the integrated one with more shared memory.
        assert_eq!(choose_device("auto", Some(&rows), &both), Ok(Device::Gpu("Vulkan1".into())));
        assert_eq!(choose_device("gpu", Some(&rows), &both), Ok(Device::Gpu("Vulkan1".into())));
        assert_eq!(choose_device("cpu", Some(&rows), &both), Ok(Device::Cpu));
        assert_eq!(choose_device("Vulkan0", Some(&rows), &both), Ok(Device::Gpu("Vulkan0".into())));
        // llama.cpp lists only the separate GPU, under another number: found by its description.
        let only = listed(&[("Vulkan0", "NVIDIA GeForce RTX 3060 Ti")]);
        assert_eq!(choose_device("auto", Some(&rows), &only), Ok(Device::Gpu("Vulkan0".into())));
        assert_eq!(choose_device("Vulkan1", Some(&rows), &only), Ok(Device::Gpu("Vulkan0".into())));
        assert_eq!(choose_device("Vulkan0", Some(&rows), &only), Err(Code::LlamaServerDeviceMissing));
        // No separate GPU: auto runs on the CPU, gpu fails as it does for speech.cpp.
        let integrated = vec![rows[0].clone()];
        assert_eq!(choose_device("auto", Some(&integrated), &both), Ok(Device::Cpu));
        assert_eq!(choose_device("gpu", Some(&integrated), &both), Err(Code::LlamaServerDeviceMissing));
        // llama.cpp without Vulkan (the CPU build): auto is the CPU.
        assert_eq!(choose_device("auto", Some(&rows), &[]), Ok(Device::Cpu));
        assert_eq!(choose_device("Vulkan1", Some(&rows), &[]), Err(Code::LlamaServerDeviceMissing));
        // Without speech.cpp's list: llama.cpp's first GPU that computes, or a named one.
        let software = listed(&[("Vulkan0", "llvmpipe (LLVM 17.0.6, 256 bits)"), ("Vulkan1", "AMD Radeon RX 7600")]);
        assert_eq!(choose_device("auto", None, &software), Ok(Device::Gpu("Vulkan1".into())));
        assert_eq!(choose_device("Vulkan0", None, &software), Ok(Device::Gpu("Vulkan0".into())));
        assert_eq!(choose_device("auto", None, &[]), Ok(Device::Cpu));
        assert_eq!(choose_device("Vulkan", None, &software), Err(Code::LlamaServerDeviceMissing));
        assert_eq!(choose_device("cuda", None, &software), Err(Code::LlamaServerDeviceMissing));
    }
}
