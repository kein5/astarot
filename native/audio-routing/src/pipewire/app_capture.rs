//! Per-application speaker capture on Linux through PipeWire playback streams
//! (`Stream/Output/Audio`).
//!
//! Instead of capturing the monitor of an entire `Audio/Sink`, this stream resolves the target
//! application's playback stream (`application.process.binary` / `application.name`) and connects
//! a PipeWire input stream directly to its output ports (`target.object = <serial>`, without
//! `stream.capture.sink`). When the target application is absent, exits or restarts its stream,
//! the worker stays alive in [`AppCaptureState::WaitingForApp`], delivers silence when requested,
//! and reattaches automatically as soon as a matching playback stream appears.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::loop_::Timeout;

use super::capture::{connect_mono_stream, StreamWorker, RATE};
use crate::app_capture::{AppCaptureState, AppCaptureStatus, RunningAudioApp, SpeakerApp};
use crate::code::Code;
use crate::error::{Error, Result};
use crate::graph::{self, AppStream};
use crate::sync::Worker;
use crate::windows_route::{Capture, CaptureCallbacks};

/// Polling cadence while waiting for the app or checking stream liveness.
const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// After this long without a packet while attached, emit silence when `fill_silence` is enabled.
const SILENCE_AFTER: Duration = Duration::from_millis(60);
const MAX_SILENCE: Duration = Duration::from_secs(1);
/// 20 ms of 48 kHz mono 16-bit PCM silence.
const SILENCE_20MS_BYTES: usize = 960 * 2;

/// Lists applications currently playing audio through PipeWire (`Stream/Output/Audio`),
/// excluding ASTAROT's own playback streams.
pub fn list_audio_apps() -> Result<Vec<RunningAudioApp>> {
    let data = crate::pipewire::read_graph_data(true, None).map_err(|_| Error::new(Code::PipewireUnavailable))?;
    Ok(graph::running_audio_apps(&data, std::process::id()))
}

fn silence_bytes(gap: Duration) -> usize {
    let frames = (gap.min(MAX_SILENCE).as_secs_f64() * f64::from(RATE)) as usize;
    frames * 2
}

pub struct PipeWireAppCapture {
    target: SpeakerApp,
    node_name: String,
    fill_silence: bool,
    callbacks: Option<CaptureCallbacks>,
    status: AppCaptureStatus,
    lifecycle: StreamWorker,
}

impl PipeWireAppCapture {
    pub fn new(target: SpeakerApp, node_name: &str, fill_silence: bool, callbacks: CaptureCallbacks) -> Self {
        Self {
            target,
            node_name: node_name.to_owned(),
            fill_silence,
            callbacks: Some(callbacks),
            status: AppCaptureStatus::new(AppCaptureState::WaitingForApp),
            lifecycle: StreamWorker::new(),
        }
    }

    pub fn status(&self) -> AppCaptureStatus {
        self.status.clone()
    }

    pub fn waiting_for_app(&self) -> bool {
        self.status.waiting_for_app()
    }
}

impl Capture for PipeWireAppCapture {
    fn start(&mut self) -> Result<()> {
        let callbacks = self.callbacks.take().ok_or_else(|| Error::new(Code::AsrCaptureSingleUse))?;
        // Verify PipeWire itself is reachable before starting the supervision loop.
        let initial_graph = crate::pipewire::read_graph_data(true, None)
            .map_err(|_| Error::new(Code::AsrCaptureStreamCreateFailed))?;
        if graph::select_app_stream(&initial_graph, &self.target.executable, std::process::id()).is_some() {
            self.status.set(AppCaptureState::Capturing);
        } else {
            self.status.set(AppCaptureState::WaitingForApp);
        }

        let (ready, started) = mpsc::channel();
        let quit = self.lifecycle.quit_flag();
        let target = self.target.clone();
        let node_name = self.node_name.clone();
        let fill_silence = self.fill_silence;
        let status = self.status.clone();
        let worker = Worker::spawn("astarot-pw-app-capture", move || {
            run(&quit, &target, &node_name, fill_silence, &status, callbacks, &ready);
        })
        .map_err(|_| Error::new(Code::AsrCaptureStreamCreateFailed))?;
        self.lifecycle.wait_started(worker, started)
    }

    fn request_stop(&self) {
        self.lifecycle.request_stop();
    }

    fn stop(&mut self) {
        self.lifecycle.stop();
    }

    fn released(&self) -> bool {
        self.lifecycle.released()
    }
}

impl Drop for PipeWireAppCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

enum AttachOutcome {
    Stopped,
    StreamEnded,
}

fn run(
    quit: &AtomicBool,
    target: &SpeakerApp,
    node_name: &str,
    fill_silence: bool,
    status: &AppCaptureStatus,
    callbacks: CaptureCallbacks,
    ready: &mpsc::Sender<Result<()>>,
) {
    let callbacks = Rc::new(RefCell::new(callbacks));
    pw::init();
    let _ = ready.send(Ok(()));

    let own_pid = std::process::id();
    let silence_frame = vec![0u8; SILENCE_20MS_BYTES];

    while !quit.load(Ordering::SeqCst) {
        let data = match crate::pipewire::read_graph_data(true, None) {
            Ok(data) => data,
            Err(_) => {
                if !quit.load(Ordering::SeqCst) {
                    (callbacks.borrow_mut().on_error)(Code::AsrCaptureCoreError.as_str());
                }
                return;
            }
        };

        let Some(stream_target) = graph::select_app_stream(&data, &target.executable, own_pid) else {
            status.set(AppCaptureState::WaitingForApp);
            let wait_until = Instant::now() + POLL_INTERVAL;
            while Instant::now() < wait_until && !quit.load(Ordering::SeqCst) {
                if fill_silence && !(callbacks.borrow_mut().on_audio)(&silence_frame) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            continue;
        };

        status.set(AppCaptureState::Capturing);
        match attach_once(quit, &stream_target, node_name, fill_silence, &callbacks, own_pid) {
            Ok(AttachOutcome::Stopped) => return,
            Ok(AttachOutcome::StreamEnded) => {
                // Target stream ended (app closed or recreated its stream); loop to re-resolve.
                continue;
            }
            Err(error) => {
                if !quit.load(Ordering::SeqCst) {
                    (callbacks.borrow_mut().on_error)(error.code());
                }
                return;
            }
        }
    }
}

fn attach_once(
    quit: &AtomicBool,
    target: &AppStream,
    node_name: &str,
    fill_silence: bool,
    callbacks: &Rc<RefCell<CaptureCallbacks>>,
    own_pid: u32,
) -> Result<AttachOutcome> {
    // Stream/Output/Audio nodes expose regular output ports (not sink monitor ports), so
    // `capture_sink` is false here.
    let connected = match connect_mono_stream(
        quit,
        target.endpoint.serial,
        target.endpoint.cookie,
        node_name,
        false,
        callbacks,
    ) {
        Ok(connected) => connected,
        Err(_) if quit.load(Ordering::SeqCst) => return Ok(AttachOutcome::Stopped),
        Err(error) if error.is(Code::AsrCaptureEndpointChanged) => return Ok(AttachOutcome::StreamEnded),
        Err(error) => return Err(error),
    };

    let mut last_audio = Instant::now();
    let mut last_check = Instant::now();
    let outcome = loop {
        if quit.load(Ordering::SeqCst) {
            break Ok(AttachOutcome::Stopped);
        }
        {
            let seen_ref = connected.seen.borrow();
            if seen_ref.refused {
                break Ok(AttachOutcome::Stopped);
            }
            if seen_ref.ended {
                break Ok(AttachOutcome::StreamEnded);
            }
            if let Some(heard_at) = seen_ref.heard
                && heard_at > last_audio
            {
                last_audio = heard_at;
            }
        }
        if fill_silence {
            let gap = last_audio.elapsed();
            if gap >= SILENCE_AFTER {
                let silence = vec![0u8; silence_bytes(gap)];
                last_audio = Instant::now();
                if !(callbacks.borrow_mut().on_audio)(&silence) {
                    break Ok(AttachOutcome::Stopped);
                }
            }
        }
        if last_check.elapsed() >= POLL_INTERVAL {
            last_check = Instant::now();
            match crate::pipewire::read_graph_data(true, None) {
                Ok(data) => {
                    let still_alive = graph::app_streams(&data, own_pid)
                        .iter()
                        .any(|s| s.endpoint == target.endpoint);
                    if !still_alive {
                        break Ok(AttachOutcome::StreamEnded);
                    }
                }
                Err(_) => break Err(Error::new(Code::AsrCaptureCoreError)),
            }
        }
        if connected.mainloop.loop_().iterate(Timeout::Finite(Duration::from_millis(10))) < 0 {
            break Err(Error::new(Code::AsrCaptureCoreError));
        }
    };
    let _ = connected.stream.disconnect();
    outcome
}
