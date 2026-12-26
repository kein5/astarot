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
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::loop_::Timeout;
use pw::spa;

use crate::app_capture::{AppCaptureState, AppCaptureStatus, RunningAudioApp, SpeakerApp};
use crate::code::Code;
use crate::error::{Error, Result};
use crate::graph::{self, AppStream};
use crate::sync::Worker;
use crate::windows_route::{Capture, CaptureCallbacks};

pub const RATE: u32 = 48000;
const LATENCY_FRAMES: u32 = 960;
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
    quit: Arc<AtomicBool>,
    status: AppCaptureStatus,
    worker: Option<Worker>,
    released: bool,
}

impl PipeWireAppCapture {
    pub fn new(target: SpeakerApp, node_name: &str, fill_silence: bool, callbacks: CaptureCallbacks) -> Self {
        Self {
            target,
            node_name: node_name.to_owned(),
            fill_silence,
            callbacks: Some(callbacks),
            quit: Arc::new(AtomicBool::new(false)),
            status: AppCaptureStatus::new(AppCaptureState::WaitingForApp),
            worker: None,
            released: true,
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
        let quit = self.quit.clone();
        let target = self.target.clone();
        let node_name = self.node_name.clone();
        let fill_silence = self.fill_silence;
        let status = self.status.clone();
        let worker = Worker::spawn("astarot-pw-app-capture", move || {
            run(&quit, &target, &node_name, fill_silence, &status, callbacks, &ready);
        })
        .map_err(|_| Error::new(Code::AsrCaptureStreamCreateFailed))?;

        match started.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => {
                self.worker = Some(worker);
                Ok(())
            }
            Ok(Err(error)) => {
                worker.join(Duration::from_millis(500));
                Err(error)
            }
            Err(_) => {
                self.quit.store(true, Ordering::SeqCst);
                worker.join(Duration::from_millis(500));
                Err(Error::new(Code::AsrCaptureStreamCreateFailed))
            }
        }
    }

    fn request_stop(&self) {
        self.quit.store(true, Ordering::SeqCst);
    }

    fn stop(&mut self) {
        self.request_stop();
        if let Some(worker) = self.worker.take() {
            self.released = worker.join(Duration::from_millis(500));
        }
    }

    fn released(&self) -> bool {
        self.released
    }
}

impl Drop for PipeWireAppCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
struct Seen {
    heard: Option<Instant>,
    connected: bool,
    ended: bool,
    refused: bool,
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
    let unavailable = |_| Error::new(Code::AsrCaptureStreamCreateFailed);
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(unavailable)?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(unavailable)?;
    let core = context.connect_rc(None).map_err(unavailable)?;

    let cookie = Rc::new(std::cell::Cell::new(None));
    let seen_cookie = cookie.clone();
    let _core_listener = core.add_listener_local().info(move |info| seen_cookie.set(Some(info.cookie()))).register();
    let start = Instant::now();
    while cookie.get().is_none() {
        if quit.load(Ordering::SeqCst) {
            return Ok(AttachOutcome::Stopped);
        }
        if start.elapsed() >= Duration::from_secs(3)
            || mainloop.loop_().iterate(Timeout::Finite(Duration::from_millis(10))) < 0
        {
            return Err(Error::new(Code::AsrCaptureCoreError));
        }
    }
    if cookie.get() != Some(target.endpoint.cookie) {
        return Ok(AttachOutcome::StreamEnded);
    }

    // Stream/Output/Audio nodes expose regular output ports (not sink monitor ports), so
    // `stream.capture.sink` is intentionally omitted here.
    let properties = pw::properties::properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::NODE_NAME => node_name,
        "target.object" => target.endpoint.serial.to_string(),
        *pw::keys::NODE_LATENCY => format!("{LATENCY_FRAMES}/{RATE}"),
        "node.dont-fallback" => "true",
        "node.dont-reconnect" => "true",
        "node.dont-move" => "true",
    };
    let stream = pw::stream::StreamRc::new(core, node_name, properties).map_err(unavailable)?;
    let seen = Rc::new(RefCell::new(Seen::default()));
    let (heard, changed, delivering) = (seen.clone(), seen.clone(), callbacks.clone());
    let _listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            let Some(slice) = data.data() else { return };
            let end = offset.saturating_add(size).min(slice.len());
            let bytes = &slice[offset.min(end)..end];
            let bytes = &bytes[..bytes.len() / 2 * 2];
            heard.borrow_mut().heard = Some(Instant::now());
            if !bytes.is_empty() && !(delivering.borrow_mut().on_audio)(bytes) {
                heard.borrow_mut().refused = true;
            }
        })
        .state_changed(move |_, _, _, new| {
            let mut seen = changed.borrow_mut();
            match new {
                pw::stream::StreamState::Streaming | pw::stream::StreamState::Paused => seen.connected = true,
                pw::stream::StreamState::Error(_) => seen.ended = true,
                pw::stream::StreamState::Unconnected => seen.ended |= seen.connected,
                pw::stream::StreamState::Connecting => {}
            }
        })
        .register()
        .map_err(unavailable)?;

    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::S16LE);
    info.set_rate(RATE);
    info.set_channels(1);
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    position[0] = spa::sys::SPA_AUDIO_CHANNEL_MONO;
    info.set_position(position);
    let bytes = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(spa::pod::Object {
            type_: spa::sys::SPA_TYPE_OBJECT_Format,
            id: spa::sys::SPA_PARAM_EnumFormat,
            properties: info.into(),
        }),
    )
    .map_err(|_| Error::new(Code::AsrCaptureFormatInvalid))?
    .0
    .into_inner();
    let mut params = [spa::pod::Pod::from_bytes(&bytes).ok_or_else(|| Error::new(Code::AsrCaptureFormatInvalid))?];
    stream
        .connect(
            spa::utils::Direction::Input,
            None,
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .map_err(|_| Error::new(Code::AsrCaptureStreamConnectFailed))?;

    let mut last_audio = Instant::now();
    let mut last_check = Instant::now();
    let outcome = loop {
        if quit.load(Ordering::SeqCst) {
            break Ok(AttachOutcome::Stopped);
        }
        {
            let seen_ref = seen.borrow();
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
        if mainloop.loop_().iterate(Timeout::Finite(Duration::from_millis(10))) < 0 {
            break Err(Error::new(Code::AsrCaptureCoreError));
        }
    };
    let _ = stream.disconnect();
    outcome
}
