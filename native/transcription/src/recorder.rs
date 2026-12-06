//! The recorder of one source (`_AudioDeviceSession` of [`model.py`] with
//! `BaseEnergyAndAudioRecorder` and `AudioTranscriber`): one capture of the device feeds the
//! volume meter, the energy listener and, when recognition is on, the phrase builder and the
//! engine.
//!
//! Threads: the capture's own, which only queues; the listener, which cuts phrases and reports
//! the volume; the transcriber, which builds utterances and asks the engine. A slow engine
//! never stalls the capture: phrases wait in a queue of 20, and the oldest is dropped when it
//! is full (`putDroppingOldestOnFull`).
//!
//! Phrases are cut by the energy listener, or by a VAD engine when the settings carry one
//! ([`crate::vad`]); the transcriber then joins them the way that path needs.
//!
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py

use astarot_error_codes::{DiagnosticCause, UiErrorCode};
use crate::Transcript;
use crate::capture::{Capture, CaptureError, CapturePlatform, Source, Target};
use crate::diagnostics::{Diagnostics, Event as Diagnosed, Stage};
use crate::energy::EnergyListener;
use crate::pcm;
use crate::phrases::{Clip, Merge, Note, Phrases};
use crate::providers::{ApiError, AsrFailed};
use crate::vad::{Noted, Segmenter, Vad};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use astarot_audio_routing::identity::Device;

/// `_AUDIO_QUEUE_MAXSIZE`.
const AUDIO_QUEUE: usize = 20;
/// How long the recorder waits for a device to open (`_MIC_OPEN_TIMEOUT_SEC`).
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a stop waits for an engine request in flight (`TRANSCRIPT_STOP_JOIN_TIMEOUT`).
pub const STOP_WAIT: Duration = Duration::from_secs(15);
/// How far back the level a recorder reports reaches (#1622): the screens read it every 500 ms
/// while Mic input runs, as they read realtime captions' (`realtime::session`).
const LEVEL_WINDOW: Duration = Duration::from_millis(500);

/// The settings a recorder starts with (`_create_recorder`, `_create_transcriber`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub threshold: f64,
    pub automatic_threshold: bool,
    /// `*_RECORD_TIMEOUT`, at most the phrase timeout.
    pub record_timeout: f64,
    pub phrase_timeout: f64,
    pub max_phrases: usize,
    /// The VAD that cuts phrases in place of the energy listener (`*_ENABLE_VAD` with an engine
    /// at hand); `None` cuts by energy.
    pub vad: Option<Vad>,
    /// Where the queue, the VAD and the phrase builder are counted (`utterance_diagnostics`);
    /// `None` counts nothing.
    pub diagnostics: Option<Diagnostics>,
}

/// A failure of the pipeline, by its error code and stage (`AudioPipelineFailure`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: UiErrorCode,
    pub stage: &'static str,
    /// Why the engine failed, for an `ASR_ERROR` from an engine's answer (`TRANSCRIPTION_API_*`:
    /// a refused key, a rate limit, a timeout, a server error). The code stays `ASR_ERROR`.
    pub cause: Option<UiErrorCode>,
}

impl Failure {
    pub const OPEN: Failure = Failure { code: UiErrorCode::AudioOpenError, stage: "recording", cause: None };
    pub const READ: Failure = Failure { code: UiErrorCode::AudioReadError, stage: "recording", cause: None };
    pub const ASR: Failure = Failure { code: UiErrorCode::AsrError, stage: "asr", cause: None };

    /// The engine failed for every candidate, for this reason.
    pub fn asr(error: ApiError) -> Failure {
        Failure { cause: Some(error.code()), ..Failure::ASR }
    }
}

/// What the recorder tells its owner. Called on the recorder's threads.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The rms of a buffer, for the volume meter.
    Energy(u32),
    Transcript(Transcript),
    /// The pipeline stopped; reported once.
    Failed(Failure),
}

/// Recognises an utterance of mono samples at a rate.
pub type Recognize = Box<dyn FnMut(&[i16], u32) -> Result<Option<Transcript>, AsrFailed> + Send>;

struct Shared {
    source: Source,
    diagnostics: Option<Diagnostics>,
    stop: AtomicBool,
    /// Mute sync holds the source back while set (shared with the owner, which sets it).
    paused: Arc<AtomicBool>,
    failed: AtomicBool,
    clips: Mutex<ClipQueue>,
    ready: Condvar,
    /// An engine request is in flight ([`Asking`]); `answered` tells when it ends.
    asking: Mutex<bool>,
    answered: Condvar,
    on_event: Arc<dyn Fn(Event) + Send + Sync>,
    /// The rms of each piece of audio heard in the last [`LEVEL_WINDOW`], with when it came
    /// (#1622).
    recent: Mutex<VecDeque<(Instant, u32)>>,
}

#[derive(Default)]
struct ClipQueue {
    clips: VecDeque<Clip>,
    format: Option<(u32, usize)>,
    /// A resume asks the transcriber to forget what it was building.
    reset: bool,
}

impl Shared {
    fn fail(&self, failure: Failure) -> bool {
        if self.stop.load(Ordering::SeqCst) || self.failed.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.stop.store(true, Ordering::SeqCst);
        self.ready.notify_all();
        (self.on_event)(Event::Failed(failure));
        true
    }

    fn running(&self) -> bool {
        !self.stop.load(Ordering::SeqCst)
    }

    fn heard(&self, level: u32) {
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        recent.push_back((now, level));
        while recent.front().is_some_and(|(heard, _)| now.duration_since(*heard) > LEVEL_WINDOW) {
            recent.pop_front();
        }
    }

    fn level(&self) -> u32 {
        let recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        recent.iter().filter(|(heard, _)| heard.elapsed() <= LEVEL_WINDOW).map(|(_, level)| *level).max().unwrap_or(0)
    }
}

/// Where the recorder's capture causes come from in the diagnostic log (`error.log`) when an
/// underlying capture error does not carry its own origin (#1350).
const CAPTURE_ORIGIN: &str = "transcription.recorder.capture";

/// Diagnostic cause for a capture open failure: keeps the underlying OS cause (such as a WASAPI
/// `HRESULT`) when present, otherwise records the capture's fixed error code name.
fn open_failure_cause(error: &CaptureError) -> DiagnosticCause {
    match error.cause() {
        Some(&cause) => cause,
        None => DiagnosticCause::new(CAPTURE_ORIGIN, error.name()),
    }
}

/// Returned by [`Recorder::start`] when no candidate device could be opened or a worker thread
/// could not start. Carries the deduplicated diagnostic causes so the caller can release locks and
/// notify the UI before writing them to the diagnostic log (`error.log`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartFailure {
    pub failure: Failure,
    causes: Vec<DiagnosticCause>,
}

impl StartFailure {
    fn from_open_errors(errors: &[CaptureError]) -> Self {
        let causes = if errors.is_empty() {
            vec![DiagnosticCause::new(CAPTURE_ORIGIN, "no_candidates")]
        } else {
            let mut unique = Vec::new();
            for error in errors {
                let cause = open_failure_cause(error);
                if !unique.contains(&cause) {
                    unique.push(cause);
                }
            }
            unique
        };
        Self { failure: Failure::OPEN, causes }
    }

    fn spawn_failed() -> Self {
        Self {
            failure: Failure::OPEN,
            causes: vec![DiagnosticCause::new(CAPTURE_ORIGIN, "thread_spawn_failed")],
        }
    }

    /// Deduplicated diagnostic causes captured during open attempts.
    pub fn causes(&self) -> &[DiagnosticCause] {
        &self.causes
    }

    /// Writes the captured diagnostic causes to the process-wide diagnostic sink (`error.log`).
    /// Call after releasing recorder locks and notifying the UI of the failure.
    pub fn report_causes(&self) {
        for cause in &self.causes {
            astarot_error_codes::report_cause(self.failure.code.as_str(), cause);
        }
    }
}

/// A running recorder.
pub struct Recorder {
    shared: Arc<Shared>,
    capture: Option<Box<dyn Capture>>,
    /// The device it opened.
    pub device: Device,
}

type Chunk = (Vec<i16>, u32, u16);

impl Recorder {
    /// Opens the first of `candidates` that opens (the chosen device, then the default, then
    /// the others, as `_start` tried them) and starts. `recognize` is `None` for the volume
    /// meter alone. While `paused` is set (mic mute sync) nothing is heard; when it clears,
    /// what was heard before is forgotten (`pauseMicTranscript`, `resumeMicTranscript`).
    /// `Err(StartFailure)` with `failure == Failure::OPEN` when none opened; call
    /// [`StartFailure::report_causes`] after notifying the UI and releasing locks.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        platform: &dyn CapturePlatform,
        source: Source,
        candidates: &[Device],
        settings: Settings,
        recognize: Option<Recognize>,
        energy: bool,
        paused: Option<Arc<AtomicBool>>,
        on_event: Arc<dyn Fn(Event) + Send + Sync>,
    ) -> Result<Recorder, StartFailure> {
        let shared = Arc::new(Shared {
            source,
            diagnostics: settings.diagnostics.clone(),
            stop: AtomicBool::new(false),
            paused: paused.unwrap_or_default(),
            failed: AtomicBool::new(false),
            clips: Mutex::new(ClipQueue::default()),
            ready: Condvar::new(),
            asking: Mutex::new(false),
            answered: Condvar::new(),
            on_event,
            recent: Mutex::new(VecDeque::new()),
        });
        let mut opened = None;
        let mut open_errors = Vec::new();
        for candidate in candidates {
            let (sender, receiver): (SyncSender<Chunk>, Receiver<Chunk>) = sync_channel(256);
            let feeding = Arc::clone(&shared);
            let on_audio = Box::new(move |samples: &[i16], rate: u32, channels: u16, _captured_ago: Option<Duration>| {
                if !feeding.running() {
                    return false;
                }
                match sender.try_send((samples.to_vec(), rate, channels)) {
                    Ok(()) | Err(TrySendError::Full(_)) => true,
                    Err(TrySendError::Disconnected(_)) => false,
                }
            });
            let failing = Arc::clone(&shared);
            let on_error = Box::new(move |error: &CaptureError| {
                if failing.fail(Failure::READ)
                    && let Some(cause) = error.cause()
                {
                    astarot_error_codes::report_cause(Failure::READ.code.as_str(), cause);
                }
            });
            match platform.open(source, &Target::Device(candidate.clone()), OPEN_TIMEOUT, on_audio, on_error) {
                Ok(capture) => {
                    opened = Some((capture, candidate.clone(), receiver));
                    break;
                }
                Err(error) => open_errors.push(error),
            }
        }
        let Some((capture, device, receiver)) = opened else {
            return Err(StartFailure::from_open_errors(&open_errors));
        };
        let listener = Arc::clone(&shared);
        let transcribing = recognize.is_some();
        let listening = settings.clone();
        std::thread::Builder::new()
            .name(format!("{}-listener", source.as_str()))
            .spawn(move || listen(listener, receiver, listening, energy, transcribing))
            .map_err(|_| StartFailure::spawn_failed())?;
        if let Some(recognize) = recognize {
            let transcriber = Arc::clone(&shared);
            std::thread::Builder::new()
                .name(format!("{}-transcription", source.as_str()))
                .spawn(move || {
                    let (source, diagnostics) = (transcriber.source, transcriber.diagnostics.clone());
                    transcribe(transcriber, settings, recognize);
                    // A request that ran past the stop's wait is written when it ends (`endTranscript`).
                    if let Some(diagnostics) = diagnostics {
                        diagnostics.flush(Some(source.as_str()), "stop");
                    }
                })
                .map_err(|_| StartFailure::spawn_failed())?;
        }
        Ok(Recorder { shared, capture: Some(capture), device })
    }

    pub fn running(&self) -> bool {
        self.shared.running()
    }

    /// Stops the capture, then waits up to [`STOP_WAIT`] for an engine request in flight, as
    /// `_stop` joined the transcript thread (decision 15 (1)). Its result is dropped, and no new
    /// request starts. What the transcriber is delivering is not waited for: the owner revokes
    /// it. False when the device could not be confirmed released or the request is still
    /// running ([`Recorder::settled`] tells when it ends).
    pub fn stop(&mut self) -> bool {
        self.stop_within(STOP_WAIT)
    }

    /// [`Recorder::stop`], waiting up to `wait` for the request.
    pub fn stop_within(&mut self, wait: Duration) -> bool {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.ready.notify_all();
        let released = match self.capture.take() {
            Some(mut capture) => capture.stop(),
            None => true,
        };
        let asking = self.shared.asking.lock().unwrap_or_else(|e| e.into_inner());
        let (asking, _) =
            self.shared.answered.wait_timeout_while(asking, wait, |asking| *asking).unwrap_or_else(|e| e.into_inner());
        let settled = !*asking;
        drop(asking);
        if let Some(diagnostics) = &self.shared.diagnostics {
            diagnostics.flush(Some(self.shared.source.as_str()), "stop");
        }
        released && settled
    }

    /// True once no engine request of this recorder is running.
    pub fn settled(&self) -> bool {
        !*self.shared.asking.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How loud the device is (#1622): the rms of the loudest piece of audio heard in the last
    /// half second, on the volume meter's scale; 0 when none came in that time. Mute sync does not
    /// lower it: the device is heard while what it hears is held back.
    pub fn level(&self) -> u32 {
        self.shared.level()
    }
}

/// An engine request in flight, for a stop to wait on; ends when dropped, by return or by panic.
struct Asking<'a>(&'a Shared);

impl<'a> Asking<'a> {
    /// `None` once the recorder is stopping: no request starts then. Checked under the lock a
    /// stop waits with, so a stop either sees this request or this sees the stop.
    fn begin(shared: &'a Shared) -> Option<Asking<'a>> {
        let mut asking = shared.asking.lock().unwrap_or_else(|e| e.into_inner());
        if !shared.running() {
            return None;
        }
        *asking = true;
        Some(Asking(shared))
    }
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        *self.0.asking.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.0.answered.notify_all();
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.ready.notify_all();
        if let Some(capture) = &self.capture {
            capture.request_stop();
        }
    }
}

fn listen(shared: Arc<Shared>, receiver: Receiver<Chunk>, settings: Settings, energy: bool, transcribing: bool) {
    let mut listener: Option<(Box<dyn Segmenter>, u32, usize)> = None;
    let mut was_paused = false;
    while shared.running() {
        let (samples, rate, channels) = match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => chunk,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        shared.heard(pcm::rms(&samples));
        if shared.paused.load(Ordering::SeqCst) {
            if let Some((listener, _, _)) = listener.as_mut() {
                listener.reset();
            }
            was_paused = true;
            continue;
        }
        if std::mem::take(&mut was_paused) {
            // Resumed: what waited is dropped and the utterance starts over.
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            queue.clips.clear();
            queue.reset = true;
        }
        let channels = usize::from(channels.max(1));
        if listener.as_ref().is_none_or(|(_, r, c)| (*r, *c) != (rate, channels)) {
            let limit = settings.record_timeout.min(settings.phrase_timeout);
            let energy = Box::new(EnergyListener::new(rate, channels, settings.threshold, settings.automatic_threshold, limit));
            let created: Box<dyn Segmenter> = match &settings.vad {
                Some(vad) => vad.0.segmenter(rate, channels, crate::vad::MAX_SPEECH_SECONDS, energy),
                None => energy,
            };
            listener = Some((created, rate, channels));
            shared.clips.lock().unwrap_or_else(|e| e.into_inner()).format = Some((rate, channels));
        }
        let (current, _, _) = listener.as_mut().expect("made above");
        let heard = current.feed(&samples);
        if let Some(diagnostics) = &shared.diagnostics {
            noticed(diagnostics, shared.source, &heard.noted);
        }
        if energy {
            for value in heard.energies {
                if !shared.running() {
                    return;
                }
                (shared.on_event)(Event::Energy(value));
            }
        }
        if transcribing && !heard.segments.is_empty() {
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            let mut dropped = Vec::with_capacity(heard.segments.len());
            for segment in heard.segments {
                dropped.push(queue.clips.len() >= AUDIO_QUEUE);
                if queue.clips.len() >= AUDIO_QUEUE {
                    queue.clips.pop_front();
                }
                queue.clips.push_back(Clip { samples: segment.samples, ended: std::time::Instant::now(), cut: segment.cut });
            }
            drop(queue);
            shared.ready.notify_all();
            if let Some(diagnostics) = &shared.diagnostics {
                for dropped in dropped {
                    diagnostics.queue_result(shared.source.as_str(), dropped);
                }
            }
        }
    }
}

fn transcribe(shared: Arc<Shared>, settings: Settings, mut recognize: Recognize) {
    let mut phrases: Option<(Phrases, u32, usize)> = None;
    while shared.running() {
        let mut pending = {
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            if std::mem::take(&mut queue.reset) {
                phrases = None;
            }
            let timeout = phrases.as_ref().and_then(|(p, _, _)| p.wait_timeout());
            if queue.clips.is_empty() && shared.running() {
                queue = match timeout {
                    Some(timeout) => shared.ready.wait_timeout(queue, timeout).unwrap_or_else(|e| e.into_inner()).0,
                    None => shared.ready.wait_timeout(queue, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0,
                };
            }
            if !shared.running() {
                return;
            }
            let Some((rate, channels)) = queue.format else { continue };
            if phrases.as_ref().is_none_or(|(_, r, c)| (*r, *c) != (rate, channels)) {
                let built = Phrases::new(rate, channels, settings.phrase_timeout, settings.max_phrases);
                phrases = Some((if settings.vad.is_some() { built.segmented() } else { built }, rate, channels));
            }
            std::mem::take(&mut queue.clips)
        };
        let (builder, rate, channels) = phrases.as_mut().expect("made above");
        let (rate, channels) = (*rate, *channels);
        let mut asr = |samples: &[i16]| match Asking::begin(&shared) {
            Some(_asking) => recognize(&pcm::to_mono(samples, channels), rate),
            // Stopping: what is left is not asked about, and nothing is delivered.
            None => Ok(None),
        };
        let drained = builder.drain(&mut pending, &mut asr);
        if let Some(diagnostics) = &shared.diagnostics {
            noted(diagnostics, shared.source, settings.vad.is_some(), builder.take_notes());
        }
        // What was not drained goes back in front of anything newer.
        if !pending.is_empty() {
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            while let Some(clip) = pending.pop_back() {
                queue.clips.push_front(clip);
            }
        }
        if let Err(failed) = drained {
            shared.fail(Failure::asr(failed.error));
            return;
        }
        for result in builder.take_results() {
            if !shared.running() {
                return;
            }
            (shared.on_event)(Event::Transcript(result));
        }
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// What the VAD noticed (`audio_vad`'s `speech_start` and `speech_end`).
fn noticed(diagnostics: &Diagnostics, source: Source, noted: &[Noted]) {
    let name = source.as_str();
    for noted in noted {
        match *noted {
            Noted::Start => diagnostics.record(name, Diagnosed::SpeechStart, &[], None, false),
            Noted::End { cut, length, waited } => diagnostics.record(
                name,
                Diagnosed::SpeechEnd,
                &[(Stage::Segment, milliseconds(length)), (Stage::VadWait, milliseconds(waited))],
                Some(format!(
                    "[VAD][{name}] speech_end reason={} duration_ms={:.1} wait_ms={:.1}",
                    cut.reason(),
                    milliseconds(length),
                    milliseconds(waited)
                )),
                false,
            ),
        }
    }
}

/// What the phrase builder did (`_recordQueueWait` and the `[VAD-merge]` choices of
/// `transcribeAudioQueue`).
fn noted(diagnostics: &Diagnostics, source: Source, vad: bool, notes: Vec<Note>) {
    let name = source.as_str();
    for note in notes {
        match note {
            Note::Waited(waited) => diagnostics.record(
                name,
                Diagnosed::AudioChunk,
                &[(Stage::Queue, milliseconds(waited))],
                Some(format!("[ASR-queue][{name}] wait={:.1}ms vad={vad}", milliseconds(waited))),
                false,
            ),
            Note::Merged { merge, cut, gathered, bytes } => {
                let (event, what) = match merge {
                    Merge::Finalize => (Diagnosed::VadFinalize, "finalize"),
                    Merge::SafetyFinalize => (Diagnosed::VadSafetyFinalize, "safety-net finalize"),
                    Merge::Interim => (Diagnosed::VadInterim, "interim-send"),
                    Merge::Accumulate => (Diagnosed::VadAccumulate, "accumulate"),
                };
                diagnostics.record(
                    name,
                    event,
                    &[(Stage::VadBuffer, milliseconds(gathered))],
                    Some(format!(
                        "[VAD-merge][{name}] {what} reason={} accumulated={:.2}s bytes={bytes}",
                        cut.reason(),
                        gathered.as_secs_f64()
                    )),
                    false,
                );
            }
        }
    }
}
