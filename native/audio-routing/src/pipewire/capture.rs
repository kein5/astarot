//! One explicit microphone, or the monitor of one speaker, through a native PipeWire capture
//! stream, as 48 kHz mono s16le (decision 11 in `docs/records/core-integration.md`, and
//! realtime recognition since decision 2 of #733).
//!
//! Python captured it with the `vrct-asr-capture` helper (`PipeWireCapture` of
//! [`capture_pipewire.py`]); here it is a stream of the app, as the outputs are (`output.rs`). The
//! stream runs on its own thread with its own connection, targets the source's serial once the
//! graph confirmed its identity, and is never moved, reconnected or fallen back to another
//! input. A failure is told once, by the helper's codes (`asr_capture_*`): no audio within 5 s
//! of the start, a gap of 2 s after it, or the stream ending. Nothing of the audio is logged.
//!
//! [`capture_pipewire.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_pipewire.py

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::loop_::Timeout;
use pw::spa;

use crate::error::{Error, Result};
use crate::code::Code;
use crate::graph::{self, Endpoint};
use crate::sync::Worker;
use crate::windows_route::{Capture, CaptureCallbacks};

pub const RATE: u32 = 48000;
/// A 20 ms quantum, the part the conversion cuts the microphone into.
const LATENCY_FRAMES: u32 = 960;
/// The first audio may take this long (`asr_capture_start_timeout`).
pub const START_TIMEOUT: Duration = Duration::from_secs(5);
/// A gap this long after it ends the capture (`asr_capture_stalled`; Python's `_FRAME_TIMEOUT_NS`).
pub const STALL_TIMEOUT: Duration = Duration::from_secs(2);

/// Shared worker lifecycle for PipeWire capture streams.
pub(super) struct StreamWorker {
    quit: Arc<AtomicBool>,
    worker: Option<Worker>,
    /// The stream's thread ended within the stop's wait.
    released: bool,
}

impl StreamWorker {
    pub(super) fn new() -> Self {
        Self { quit: Arc::new(AtomicBool::new(false)), worker: None, released: true }
    }

    pub(super) fn quit_flag(&self) -> Arc<AtomicBool> {
        self.quit.clone()
    }

    pub(super) fn wait_started(&mut self, worker: Worker, started: mpsc::Receiver<Result<()>>) -> Result<()> {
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

    pub(super) fn request_stop(&self) {
        self.quit.store(true, Ordering::SeqCst);
    }

    pub(super) fn stop(&mut self) {
        self.request_stop();
        if let Some(worker) = self.worker.take() {
            self.released = worker.join(Duration::from_millis(500));
        }
    }

    pub(super) fn released(&self) -> bool {
        self.released
    }
}

pub struct PipeWireCapture {
    source: Endpoint,
    node_name: String,
    callbacks: Option<CaptureCallbacks>,
    lifecycle: StreamWorker,
}

impl PipeWireCapture {
    /// A capture of `source` that starts on [`Capture::start`]; `node_name` names its stream. A
    /// source of class `Audio/Sink` (a speaker) is captured from its monitor
    /// (`stream.capture.sink`, as `vrct-asr-capture` did).
    pub fn new(source: Endpoint, node_name: &str, callbacks: CaptureCallbacks) -> Self {
        Self {
            source,
            node_name: node_name.to_owned(),
            callbacks: Some(callbacks),
            lifecycle: StreamWorker::new(),
        }
    }
}

impl Capture for PipeWireCapture {
    fn start(&mut self) -> Result<()> {
        let callbacks = self.callbacks.take().ok_or_else(|| Error::new(Code::AsrCaptureSingleUse))?;
        // The source must still be the node it was chosen as.
        let data = crate::pipewire::read_graph_data(true, None).map_err(|_| Error::new(Code::AsrCaptureEndpointMissing))?;
        match graph::endpoint(&data, &self.source.name, &self.source.media_class) {
            Ok(found) if found == self.source => {}
            Ok(_) => return Err(Error::new(Code::AsrCaptureEndpointChanged)),
            Err(_) => return Err(Error::new(Code::AsrCaptureEndpointMissing)),
        }
        let (ready, started) = mpsc::channel();
        let (quit, source, node_name) = (self.lifecycle.quit_flag(), self.source.clone(), self.node_name.clone());
        let worker = Worker::spawn("astarot-pipewire-capture", move || run(&quit, &source, &node_name, callbacks, &ready))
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

impl Drop for PipeWireCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What the stream's callbacks saw, on the stream's own thread.
#[derive(Default)]
pub(super) struct Seen {
    pub(super) heard: Option<Instant>,
    pub(super) connected: bool,
    pub(super) ended: bool,
    /// `on_audio` asked to stop.
    pub(super) refused: bool,
}

/// An active 48 kHz mono s16le PipeWire input stream pinned to one target object serial.
pub(super) struct ConnectedStream {
    pub(super) seen: Rc<RefCell<Seen>>,
    _listener: pw::stream::StreamListener<()>,
    pub(super) stream: pw::stream::StreamRc,
    pub(super) mainloop: pw::main_loop::MainLoopRc,
}

/// Connects a 48 kHz mono s16le PipeWire capture stream to `target_serial` after verifying the
/// PipeWire server cookie matches `expected_cookie`.
pub(super) fn connect_mono_stream(
    quit: &AtomicBool,
    target_serial: u64,
    expected_cookie: u32,
    node_name: &str,
    capture_sink: bool,
    callbacks: &Rc<RefCell<CaptureCallbacks>>,
) -> Result<ConnectedStream> {
    let unavailable = |_| Error::new(Code::AsrCaptureStreamCreateFailed);
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(unavailable)?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(unavailable)?;
    let core = context.connect_rc(None).map_err(unavailable)?;
    // The graph observer and the stream use different connections. A new
    // server can reuse a serial between the graph check and this connect.
    let cookie = Rc::new(std::cell::Cell::new(None));
    let seen_cookie = cookie.clone();
    let _core_listener = core.add_listener_local().info(move |info| seen_cookie.set(Some(info.cookie()))).register();
    let start = Instant::now();
    while cookie.get().is_none() {
        if quit.load(Ordering::SeqCst)
            || start.elapsed() >= Duration::from_secs(3)
            || mainloop.loop_().iterate(Timeout::Finite(Duration::from_millis(10))) < 0
        {
            return Err(Error::new(Code::AsrCaptureCoreError));
        }
    }
    if cookie.get() != Some(expected_cookie) {
        return Err(Error::new(Code::AsrCaptureEndpointChanged));
    }
    let mut properties = pw::properties::properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::NODE_NAME => node_name,
        "target.object" => target_serial.to_string(),
        *pw::keys::NODE_LATENCY => format!("{LATENCY_FRAMES}/{RATE}"),
        "node.dont-fallback" => "true",
        "node.dont-reconnect" => "true",
        "node.dont-move" => "true",
    };
    if capture_sink {
        properties.insert(*pw::keys::STREAM_CAPTURE_SINK, "true");
    }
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
            // Whole samples only.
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
    Ok(ConnectedStream { seen, _listener, stream, mainloop })
}

fn run(quit: &AtomicBool, source: &Endpoint, node_name: &str, callbacks: CaptureCallbacks, ready: &mpsc::Sender<Result<()>>) {
    let callbacks = Rc::new(RefCell::new(callbacks));
    let mut told = false;
    let result = stream(quit, source, node_name, &callbacks, ready, &mut told);
    if let Err(error) = result {
        if told {
            (callbacks.borrow_mut().on_error)(error.code());
        } else {
            let _ = ready.send(Err(error));
        }
    }
}

/// Runs the stream until it is stopped or fails; `told` is set once the start was answered.
fn stream(
    quit: &AtomicBool,
    source: &Endpoint,
    node_name: &str,
    callbacks: &Rc<RefCell<CaptureCallbacks>>,
    ready: &mpsc::Sender<Result<()>>,
    told: &mut bool,
) -> Result<()> {
    pw::init();
    let monitor = source.media_class == "Audio/Sink";
    let connected = connect_mono_stream(quit, source.serial, source.cookie, node_name, monitor, callbacks)?;
    let _ = ready.send(Ok(()));
    *told = true;

    let opened = Instant::now();
    let result = loop {
        if quit.load(Ordering::SeqCst) {
            break Ok(());
        }
        {
            let seen = connected.seen.borrow();
            if seen.refused {
                break Ok(());
            }
            if seen.ended {
                break Err(Error::new(Code::AsrCaptureStreamDisconnected));
            }
            match seen.heard {
                None if opened.elapsed() >= START_TIMEOUT => break Err(Error::new(Code::AsrCaptureStartTimeout)),
                Some(heard) if heard.elapsed() >= STALL_TIMEOUT => break Err(Error::new(Code::AsrCaptureStalled)),
                _ => {}
            }
        }
        if connected.mainloop.loop_().iterate(Timeout::Finite(Duration::from_millis(10))) < 0 {
            break Err(Error::new(Code::AsrCaptureCoreError));
        }
    };
    let _ = connected.stream.disconnect();
    result
}
