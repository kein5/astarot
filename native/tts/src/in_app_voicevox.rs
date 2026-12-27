//! In-app VOICEVOX (ADR-019): Japanese read by VOICEVOX CORE in the app's own worker,
//! `astarot-voicevox-worker`, which the packages ship. Its runtime and voice models are downloads
//! the user agreed to; the core says where they are ([`Locate`]).
//!
//! One worker reads aloud at a time, with one voice model loaded: the model of the chosen voice.
//! Before it starts, another process of the same worker measures how fast it renders in parts
//! (`--measure`), and the measurement alone decides how the worker that reads aloud synthesizes
//! (decisions ★B (c) and ★4 (b) of 2026-11-29): in parts when they render at least
//! [`PARTS_MIN_SPEED`] times faster than real time, otherwise whole sentences. The measuring
//! process never reads aloud, and the reading process never tries whole sentences when it reads
//! in parts: on DirectML, one whole-sentence synthesis made later parts in the same process about
//! five times slower (decision ★2 (a) of 2026-11-30).
//!
//! A message is read sentence by sentence (`engines::split_text`, without cutting long text any
//! shorter, decision ★D (b)); the next sentence is asked for only once the one before has been
//! handed over, so the worker stays a few parts ahead of playback. A stop cancels the request in
//! the worker, which ends it at its next part. A worker that ends or stalls fails the message with
//! a fixed code and is started again for the next one; nothing switches to another voice or engine.
//!
//! A stop asks a process of the worker to end, gives it a moment and then kills it
//! (`OwnedChild::end`). A process whose end the stop could not confirm by then is kept, with
//! where it computes, until its launcher tells that it has ended ([`InAppVoicevox::left_running`]):
//! it still holds its voice model, which the resource budget counts meanwhile (#2136).
//!
//! Nothing here logs a text, audio or a path.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use astarot_voicevox::protocol::{Device, Event, Ready, Request, Scales, Speak, Synthesis, RATE};
use serde_json::{json, Value};

use crate::cancel::CancelToken;
use crate::engines::{put, split_text, EngineFrames, Item, MAX_TEXT};
use crate::code::Code;
use crate::error::{SpeechError, TtsError};
use crate::model_options::SynthesisOptions;
use crate::playback::Frames;
use crate::scheduler::Synthesizer;
use crate::settings::{AudioQueryScales, SpeechRequest};

/// Parts must render at least this many times faster than real time for the worker to read in
/// parts. Below it, playback would wait on parts that are still rendering, so whole sentences
/// are synthesized instead. The margin above 1 covers the spread of one part's time on a busy PC.
pub const PARTS_MIN_SPEED: f64 = 1.2;
/// How long the measurement may take, the voice model's loading included.
const MEASURE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a worker may take to load the libraries and the voice model.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a worker is given to end after a quit.
const END_GRACE: Duration = Duration::from_millis(500);
/// The parts handed over ahead of playback: about 2.4 s in parts.
const AHEAD: usize = 8;

/// The files a start needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// The shipped worker.
    pub worker: PathBuf,
    /// The VOICEVOX runtime folder (`vc_runtimes/voicevox`).
    pub runtime: PathBuf,
    /// The downloaded voice model that holds the voice.
    pub model: PathBuf,
}

/// Where the files for a voice are, at each start: the shipped worker, the runtime set up and the
/// downloaded voice model that holds `style`. A missing one is `voicevox_worker_missing`,
/// `voicevox_runtime_missing` or `voicevox_model_missing`.
pub type Locate = Arc<dyn Fn(u32) -> Result<Files, &'static str> + Send + Sync>;

/// A started worker's pipes, and how to end it.
pub struct Pipes {
    pub input: Box<dyn Write + Send>,
    pub output: Box<dyn Read + Send>,
    /// Asks the process to end and waits a moment for it: false when its end could not be
    /// confirmed by then. It may still end later, which `exit` tells.
    pub stop: Box<dyn Fn() -> bool + Send + Sync>,
    /// Told once the process has ended, by whoever watches it until then: its launcher.
    pub exit: Exit,
}

/// Whether a worker's process has ended, told by whoever watches it until it does (#2136). Cheap
/// to clone; every clone tells the same end.
#[derive(Clone, Default)]
pub struct Exit(Arc<Mutex<Exited>>);

/// What an [`Exit`] knows: whether the process has ended, and what waits for its end until then.
#[derive(Default)]
struct Exited {
    told: bool,
    waiting: Vec<Box<dyn FnOnce() + Send>>,
}

impl Exit {
    /// The process has ended: what waits for its end runs now, on this thread.
    pub fn tell(&self) {
        let waiting = {
            let mut exited = locked(&self.0);
            exited.told = true;
            std::mem::take(&mut exited.waiting)
        };
        for then in waiting {
            then();
        }
    }

    /// Whether the process has ended.
    pub fn told(&self) -> bool {
        locked(&self.0).told
    }

    /// Runs `then` once the process has ended: at once, on this thread, when it already has.
    fn then(&self, then: impl FnOnce() + Send + 'static) {
        let mut exited = locked(&self.0);
        if exited.told {
            drop(exited);
            then();
        } else {
            exited.waiting.push(Box::new(then));
        }
    }
}

/// Starts worker processes. [`OwnedLauncher`] runs the shipped binary; the tests start stand-ins.
pub trait Launcher: Send + Sync {
    fn start(&self, program: &Path, args: &[OsString]) -> io::Result<Pipes>;
}

/// The shipped worker as an owned child (`astarot_ops::process`): it cannot outlive the app. A
/// thread of its own starts it and waits for its end, so that on Linux the child is not ended by
/// the end of a short-lived thread, and then tells its end ([`Exit`]). Its error stream is not
/// kept: it could hold paths.
pub struct OwnedLauncher;

/// Starts `program` as an owned child (`astarot_ops::process`) with the AppImage host environment
/// restored (#924, item 22) and optional extra environment overrides (`env`). Shared by in-app
/// VOICEVOX (ADR-019) and Linux in-app `irodori-cpu` (ADR-031).
pub(crate) fn spawn_owned(program: &Path, args: &[OsString], env: &[(OsString, OsString)], thread_name: &str) -> io::Result<Pipes> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Under the AppImage, the host's environment rather than the GUI's (#924, item 22).
    astarot_app_identity::appimage::restore_host_environment(&mut command);
    for (key, value) in env {
        command.env(key, value);
    }
    let (sender, started) = sync_channel(1);
    let exit = Exit::default();
    let watched = exit.clone();
    thread::Builder::new().name(thread_name.into()).spawn(move || {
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
        // This thread owns the child until it ends, also after a stop that could not confirm
        // its end, and then tells that end. A wait that fails is told as the end too: the OS
        // can tell nothing more of the child (on Unix it fails as a rule when the child was
        // reaped elsewhere, that is, has gone), and the end of this thread and of the last
        // handle to the child end it (`PR_SET_PDEATHSIG` on Linux, the job on Windows).
        while matches!(child.wait_timeout(Duration::from_secs(1)), Ok(None)) {}
        watched.tell();
    })?;
    let (child, (input, output)) = started.recv().map_err(|_| io::Error::other("worker thread"))??;
    let (Some(input), Some(output)) = (input, output) else { return Err(io::Error::other("worker pipes")) };
    Ok(Pipes { input: Box::new(input), output: Box::new(output), stop: Box::new(move || child.end(END_GRACE)), exit })
}

impl Launcher for OwnedLauncher {
    fn start(&self, program: &Path, args: &[OsString]) -> io::Result<Pipes> {
        spawn_owned(program, args, &[], "astarot-voicevox")
    }
}

/// The device a process of the worker computes on, from whether it says it runs on the GPU.
fn computes_on(gpu: bool) -> Device {
    if gpu { Device::Gpu } else { Device::Cpu }
}

/// Processes of a worker that a stop left running (#2136): their ends could not be confirmed
/// within the stop's waits, and each holds its model memory until it ends.
pub(crate) struct LeftTracker<T> {
    /// Metadata for each process until its [`Exit`] tells its end.
    processes: Mutex<Vec<(T, Exit)>>,
    /// Told as a process joins the list and as one ends.
    changed: OnceLock<Arc<dyn Fn() + Send + Sync>>,
}

impl<T> Default for LeftTracker<T> {
    fn default() -> Self {
        Self { processes: Mutex::new(Vec::new()), changed: OnceLock::new() }
    }
}

impl<T: Copy + Send + Sync + 'static> LeftTracker<T> {
    /// Ends a process tagged with `tag` using `stop`. One whose end the stop could not confirm is
    /// kept until its `exit` tells that it has ended.
    pub(crate) fn end(self: &Arc<Self>, tag: T, stop: &(dyn Fn() -> bool + Send + Sync), exit: &Exit) {
        if stop() {
            return;
        }
        locked(&self.processes).push((tag, exit.clone()));
        self.tell();
        let left = Arc::downgrade(self);
        exit.then(move || {
            if let Some(left) = left.upgrade() {
                // The list leaves out the processes that have ended as it is read.
                left.running();
                left.tell();
            }
        });
    }

    /// Tags of processes that have not yet ended.
    pub(crate) fn running(&self) -> Vec<T> {
        let mut processes = locked(&self.processes);
        processes.retain(|(_, exit)| !exit.told());
        processes.iter().map(|(tag, _)| *tag).collect()
    }

    pub(crate) fn on_change(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.changed.set(changed);
    }

    fn tell(&self) {
        if let Some(changed) = self.changed.get() {
            changed();
        }
    }
}

type Left = LeftTracker<Device>;

/// Serialized lifecycle slot for a single managed child worker process.
pub(crate) struct WorkerSlot<W, S> {
    starting: Mutex<()>,
    pub(crate) worker: Mutex<Option<Arc<W>>>,
    pub(crate) state: Mutex<S>,
    stops: AtomicU64,
}

impl<W, S> WorkerSlot<W, S> {
    pub(crate) fn new(stopped: S) -> Self {
        Self { starting: Mutex::new(()), worker: Mutex::new(None), state: Mutex::new(stopped), stops: AtomicU64::new(0) }
    }

    pub(crate) fn stops(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }

    pub(crate) fn release(&self, keep_state: impl Fn(&S) -> bool, stopped: S) -> Option<Arc<W>> {
        let mut worker = locked(&self.worker);
        let mut state = locked(&self.state);
        self.stops.fetch_add(1, Ordering::SeqCst);
        if !keep_state(&state) {
            *state = stopped;
        }
        worker.take()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_or_start<Out>(
        &self,
        stops: u64,
        cancelled: &dyn Fn() -> bool,
        reuse: impl Fn(&W) -> bool,
        starting_state: impl FnOnce() -> S,
        end_worker: impl Fn(&W),
        start: impl FnOnce(&dyn Fn() -> bool) -> Result<(Arc<W>, Out), SpeechError>,
        ready_state: impl FnOnce(&Arc<W>, Out) -> S,
        error_state: impl FnOnce(&SpeechError) -> S,
    ) -> Result<Arc<W>, SpeechError> {
        let overtaken = || self.stops.load(Ordering::SeqCst) != stops;
        let _one = locked(&self.starting);
        if cancelled() {
            return Err(SpeechError::new(Code::Cancelled));
        }
        let old = {
            let mut current = locked(&self.worker);
            let mut state = locked(&self.state);
            if overtaken() {
                return Err(SpeechError::new(Code::Cancelled));
            }
            if let Some(worker) = current.as_ref()
                && reuse(worker)
            {
                return Ok(worker.clone());
            }
            *state = starting_state();
            current.take()
        };
        if let Some(old) = old {
            end_worker(&old);
        }
        let started = start(&|| overtaken() || cancelled());
        let mut current = locked(&self.worker);
        let mut state = locked(&self.state);
        if overtaken() {
            drop((state, current));
            if let Ok((worker, _)) = started {
                end_worker(&worker);
            }
            return Err(SpeechError::new(Code::Cancelled));
        }
        match started {
            Ok((worker, out)) => {
                *state = ready_state(&worker, out);
                *current = Some(worker.clone());
                Ok(worker)
            }
            Err(error) => {
                *state = error_state(&error);
                Err(error)
            }
        }
    }
}

/// A worker that [`InAppVoicevox::release`] let go of, or none (`default`). Its process ends as
/// this ends or is dropped, which may wait a moment for it.
#[must_use = "the worker's process ends as this ends"]
#[derive(Default)]
pub struct Released(Option<Arc<Worker>>);

impl Released {
    /// Ends the worker's process, if there was a worker.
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

/// Where the worker that reads aloud computes ([`InAppVoicevox::placement`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// While it starts, the device its start asked for; once it is ready, where it says it runs.
    pub runs: Device,
    /// The device its start asked for, which may not be where it runs (a GPU it could not use):
    /// a message read on another device replaces the worker.
    pub asked: Device,
    /// The voice model it loads: a message read with a voice of another one replaces the worker
    /// ([`InAppVoicevox::model_of`]).
    pub model: PathBuf,
}

/// What the worker that reads aloud is doing, for the status.
#[derive(Debug, Clone, Default, PartialEq)]
enum State {
    #[default]
    Stopped,
    /// With the device the start asked for and the voice model it loads.
    Starting { device: Device, model: PathBuf },
    /// With the device its start asked for, whether it says it runs on the GPU, and the voice
    /// model it loaded.
    Ready { asked: Device, gpu: bool, synthesis: Synthesis, speed: f64, model: PathBuf },
    Failed(String),
}

/// A worker that reads aloud.
struct Worker {
    device: Device,
    /// Where it computes, as it said once it was ready.
    runs: Device,
    model: PathBuf,
    input: Mutex<Box<dyn Write + Send>>,
    events: Mutex<Receiver<Event>>,
    stop: Box<dyn Fn() -> bool + Send + Sync>,
    exit: Exit,
    /// Where its process is kept when its end cannot be confirmed.
    left: Arc<Left>,
    alive: Arc<AtomicBool>,
    next_id: AtomicU64,
}

impl Worker {
    fn send(&self, request: &Request) -> Result<(), SpeechError> {
        let mut input = self.input.lock().unwrap_or_else(|p| p.into_inner());
        request.write(&mut *input).map_err(|_| SpeechError::new(Code::VoicevoxWorkerExited))
    }

    fn end(&self) {
        let _ = self.send(&Request::Quit);
        self.left.end(self.runs, &*self.stop, &self.exit);
    }
}

struct Shared {
    launcher: Arc<dyn Launcher>,
    locate: Locate,
    slot: WorkerSlot<Worker, State>,
    /// The processes a stop left running (#2136).
    left: Arc<Left>,
}

/// In-app VOICEVOX. Cheap to clone; every clone drives the same worker.
#[derive(Clone)]
pub struct InAppVoicevox {
    shared: Arc<Shared>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// The worker's arguments, apart from its mode.
fn arguments(files: &Files, device: Device) -> Vec<OsString> {
    vec!["--runtime".into(), files.runtime.clone().into_os_string(), "--model".into(), files.model.clone().into_os_string(), "--device".into(), device.name().into()]
}

/// The first event of `output` within `timeout`. `cancelled` is asked about every 20 ms.
fn first_event(output: Box<dyn Read + Send>, timeout: Duration, cancelled: &dyn Fn() -> bool) -> Result<(Event, Box<dyn Read + Send>), SpeechError> {
    let (sender, received) = channel();
    thread::Builder::new()
        .name("astarot-voicevox-start".into())
        .spawn(move || {
            let mut output = output;
            let event = Event::read(&mut output);
            let _ = sender.send((event, output));
        })
        .map_err(|_| SpeechError::new(Code::VoicevoxWorkerFailed))?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() {
            return Err(SpeechError::new(Code::Cancelled));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(SpeechError::new(Code::VoicevoxWorkerStalled));
        }
        match received.recv_timeout(remaining.min(Duration::from_millis(20))) {
            Ok((Ok(event), output)) => return Ok((event, output)),
            Ok((Err(_), _)) | Err(RecvTimeoutError::Disconnected) => return Err(SpeechError::new(Code::VoicevoxWorkerExited)),
            Err(RecvTimeoutError::Timeout) => continue,
        }
    }
}

impl InAppVoicevox {
    pub fn new(launcher: Arc<dyn Launcher>, locate: Locate) -> Self {
        Self { shared: Arc::new(Shared { launcher, locate, slot: WorkerSlot::new(State::Stopped), left: Arc::default() }) }
    }

    /// `{state, gpu, synthesis, speed, error_code}` for the screen: `stopped`, `starting`,
    /// `ready` or `failed`. Never a path.
    pub fn status(&self) -> Value {
        match &*locked(&self.shared.slot.state) {
            State::Stopped => json!({ "state": "stopped", "gpu": null, "synthesis": null, "speed": null, "error_code": null }),
            State::Starting { .. } => json!({ "state": "starting", "gpu": null, "synthesis": null, "speed": null, "error_code": null }),
            State::Ready { gpu, synthesis, speed, .. } => {
                json!({ "state": "ready", "gpu": gpu, "synthesis": synthesis.name(), "speed": (speed * 100.0).round() / 100.0, "error_code": null })
            }
            State::Failed(code) => json!({ "state": "failed", "gpu": null, "synthesis": null, "speed": null, "error_code": code }),
        }
    }

    /// Where the worker that reads aloud computes, and the device its start asked for, for the
    /// resource budget (#1971). Both are read from one state, so that they are of the same worker.
    /// None while none starts or runs, also once the worker's process has ended by itself (its
    /// output closed) before a message or a stop has seen it. The saved device may have changed
    /// since: a worker is replaced only at the next message.
    pub fn placement(&self) -> Option<Placement> {
        let worker = locked(&self.shared.slot.worker);
        let runs = worker.as_ref().is_some_and(|worker| worker.alive.load(Ordering::SeqCst));
        match &*locked(&self.shared.slot.state) {
            State::Starting { device, model } => Some(Placement { runs: *device, asked: *device, model: model.clone() }),
            State::Ready { asked, gpu, model, .. } if runs => Some(Placement { runs: computes_on(*gpu), asked: *asked, model: model.clone() }),
            State::Ready { .. } | State::Stopped | State::Failed(_) => None,
        }
    }

    /// Where each process of the worker that a stop left running computes (#2136): one whose end
    /// the stop could not confirm within its waits, until it ends. Each holds its voice model
    /// meanwhile, which the resource budget counts whatever the switches say. The measuring
    /// process of a start is one too, and the worker that runs is not ([`placement`](Self::placement)).
    pub fn left_running(&self) -> Vec<Device> {
        self.shared.left.running()
    }

    /// Calls `changed` as a process joins [`left_running`](Self::left_running) and as one of them
    /// ends, on the thread that stopped it or that saw it end, with no lock of in-app VOICEVOX
    /// held. Set once: later calls change nothing.
    pub fn on_left_change(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        self.shared.left.on_change(changed);
    }

    /// The voice model a worker for `style` loads, looked up as a start looks it up now, or None
    /// when a file it needs is missing: a read with it then fails before it ends or starts a
    /// worker. The resource budget compares it with [`Placement::model`] (#1971).
    pub fn model_of(&self, style: u32) -> Option<PathBuf> {
        (self.shared.locate)(style).ok().map(|files| files.model)
    }

    /// Ends the worker, if one runs. A start under way ends the worker it starts, at once: it
    /// does not wait for it.
    pub fn stop(&self) {
        self.release().end();
    }

    /// What [`stop`](Self::stop) does without waiting: a start under way ends the worker it
    /// starts, and the worker that runs is let go of. Its process ends as the returned
    /// [`Released`] ends, which may wait a moment for it: one who holds a lock of its own ends it
    /// once the lock is free.
    pub fn release(&self) -> Released {
        Released(self.shared.slot.release(|state| matches!(state, State::Failed(_)), State::Stopped))
    }

    /// The worker for `style` on `device`, started (after its measurement) unless one with that
    /// device and voice model already runs. `cancelled` stops the wait. A start cancelled, or
    /// stopped (by a stop that comes after the call), before it comes to the worker is cancelled
    /// and leaves the worker that runs, also one with that device and voice model.
    pub fn prepare(&self, device: Device, style: u32, cancelled: &dyn Fn() -> bool) -> Result<(), SpeechError> {
        self.worker(device, style, cancelled).map(|_| ())
    }

    fn worker(&self, device: Device, style: u32, cancelled: &dyn Fn() -> bool) -> Result<Arc<Worker>, SpeechError> {
        let shared = &self.shared;
        let stops = shared.slot.stops();
        let files = (shared.locate)(style).map_err(SpeechError::from_code)?;
        shared.slot.get_or_start(
            stops,
            cancelled,
            |worker| worker.alive.load(Ordering::SeqCst) && worker.device == device && worker.model == files.model,
            || State::Starting { device, model: files.model.clone() },
            Worker::end,
            |stop_check| self.start(&files, device, style, stop_check).map(|(w, ready, speed)| (w, (ready, speed))),
            |_, (ready, speed)| State::Ready { asked: device, gpu: ready.gpu, synthesis: ready.synthesis, speed, model: files.model.clone() },
            |error| if error.code() == "cancelled" { State::Stopped } else { State::Failed(error.code().to_owned()) },
        )
    }

    /// Measures in a process of its own, then starts the worker that reads aloud.
    fn start(&self, files: &Files, device: Device, style: u32, cancelled: &dyn Fn() -> bool) -> Result<(Arc<Worker>, Ready, f64), SpeechError> {
        let launcher = &self.shared.launcher;
        let left = &self.shared.left;
        let mut args = vec![OsString::from("--measure")];
        args.extend(arguments(files, device));
        args.extend(["--style".into(), style.to_string().into()]);
        let measuring = launcher.start(&files.worker, &args).map_err(|_| SpeechError::new(Code::VoicevoxWorkerFailed))?;
        drop(measuring.input);
        let measured = first_event(measuring.output, MEASURE_TIMEOUT, cancelled);
        // It computed where its measurement says, else where it was asked to.
        let measured_on = match &measured {
            Ok((Event::Measured(measured), _)) => computes_on(measured.gpu),
            _ => device,
        };
        left.end(measured_on, &*measuring.stop, &measuring.exit);
        let speed = match measured?.0 {
            Event::Measured(measured) => measured.speed(),
            Event::Failed { code } => return Err(SpeechError::from_code(code)),
            _ => return Err(SpeechError::new(Code::VoicevoxWorkerFailed)),
        };
        let synthesis = if speed >= PARTS_MIN_SPEED { Synthesis::Parts } else { Synthesis::Whole };
        // Cancelled or stopped as the measurement ended: no worker starts.
        if cancelled() {
            return Err(SpeechError::new(Code::Cancelled));
        }

        let mut args = arguments(files, device);
        args.extend(["--synthesis".into(), synthesis.name().into()]);
        let Pipes { input, output, stop, exit } = launcher.start(&files.worker, &args).map_err(|_| SpeechError::new(Code::VoicevoxWorkerFailed))?;
        // Before it says it is ready, it is taken to compute where it was asked to, as
        // `placement` counts a start.
        let end = |runs: Device| left.end(runs, &*stop, &exit);
        let (ready, output) = match first_event(output, READY_TIMEOUT, cancelled) {
            Ok((Event::Ready(ready), output)) if ready.synthesis == synthesis => (ready, output),
            Ok((Event::Failed { code }, _)) => {
                end(device);
                return Err(SpeechError::from_code(code));
            }
            Ok(_) => {
                end(device);
                return Err(SpeechError::new(Code::VoicevoxWorkerFailed));
            }
            Err(error) => {
                end(device);
                return Err(error);
            }
        };
        let (sender, events) = channel();
        let alive = Arc::new(AtomicBool::new(true));
        let reading = alive.clone();
        let reader = thread::Builder::new().name("astarot-voicevox-read".into()).spawn(move || {
            let mut output = output;
            while let Ok(event) = Event::read(&mut output) {
                if sender.send(event).is_err() {
                    break;
                }
            }
            reading.store(false, Ordering::SeqCst);
        });
        let runs = computes_on(ready.gpu);
        if reader.is_err() {
            end(runs);
            return Err(SpeechError::new(Code::VoicevoxWorkerFailed));
        }
        let worker = Worker {
            device,
            runs,
            model: files.model.clone(),
            input: Mutex::new(input),
            events: Mutex::new(events),
            stop,
            exit,
            left: left.clone(),
            alive,
            next_id: AtomicU64::new(1),
        };
        Ok((Arc::new(worker), ready, speed))
    }

    /// One message, sentence by sentence: the frames as they arrive.
    pub fn synthesize(&self, request: &SpeechRequest, token: &CancelToken) -> Result<Frames, SpeechError> {
        if request.language != "ja" {
            return Err(SpeechError::new(Code::TtsEngineLanguage));
        }
        if request.text.trim().is_empty() || request.text.chars().count() > MAX_TEXT {
            return Err(SpeechError::new(Code::InvalidText));
        }
        let style: u32 = request.voice.parse().map_err(|_| SpeechError::new(Code::TtsEngineVoiceMissing))?;
        let scales = scales_of(&request.audio_query.unwrap_or_default());
        if !scales.valid() {
            return Err(SpeechError::new(Code::InvalidText));
        }
        let pieces = split_text(&request.text);
        if pieces.is_empty() {
            return Err(SpeechError::new(Code::InvalidText));
        }
        let device = request.voicevox_device.unwrap_or(Device::Cpu);
        let starting = token.clone();
        let worker = self.worker(device, style, &move || starting.is_set())?;
        token.check()?;
        // `inner` ends the producer when the message is cancelled or its playback ends early.
        let inner = CancelToken::new();
        let stopper = inner.clone();
        token.register(move || stopper.cancel());
        let (sender, receiver) = sync_channel::<Item>(AHEAD);
        let producer = inner.clone();
        let shared = self.shared.clone();
        thread::Builder::new()
            .name("astarot-voicevox-speak".into())
            .spawn(move || produce(&shared, &worker, pieces, style, scales, &sender, &producer))
            .map_err(|_| SpeechError::new(Code::VoicevoxWorkerFailed))?;
        Ok(Box::new(EngineFrames::new(receiver, token.clone(), inner)))
    }
}

fn scales_of(scales: &AudioQueryScales) -> Scales {
    Scales { speed: scales.speed, volume: scales.volume, pitch: scales.pitch, intonation: scales.intonation }
}

/// Asks the worker for each sentence in turn and hands its audio over. The worker's events are
/// read by one message at a time; events of a message cancelled before are passed over by id.
fn produce(shared: &Shared, worker: &Worker, pieces: Vec<String>, style: u32, scales: Scales, sender: &SyncSender<Item>, token: &CancelToken) {
    let events = locked(&worker.events);
    let failed = |code: &'static str| {
        // A worker that broke is started again for the next message.
        if worker.alive.load(Ordering::SeqCst) {
            return;
        }
        let mut current = locked(&shared.slot.worker);
        if current.as_ref().is_some_and(|w| std::ptr::eq(Arc::as_ptr(w), worker)) {
            *current = None;
            *locked(&shared.slot.state) = State::Failed(code.to_owned());
        }
    };
    for piece in pieces {
        let id = worker.next_id.fetch_add(1, Ordering::SeqCst);
        if let Err(error) = worker.send(&Request::Speak(Speak { id, style, text: piece, scales })) {
            failed(Code::VoicevoxWorkerExited.as_str());
            put(sender, Item::Error(error), token);
            return;
        }
        loop {
            if token.is_set() {
                let _ = worker.send(&Request::Cancel { through: id });
                return;
            }
            match events.recv_timeout(Duration::from_millis(20)) {
                // A part's audio (about 0.3 s), or a whole sentence in packets of up to 2 s: the
                // frames hand it on in 0.2 s, within the message's 60 s.
                Ok(Event::Audio { id: of, pcm }) if of == id && !pcm.is_empty() => {
                    if !put(sender, Item::Pcm(pcm, RATE), token) {
                        let _ = worker.send(&Request::Cancel { through: id });
                        return;
                    }
                }
                Ok(Event::End { id: of, .. }) if of == id => break,
                Ok(Event::Error { id: of, code }) if of == id => {
                    put(sender, Item::Error(SpeechError::from_code(code)), token);
                    return;
                }
                // Another message's, cancelled before this one.
                Ok(_) | Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    failed(Code::VoicevoxWorkerExited.as_str());
                    put(sender, Item::Error(SpeechError::new(Code::VoicevoxWorkerExited)), token);
                    return;
                }
            }
        }
    }
    put(sender, Item::End, token);
}

impl Synthesizer for InAppVoicevox {
    fn synthesize_stream(&self, request: &SpeechRequest, token: &CancelToken, _options: &SynthesisOptions) -> Result<Frames, TtsError> {
        Ok(self.synthesize(request, token)?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use astarot_voicevox::protocol::{codes, Measured, Style, Voice};
    use astarot_voicevox::synthesis::{serve, Synthesizer as Core};

    use super::*;
    use crate::settings::{EngineVoice, VOICEVOX_CORE};

    /// A stand-in for the C API: `frames` frames a sentence, 2 samples a frame, loud.
    struct FakeCore {
        frames: usize,
        whole_calls: Arc<AtomicUsize>,
    }

    impl Core for FakeCore {
        type Features = usize;

        fn audio_query(&self, text: &str, style: u32) -> Result<String, &'static str> {
            if style == 404 {
                return Err(codes::STYLE_MISSING);
            }
            Ok(json!({ "text_chars": text.chars().count() }).to_string())
        }

        fn features(&self, _query: &str, _style: u32) -> Result<usize, &'static str> {
            Ok(self.frames)
        }

        fn frames(&self, features: &usize) -> usize {
            *features
        }

        fn render(&self, _features: &usize, start: usize, end: usize) -> Result<Vec<u8>, &'static str> {
            Ok([0x00, 0x40].repeat((end - start) * 2))
        }

        fn whole(&self, _query: &str, _style: u32) -> Result<Vec<u8>, &'static str> {
            self.whole_calls.fetch_add(1, Ordering::SeqCst);
            let pcm = [0x00, 0x40].repeat(self.frames * 2);
            let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
            wav.extend(16u32.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(RATE.to_le_bytes());
            wav.extend((RATE * 2).to_le_bytes());
            wav.extend(2u16.to_le_bytes());
            wav.extend(16u16.to_le_bytes());
            wav.extend(b"data");
            wav.extend((pcm.len() as u32).to_le_bytes());
            wav.extend(pcm);
            Ok(wav)
        }
    }

    /// Starts in-process stand-ins of the worker over pipes: the measurement answers `speed`, and
    /// the reading worker runs the real request loop on a [`FakeCore`].
    struct FakeLauncher {
        speed: f64,
        fail_measure: Option<&'static str>,
        /// The worker runs on the CPU whatever it was asked for, as on a GPU it cannot use.
        cpu_only: bool,
        frames: usize,
        launches: Mutex<Vec<Vec<String>>>,
        whole_calls: Arc<AtomicUsize>,
        stops: Arc<AtomicUsize>,
        /// While it is set, a stop cannot confirm the end of the process it stops (#2136): the
        /// process ends only at [`FakeLauncher::end_held`].
        holding: Arc<AtomicBool>,
        held: Arc<Mutex<Vec<Exit>>>,
    }

    impl FakeLauncher {
        fn new(speed: f64) -> Arc<Self> {
            Arc::new(Self {
                speed,
                fail_measure: None,
                cpu_only: false,
                frames: 70,
                launches: Mutex::default(),
                whole_calls: Arc::default(),
                stops: Arc::default(),
                holding: Arc::default(),
                held: Arc::default(),
            })
        }

        fn launches(&self) -> Vec<Vec<String>> {
            self.launches.lock().unwrap().clone()
        }

        /// The processes whose ends the stops could not confirm end now.
        fn end_held(&self) {
            let held = std::mem::take(&mut *self.held.lock().unwrap());
            for exit in held {
                exit.tell();
            }
        }
    }

    impl Launcher for FakeLauncher {
        fn start(&self, _program: &Path, args: &[OsString]) -> io::Result<Pipes> {
            let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
            self.launches.lock().unwrap().push(args.clone());
            let (request_out, request_in) = io::pipe()?;
            let (event_out, mut event_in) = io::pipe()?;
            let exit = Exit::default();
            let stop = Box::new({
                let (stops, holding, held, exit) = (self.stops.clone(), self.holding.clone(), self.held.clone(), exit.clone());
                move || {
                    stops.fetch_add(1, Ordering::SeqCst);
                    if holding.load(Ordering::SeqCst) {
                        held.lock().unwrap().push(exit.clone());
                        return false;
                    }
                    exit.tell();
                    true
                }
            });
            // The worker runs where it was asked to, unless it cannot use the GPU.
            let gpu = !self.cpu_only && args.windows(2).any(|pair| pair == ["--device", "gpu"]);
            if args[0] == "--measure" {
                let event = match self.fail_measure {
                    Some(code) => Event::Failed { code },
                    None => Event::Measured(Measured { audio_ms: (self.speed * 1000.0) as u64, elapsed_ms: 1000, first_part_ms: 40, gpu }),
                };
                event.write(&mut event_in)?;
                return Ok(Pipes { input: Box::new(request_in), output: Box::new(event_out), stop, exit });
            }
            let synthesis = Synthesis::parse(&args[args.iter().position(|a| a == "--synthesis").unwrap() + 1]).unwrap();
            let core = FakeCore { frames: self.frames, whole_calls: self.whole_calls.clone() };
            thread::spawn(move || {
                let voices = vec![Voice { speaker_uuid: "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9".into(), name: "ずんだもん".into(), styles: vec![Style { id: 3, name: "ノーマル".into() }] }];
                Event::Ready(Ready { version: "0.17.1".into(), gpu, threads: 4, synthesis, voices }).write(&mut event_in).unwrap();
                let (sender, requests) = channel();
                thread::spawn(move || {
                    let mut input = request_out;
                    while let Ok(request) = Request::read(&mut input) {
                        if sender.send(request).is_err() {
                            return;
                        }
                    }
                });
                let _ = serve(&core, synthesis, &requests, &mut event_in);
            });
            Ok(Pipes { input: Box::new(request_in), output: Box::new(event_out), stop, exit })
        }
    }

    fn files() -> Files {
        Files { worker: "/app/astarot-voicevox-worker".into(), runtime: "/state/vc_runtimes/voicevox".into(), model: "/models/voicevox-vvm-0/0.vvm".into() }
    }

    fn engine(launcher: Arc<FakeLauncher>) -> InAppVoicevox {
        InAppVoicevox::new(launcher, Arc::new(|_style| Ok(files())))
    }

    fn request(text: &str, style: &str, device: Device) -> SpeechRequest {
        SpeechRequest {
            url: String::new(),
            voice: style.into(),
            language: "ja",
            text: text.into(),
            engine: VOICEVOX_CORE,
            engine_voice: Some(EngineVoice { id: style.into(), speaker: "ずんだもん".into(), style: "ノーマル".into() }),
            coeiroink: None,
            audio_query: Some(AudioQueryScales::default()),
            voicevox_device: Some(device),
            irodori_cpu: None,
        }
    }

    fn samples(frames: Frames) -> Result<usize, SpeechError> {
        let mut total = 0;
        for frame in frames {
            let frame = frame?;
            assert_eq!((frame.sample_rate(), frame.channels()), (RATE, 1));
            assert!(frame.pcm().len() <= 24_000 / 5 * 2, "0.2 s frames");
            total += frame.pcm().len() / 2;
        }
        Ok(total)
    }

    #[test]
    fn a_fast_measurement_reads_in_parts_and_never_tries_whole_sentences() {
        let launcher = FakeLauncher::new(1.65);
        let voicevox = engine(launcher.clone());
        let frames = voicevox.synthesize(&request("こんにちは。元気ですか？", "3", Device::Gpu), &CancelToken::new()).unwrap();
        assert_eq!(samples(frames).unwrap(), 2 * 70 * 2, "two sentences of 70 frames");
        let launches = launcher.launches();
        assert_eq!(launches.len(), 2, "the measurement, then the worker that reads");
        assert_eq!(launches[0][0], "--measure", "in a process of its own");
        assert!(launches[0].windows(2).any(|w| w == ["--style", "3"]));
        assert!(launches[1].windows(2).any(|w| w == ["--synthesis", "parts"]) && launches[1].windows(2).any(|w| w == ["--device", "gpu"]));
        assert!(!launches[1].contains(&"--measure".to_owned()));
        assert_eq!(launcher.whole_calls.load(Ordering::SeqCst), 0);
        assert_eq!(voicevox.status()["state"], "ready");
        assert_eq!((voicevox.status()["synthesis"].as_str(), voicevox.status()["speed"].as_f64()), (Some("parts"), Some(1.65)));
        // The next message uses the same worker: no measurement again.
        samples(voicevox.synthesize(&request("はい。", "3", Device::Gpu), &CancelToken::new()).unwrap()).unwrap();
        assert_eq!(launcher.launches().len(), 2);
        voicevox.stop();
        assert_eq!(voicevox.status()["state"], "stopped");
    }

    #[test]
    fn a_slow_measurement_reads_whole_sentences() {
        let launcher = FakeLauncher::new(0.70);
        let voicevox = engine(launcher.clone());
        let frames = voicevox.synthesize(&request("こんにちは。", "3", Device::Cpu), &CancelToken::new()).unwrap();
        assert_eq!(samples(frames).unwrap(), 70 * 2);
        assert!(launcher.launches()[1].windows(2).any(|w| w == ["--synthesis", "whole"]));
        assert_eq!(launcher.whole_calls.load(Ordering::SeqCst), 1);
        assert_eq!(voicevox.status()["synthesis"], "whole");
    }

    #[test]
    fn another_device_or_voice_model_starts_a_measured_worker_again() {
        let launcher = FakeLauncher::new(2.0);
        let models = Arc::new(Mutex::new(PathBuf::from("/models/a.vvm")));
        let current = models.clone();
        let voicevox = InAppVoicevox::new(launcher.clone(), Arc::new(move |_| Ok(Files { model: current.lock().unwrap().clone(), ..files() })));
        voicevox.prepare(Device::Gpu, 3, &|| false).unwrap();
        voicevox.prepare(Device::Gpu, 3, &|| false).unwrap();
        assert_eq!(launcher.launches().len(), 2);
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        assert_eq!(launcher.launches().len(), 4, "the CPU route is measured again");
        *models.lock().unwrap() = "/models/b.vvm".into();
        // The resource budget sees the voice model a read would load is not the worker's (#1971).
        assert_eq!(voicevox.model_of(3), Some(PathBuf::from("/models/b.vvm")));
        assert_eq!(voicevox.placement().map(|placement| placement.model), Some(PathBuf::from("/models/a.vvm")));
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        assert_eq!(launcher.launches().len(), 6);
        assert_eq!(voicevox.placement().map(|placement| placement.model), Some(PathBuf::from("/models/b.vvm")));
        assert!(launcher.stops.load(Ordering::SeqCst) >= 5, "each measurement and each replaced worker ended");
    }

    /// The resource budget counts the worker where it runs (#1971): while it starts, on the device
    /// its start asked for; once it is ready, where it says it runs. A change of the saved device
    /// replaces it only at the next message, so the saved one is not read. The device it was asked
    /// for tells whether a message on the saved device replaces it.
    #[test]
    fn the_placement_is_the_workers_own() {
        let at = |runs: Device, asked: Device| Some(Placement { runs, asked, model: files().model });
        let launcher = FakeLauncher::new(2.0);
        let voicevox = engine(launcher.clone());
        assert_eq!(voicevox.placement(), None);
        let seen = Mutex::new(Vec::new());
        voicevox
            .prepare(Device::Gpu, 3, &|| {
                seen.lock().unwrap().push(voicevox.placement());
                false
            })
            .unwrap();
        let seen = seen.into_inner().unwrap();
        // Asked once before the start shows itself (nothing runs yet), then while it starts.
        assert_eq!(seen.first(), Some(&None), "before it starts: {seen:?}");
        assert!(seen.len() > 1 && seen[1..].iter().all(|seen| *seen == at(Device::Gpu, Device::Gpu)), "while it starts: {seen:?}");
        assert_eq!(voicevox.placement(), at(Device::Gpu, Device::Gpu));
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        assert_eq!(voicevox.placement(), at(Device::Cpu, Device::Cpu));
        voicevox.stop();
        assert_eq!(voicevox.placement(), None);
        let mut failing = FakeLauncher::new(2.0);
        Arc::get_mut(&mut failing).unwrap().fail_measure = Some(codes::GPU_UNAVAILABLE);
        let failed = engine(failing);
        assert!(failed.prepare(Device::Gpu, 3, &|| false).is_err());
        assert_eq!(failed.placement(), None, "a failed start runs nothing");
        let missing = InAppVoicevox::new(FakeLauncher::new(2.0), Arc::new(|_| Err("voicevox_model_missing")));
        assert_eq!(missing.model_of(3), None, "a read without its voice model starts nothing");
        // A worker asked for the GPU that runs on the CPU: a message on the GPU keeps it.
        let mut cpu_only = FakeLauncher::new(2.0);
        Arc::get_mut(&mut cpu_only).unwrap().cpu_only = true;
        let on_cpu = engine(cpu_only.clone());
        on_cpu.prepare(Device::Gpu, 3, &|| false).unwrap();
        assert_eq!(on_cpu.placement(), at(Device::Cpu, Device::Gpu));
        on_cpu.prepare(Device::Gpu, 3, &|| false).unwrap();
        assert_eq!(cpu_only.launches().len(), 2, "one measurement and one worker");
    }

    /// A stop while a worker starts, as when text to speech goes off (#1971): the start keeps no
    /// worker and ends every process it began, whether the stop comes while it measures or as its
    /// worker gets ready. The stop does not wait for it, and the next start is not stopped.
    #[test]
    fn a_stop_while_it_starts_leaves_no_worker() {
        for (when, launched) in [("measuring", 1), ("getting ready", 2)] {
            let launcher = FakeLauncher::new(2.0);
            let voicevox = engine(launcher.clone());
            let stopped = AtomicBool::new(false);
            let error = voicevox
                .prepare(Device::Gpu, 3, &|| {
                    if launcher.launches().len() == launched && !stopped.swap(true, Ordering::SeqCst) {
                        voicevox.stop();
                    }
                    false
                })
                .unwrap_err();
            assert!(stopped.load(Ordering::SeqCst), "{when}");
            assert_eq!(error.code(), "cancelled", "{when}");
            assert_eq!((voicevox.status()["state"].as_str(), voicevox.placement()), (Some("stopped"), None), "{when}");
            assert!(locked(&voicevox.shared.slot.worker).is_none(), "{when}");
            assert_eq!(launcher.launches().len(), launched, "{when}: nothing started after the stop");
            assert_eq!(launcher.stops.load(Ordering::SeqCst), launched, "{when}: every process it began ended");
            voicevox.prepare(Device::Gpu, 3, &|| false).unwrap();
            assert_eq!(voicevox.status()["state"], "ready", "{when}: the next start");
        }
    }

    /// A release lets the worker go as a stop does, at once, and its process ends only as what it
    /// returns ends, so that one who holds a lock of its own ends it once the lock is free (#1971).
    #[test]
    fn a_released_worker_ends_as_the_release_ends() {
        let launcher = FakeLauncher::new(2.0);
        let voicevox = engine(launcher.clone());
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        let measured = launcher.stops.load(Ordering::SeqCst);
        let released = voicevox.release();
        assert_eq!((voicevox.status()["state"].as_str(), voicevox.placement()), (Some("stopped"), None));
        assert_eq!(launcher.stops.load(Ordering::SeqCst), measured, "the worker's process runs on until the release ends");
        released.end();
        assert_eq!(launcher.stops.load(Ordering::SeqCst), measured + 1);
        voicevox.release().end();
        assert_eq!(launcher.stops.load(Ordering::SeqCst), measured + 1, "no worker: nothing more ends");
    }

    /// Counts the calls of [`InAppVoicevox::on_left_change`].
    fn count_changes(voicevox: &InAppVoicevox) -> Arc<AtomicUsize> {
        let changes = Arc::new(AtomicUsize::new(0));
        let counted = changes.clone();
        voicevox.on_left_change(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }));
        changes
    }

    /// A process of the worker whose end a stop could not confirm is left running (#2136): it is
    /// kept, where it computes, until its launcher tells its end, and each change is told. The
    /// worker that runs is not one of them; a start's measuring process is.
    #[test]
    fn a_process_a_stop_could_not_confirm_gone_is_kept_until_it_ends() {
        let launcher = FakeLauncher::new(2.0);
        let voicevox = engine(launcher.clone());
        let changes = count_changes(&voicevox);
        voicevox.prepare(Device::Gpu, 3, &|| false).unwrap();
        assert_eq!((voicevox.left_running(), changes.load(Ordering::SeqCst)), (vec![], 0), "the measurement's end was confirmed");
        launcher.holding.store(true, Ordering::SeqCst);
        voicevox.stop();
        assert_eq!(voicevox.placement(), None);
        assert_eq!(voicevox.left_running(), [Device::Gpu], "the worker, where it computed");
        assert_eq!(changes.load(Ordering::SeqCst), 1);
        // A start on the CPU: its measuring process is left running too, and its worker runs.
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        assert_eq!(voicevox.left_running(), [Device::Gpu, Device::Cpu]);
        assert_eq!(voicevox.placement().map(|placement| placement.runs), Some(Device::Cpu));
        // A start on the GPU replaces that worker: it is left running, and the new measurement.
        voicevox.prepare(Device::Gpu, 3, &|| false).unwrap();
        assert_eq!(voicevox.left_running(), [Device::Gpu, Device::Cpu, Device::Cpu, Device::Gpu]);
        assert_eq!(changes.load(Ordering::SeqCst), 4);
        launcher.end_held();
        assert_eq!(voicevox.left_running(), [], "once they have ended");
        assert_eq!(changes.load(Ordering::SeqCst), 8, "as each joined the list and as each ended");
        assert_eq!(voicevox.placement().map(|placement| placement.runs), Some(Device::Gpu), "the worker that runs");

        // A worker asked for the GPU that computes on the CPU is kept where it computes, and so
        // is its measuring process.
        let mut cpu_only = FakeLauncher::new(2.0);
        Arc::get_mut(&mut cpu_only).unwrap().cpu_only = true;
        cpu_only.holding.store(true, Ordering::SeqCst);
        let on_cpu = engine(cpu_only.clone());
        on_cpu.prepare(Device::Gpu, 3, &|| false).unwrap();
        on_cpu.stop();
        assert_eq!(on_cpu.left_running(), [Device::Cpu, Device::Cpu]);
    }

    /// The processes of a start that fails or is stopped are kept as the worker's are (#2136):
    /// where they were asked to compute, until they say where they do.
    #[test]
    fn a_failed_or_stopped_start_keeps_the_processes_it_could_not_end() {
        let mut failing = FakeLauncher::new(2.0);
        Arc::get_mut(&mut failing).unwrap().fail_measure = Some(codes::GPU_UNAVAILABLE);
        failing.holding.store(true, Ordering::SeqCst);
        let failed = engine(failing.clone());
        assert!(failed.prepare(Device::Gpu, 3, &|| false).is_err());
        assert_eq!(failed.left_running(), [Device::Gpu], "the measuring process, where it was asked to compute");
        failing.end_held();
        assert_eq!(failed.left_running(), []);

        // A stop as the worker gets ready: the start ends it, as it ended its measuring process.
        let launcher = FakeLauncher::new(2.0);
        launcher.holding.store(true, Ordering::SeqCst);
        let voicevox = engine(launcher.clone());
        let stopped = AtomicBool::new(false);
        let error = voicevox
            .prepare(Device::Cpu, 3, &|| {
                if launcher.launches().len() == 2 && !stopped.swap(true, Ordering::SeqCst) {
                    voicevox.stop();
                }
                false
            })
            .unwrap_err();
        assert_eq!(error.code(), "cancelled");
        assert_eq!((voicevox.placement(), voicevox.left_running()), (None, vec![Device::Cpu, Device::Cpu]));
        launcher.end_held();
        assert_eq!(voicevox.left_running(), []);
    }

    /// A process that ends as its stop gives up, before it is kept, is not left running: its end
    /// is told at once. A stop that confirms the end keeps nothing and tells nothing.
    #[test]
    fn a_process_that_ended_before_it_was_kept_is_not_left_running() {
        let left = Arc::new(Left::default());
        let changes = Arc::new(AtomicUsize::new(0));
        let counted = changes.clone();
        assert!(left.changed.set(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        })).is_ok());
        let exit = Exit::default();
        left.end(
            Device::Gpu,
            &|| {
                exit.tell();
                false
            },
            &exit,
        );
        assert_eq!((left.running(), changes.load(Ordering::SeqCst)), (vec![], 2), "kept, then ended");
        left.end(Device::Gpu, &|| true, &Exit::default());
        assert_eq!((left.running(), changes.load(Ordering::SeqCst)), (vec![], 2));
    }

    /// The shipped worker's launcher tells the end of its process, whether a stop ended it or it
    /// ended by itself: a process a stop left running is counted until then (#2136).
    #[cfg(unix)]
    #[test]
    fn the_owned_launcher_tells_the_end_of_its_process() {
        let told = |exit: &Exit| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !exit.told() {
                assert!(Instant::now() < deadline, "its end is not told");
                thread::sleep(Duration::from_millis(5));
            }
        };
        let stopped = OwnedLauncher.start(Path::new("sleep"), &["30".into()]).unwrap();
        assert!(!stopped.exit.told());
        assert!((stopped.stop)(), "a stop ends it");
        told(&stopped.exit);
        let ending = OwnedLauncher.start(Path::new("true"), &[]).unwrap();
        told(&ending.exit);
    }

    /// A stop as a start looks up its voice, before the start shows a worker starting (#1971): the
    /// start shows none and begins no process, so that nothing is counted for it.
    #[test]
    fn a_stop_before_it_starts_leaves_it_stopped() {
        let launcher = FakeLauncher::new(2.0);
        let this: Arc<std::sync::OnceLock<InAppVoicevox>> = Arc::new(std::sync::OnceLock::new());
        let voicevox = InAppVoicevox::new(launcher.clone(), {
            let (this, stopped) = (this.clone(), AtomicBool::new(false));
            Arc::new(move |_style| {
                if !stopped.swap(true, Ordering::SeqCst) {
                    this.get().expect("set before the start").stop();
                }
                Ok(files())
            })
        });
        assert!(this.set(voicevox.clone()).is_ok());
        let error = voicevox.prepare(Device::Gpu, 3, &|| false).unwrap_err();
        assert_eq!(error.code(), "cancelled");
        assert_eq!((voicevox.status()["state"].as_str(), voicevox.placement()), (Some("stopped"), None));
        assert!(launcher.launches().is_empty(), "no process begins");
        voicevox.prepare(Device::Gpu, 3, &|| false).unwrap();
        assert_eq!(voicevox.status()["state"], "ready", "the next start");
    }

    /// A start that a stop overtook as it looked up the voice neither ends nor reuses the worker
    /// that another start has kept since: it is cancelled, and that worker stays.
    #[test]
    fn an_overtaken_start_leaves_the_next_starts_worker() {
        let launcher = FakeLauncher::new(2.0);
        let (looking, looked) = (channel(), channel::<()>());
        let voicevox = InAppVoicevox::new(launcher.clone(), {
            let (told, wait, first) = (looking.0, Mutex::new(looked.1), AtomicBool::new(true));
            Arc::new(move |_style| {
                if first.swap(false, Ordering::SeqCst) {
                    told.send(()).unwrap();
                    wait.lock().unwrap().recv().unwrap();
                }
                Ok(files())
            })
        });
        let overtaken = thread::spawn({
            let voicevox = voicevox.clone();
            move || voicevox.prepare(Device::Gpu, 3, &|| false)
        });
        looking.1.recv().unwrap();
        // Text to speech goes off and on again, and the next start keeps a worker on the CPU.
        voicevox.stop();
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        let stops = launcher.stops.load(Ordering::SeqCst);
        looked.0.send(()).unwrap();
        assert_eq!(overtaken.join().unwrap().unwrap_err().code(), "cancelled");
        assert_eq!(voicevox.status()["state"], "ready");
        assert_eq!(voicevox.placement().map(|placement| placement.runs), Some(Device::Cpu), "the next start's worker runs");
        assert_eq!(launcher.stops.load(Ordering::SeqCst), stops, "and nothing ended it");
    }

    /// A start already cancelled when it comes to the worker (an ON that an OFF cancelled, then
    /// another ON kept a worker) neither ends nor reuses the worker that runs: it is cancelled
    /// before it begins anything.
    #[test]
    fn a_cancelled_start_leaves_the_worker_that_runs() {
        let launcher = FakeLauncher::new(2.0);
        let voicevox = engine(launcher.clone());
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        let (launches, stops) = (launcher.launches().len(), launcher.stops.load(Ordering::SeqCst));
        for device in [Device::Gpu, Device::Cpu] {
            assert_eq!(voicevox.prepare(device, 3, &|| true).unwrap_err().code(), "cancelled", "{device:?}");
        }
        assert_eq!(voicevox.status()["state"], "ready");
        assert_eq!(voicevox.placement().map(|placement| placement.runs), Some(Device::Cpu), "the worker that runs stays");
        assert_eq!((launcher.launches().len(), launcher.stops.load(Ordering::SeqCst)), (launches, stops), "no process begins or ends");
    }

    /// Checks that what waits for the worker's lock, held here as `current`, does not hold the
    /// state's meanwhile, then lets it go on.
    fn waits_without_the_state(voicevox: &InAppVoicevox, current: MutexGuard<'_, Option<Arc<Worker>>>) {
        // Time for it to reach its wait; one that took the state's lock first holds it then.
        thread::sleep(Duration::from_millis(50));
        let deadline = Instant::now() + Duration::from_secs(5);
        while voicevox.shared.slot.state.try_lock().is_err() {
            assert!(Instant::now() < deadline, "the state's lock is held while the worker's is waited for");
            thread::sleep(Duration::from_millis(5));
        }
        drop(current);
    }

    /// A stop, and a start as it keeps its worker, take the worker's lock before the state's, as a
    /// read whose worker broke does (`produce`): none of them waits for another.
    #[test]
    fn the_locks_are_taken_in_one_order() {
        let voicevox = engine(FakeLauncher::new(2.0));
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        // The broken read holds the worker's lock, then takes the state's.
        let current = locked(&voicevox.shared.slot.worker);
        let stopping = thread::spawn({
            let voicevox = voicevox.clone();
            move || voicevox.stop()
        });
        waits_without_the_state(&voicevox, current);
        stopping.join().unwrap();
        assert_eq!(voicevox.status()["state"], "stopped");

        // A start under way keeps its worker once the lock held here is free.
        let (under_way, held) = (channel(), channel());
        let starting = thread::spawn({
            let voicevox = voicevox.clone();
            let (told, wait) = (under_way.0, Mutex::new(held.1));
            move || {
                let asked = AtomicBool::new(false);
                voicevox.prepare(Device::Cpu, 3, &|| {
                    if matches!(*locked(&voicevox.shared.slot.state), State::Starting { .. }) && !asked.swap(true, Ordering::SeqCst) {
                        told.send(()).unwrap();
                        wait.lock().unwrap().recv().unwrap();
                    }
                    false
                })
            }
        });
        under_way.1.recv().unwrap();
        let current = locked(&voicevox.shared.slot.worker);
        held.0.send(()).unwrap();
        waits_without_the_state(&voicevox, current);
        starting.join().unwrap().unwrap();
        assert_eq!(voicevox.status()["state"], "ready");
    }

    /// A worker whose process ends by itself, with no message or stop to see it, is not counted
    /// where it ran (#1971); the next start's worker is.
    #[test]
    fn a_worker_that_ended_by_itself_has_no_placement() {
        let launcher = FakeLauncher::new(2.0);
        let voicevox = engine(launcher.clone());
        voicevox.prepare(Device::Gpu, 3, &|| false).unwrap();
        let worker = locked(&voicevox.shared.slot.worker).clone().unwrap();
        // The stand-in ends and closes its output, as a worker's process that exits.
        let _ = worker.send(&Request::Quit);
        let deadline = Instant::now() + Duration::from_secs(10);
        while worker.alive.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "the worker's output stays open");
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(voicevox.placement(), None);
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        assert_eq!(voicevox.placement(), Some(Placement { runs: Device::Cpu, asked: Device::Cpu, model: files().model }));
    }

    #[test]
    fn a_failed_start_says_why_and_reads_nothing() {
        let mut launcher = FakeLauncher::new(2.0);
        Arc::get_mut(&mut launcher).unwrap().fail_measure = Some(codes::GPU_UNAVAILABLE);
        let voicevox = engine(launcher.clone());
        let error = voicevox.synthesize(&request("こんにちは。", "3", Device::Gpu), &CancelToken::new()).err().unwrap();
        assert_eq!(error.code(), "voicevox_gpu_unavailable");
        assert_eq!(launcher.launches().len(), 1, "no worker reads after a failed measurement");
        assert_eq!((voicevox.status()["state"].as_str(), voicevox.status()["error_code"].as_str()), (Some("failed"), Some("voicevox_gpu_unavailable")));
        let missing = InAppVoicevox::new(FakeLauncher::new(2.0), Arc::new(|_| Err("voicevox_model_missing")));
        assert_eq!(missing.synthesize(&request("こんにちは。", "3", Device::Cpu), &CancelToken::new()).err().unwrap().code(), "voicevox_model_missing");
    }

    #[test]
    fn a_request_failure_is_its_code_and_the_worker_keeps_reading() {
        let launcher = FakeLauncher::new(2.0);
        let voicevox = engine(launcher.clone());
        let error = samples(voicevox.synthesize(&request("こんにちは。", "404", Device::Cpu), &CancelToken::new()).unwrap()).unwrap_err();
        assert_eq!(error.code(), "voicevox_style_missing");
        assert_eq!(samples(voicevox.synthesize(&request("はい。", "3", Device::Cpu), &CancelToken::new()).unwrap()).unwrap(), 140);
        assert_eq!(launcher.launches().len(), 2);
        for (text, style) in [("hello", "3"), ("   ", "3"), ("こんにちは。", "zundamon")] {
            let mut asked = request(text, style, Device::Cpu);
            if text == "hello" {
                asked.language = "en";
            }
            assert!(voicevox.synthesize(&asked, &CancelToken::new()).is_err(), "{text} {style}");
        }
    }

    #[test]
    fn a_stop_ends_the_message_and_the_next_one_is_read() {
        let mut launcher = FakeLauncher::new(2.0);
        Arc::get_mut(&mut launcher).unwrap().frames = 20_000;
        let voicevox = engine(launcher.clone());
        let token = CancelToken::new();
        let mut frames = voicevox.synthesize(&request("こんにちは。", "3", Device::Cpu), &token).unwrap();
        assert!(frames.next().unwrap().is_ok());
        token.cancel();
        let rest: Vec<_> = frames.collect();
        assert!(rest.last().is_some_and(|last| last.as_ref().is_err_and(|e| e.code() == "cancelled")), "{} frames after the stop", rest.len());
        // The next message is read whole: the cancelled one's late parts are passed over by id.
        assert_eq!(samples(voicevox.synthesize(&request("はい。", "3", Device::Cpu), &CancelToken::new()).unwrap()).unwrap(), 40_000);
        assert_eq!(launcher.launches().len(), 2, "the same worker");
    }

    #[test]
    fn a_worker_that_ended_is_measured_and_started_again() {
        let launcher = FakeLauncher::new(2.0);
        let voicevox = engine(launcher.clone());
        voicevox.prepare(Device::Cpu, 3, &|| false).unwrap();
        // The worker's pipes close, as when it crashes.
        let worker = locked(&voicevox.shared.slot.worker).clone().unwrap();
        *locked(&worker.input) = Box::new(io::sink());
        let _ = worker.send(&Request::Quit);
        worker.alive.store(false, Ordering::SeqCst);
        // A dead worker is not reused: a new one is measured and started.
        assert_eq!(samples(voicevox.synthesize(&request("はい。", "3", Device::Cpu), &CancelToken::new()).unwrap()).unwrap(), 140);
        assert_eq!(launcher.launches().len(), 4);
    }
}
