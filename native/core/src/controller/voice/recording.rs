//! Recording a saved phrase's speech into its audio (#1746; decision 2 of the 2026-11-17 plan on
//! #445: what is kept is the voice after the voice conversion).
//!
//! On the user's press on the Saved phrases page, the phrase is made into speech as typed chat
//! would be read aloud (the voice settings in force, the language the user speaks, the words as
//! written: [`astarot_tts::VoiceEventBus::synthesize`]), and is not played. When that speech would
//! go through the voice changer (TTS's conversion on, a voice whose terms allow it), an RVC worker
//! of its own converts it with the live conversion's model and values
//! ([`astarot_voice_conversion::audition::convert_within`]). The result becomes the slot's audio
//! (`source: "recording"`, `controller/saved_phrases.rs`).
//!
//! Nothing reaches an output device, the virtual microphone or VRChat. One recording runs at a
//! time; a stop or the end of the run ends it, and nothing is kept then. Nothing of the words or
//! the audio is logged or returned: the status names the slot only.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use astarot_tts::sync::Event;
use astarot_tts::{AudioFrame, CancelToken, Clip, Code as TtsCode, SpeechError};
use astarot_voice_conversion::PreparedRvc;
use astarot_voice_conversion::protocol::RATE;

use crate::errors::UiErrorCode;

/// A recording ends within this time: the speech of a long phrase, the worker's start and a
/// conversion that plays at real time.
pub(super) const TIMEOUT: Duration = Duration::from_secs(150);
const TIMED_OUT: UiErrorCode = UiErrorCode::SavedPhraseRecordingTimeout;
const FAILED: UiErrorCode = UiErrorCode::SavedPhraseRecordingFailed;

/// What a recording is doing: `speaking` while the speech is made, `converting` while the voice
/// changer converts it, `saving` while it is written.
#[derive(Clone)]
pub(super) struct Stage(Arc<Mutex<&'static str>>);

impl Stage {
    fn new() -> Self {
        Self(Arc::new(Mutex::new("speaking")))
    }

    pub(super) fn set(&self, stage: &'static str) {
        *self.0.lock().unwrap() = stage;
    }

    fn get(&self) -> &'static str {
        *self.0.lock().unwrap()
    }
}

/// A recording's work on its own thread, which keeps what it made.
pub(super) type Job = Box<dyn FnOnce(&CancelToken, &Stage) -> Result<(), String> + Send>;

struct Running {
    run: u64,
    slot: &'static str,
    token: CancelToken,
    stage: Stage,
    finished: Event,
}

#[derive(Default)]
struct State {
    run: u64,
    current: Option<Running>,
    /// The last recording that ended: `(run, slot, outcome, error code)`.
    last: Option<(u64, &'static str, &'static str, Option<String>)>,
    closed: bool,
}

/// The recording in progress and the outcome of the last one.
#[derive(Default)]
pub(super) struct Recorder {
    state: Mutex<State>,
}

impl Recorder {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// `{state, run, slot, stage, last_run, last_slot, outcome, error_code}`: what the UI polls.
    pub fn status(&self) -> Value {
        let state = self.state.lock().unwrap();
        let (last_run, last_slot, outcome, code) =
            state.last.clone().map_or((None, None, None, None), |(run, slot, outcome, code)| (Some(run), Some(slot), Some(outcome), code));
        let (current, run, slot, stage) = match &state.current {
            Some(running) => ("recording", running.run, Some(running.slot), Some(running.stage.get())),
            None => ("idle", state.run, None, None),
        };
        json!({ "state": current, "run": run, "slot": slot, "stage": stage, "last_run": last_run, "last_slot": last_slot, "outcome": outcome, "error_code": code })
    }

    pub fn busy(&self) -> bool {
        self.state.lock().unwrap().current.is_some()
    }

    /// Ends the recording in progress. Never waits.
    pub fn stop(&self) {
        if let Some(running) = &self.state.lock().unwrap().current {
            running.token.cancel();
        }
    }

    /// Ends the recording in progress and refuses new ones; true when it ended within `timeout`.
    pub fn close(&self, timeout: Duration) -> bool {
        let finished = {
            let mut state = self.state.lock().unwrap();
            state.closed = true;
            state.current.as_ref().map(|running| {
                running.token.cancel();
                running.finished.clone()
            })
        };
        finished.is_none_or(|finished| finished.wait(Some(timeout)))
    }

    /// Starts `job` for `slot` on its own thread. Refused while another recording runs
    /// (`saved_phrase_recording_busy`) and after the end of the run. Answers at once.
    pub fn start(self: &Arc<Self>, slot: &'static str, timeout: Duration, job: Job) -> Result<Value, &'static str> {
        let token = CancelToken::new();
        let finished = Event::new();
        let stage = Stage::new();
        let run = {
            let mut state = self.state.lock().unwrap();
            if state.closed {
                return Err(UiErrorCode::SavedPhraseRecordingClosed.as_str());
            }
            if state.current.is_some() {
                return Err(UiErrorCode::SavedPhraseRecordingBusy.as_str());
            }
            state.run += 1;
            state.current = Some(Running { run: state.run, slot, token: token.clone(), stage: stage.clone(), finished: finished.clone() });
            state.run
        };
        let answer = self.status();
        let this = self.clone();
        let spawned = thread::Builder::new().name("astarot-phrase-recording".into()).spawn({
            let token = token.clone();
            move || {
                let timer = Timer::start(token.clone(), timeout);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&token, &stage))).unwrap_or(Err(FAILED.to_string()));
                timer.cancel();
                this.ended(run, slot, &token, result);
                finished.set();
            }
        });
        if spawned.is_err() {
            self.ended(run, slot, &token, Err(FAILED.to_string()));
            return Err(FAILED.as_str());
        }
        Ok(answer)
    }

    fn ended(&self, run: u64, slot: &'static str, token: &CancelToken, result: Result<(), String>) {
        let (outcome, code) = match result {
            Ok(()) => ("completed", None),
            Err(_) if token.is_set() && token.reason().code() == "cancelled" => ("stopped", None),
            Err(_) if token.is_set() && token.reason().code() == TIMED_OUT.as_str() => ("failed", Some(TIMED_OUT.to_string())),
            Err(code) => ("failed", Some(code)),
        };
        let mut state = self.state.lock().unwrap();
        if state.current.as_ref().is_some_and(|running| running.run == run) {
            state.current = None;
        }
        if state.last.as_ref().is_none_or(|(last, ..)| *last < run) {
            state.last = Some((run, slot, outcome, code));
        }
    }
}

/// Cancels the token with `saved_phrase_recording_timeout` after `timeout`.
struct Timer(Event);

impl Timer {
    fn start(token: CancelToken, timeout: Duration) -> Self {
        let stopped = Event::new();
        let flag = stopped.clone();
        let _ = thread::Builder::new().name("astarot-phrase-recording-timeout".into()).spawn(move || {
            if !flag.wait(Some(timeout)) {
                token.cancel_reported(TIMED_OUT.as_str());
            }
        });
        Self(stopped)
    }

    fn cancel(&self) {
        self.0.set();
    }
}

fn speech_code(error: &SpeechError) -> String {
    if error.code().is_empty() { FAILED.to_string() } else { error.code().to_owned() }
}

/// The frames of one speech as one clip, at their own rate and channels: refused when they change
/// format or run past [`astarot_tts::clip::MAX_DURATION`].
pub(super) fn collect(frames: astarot_tts::playback::Frames, token: &CancelToken) -> Result<Clip, String> {
    let mut pcm = Vec::new();
    let mut format: Option<(u32, u16)> = None;
    for frame in frames {
        let frame = frame.map_err(|error| speech_code(&error))?;
        token.check().map_err(|error| speech_code(&error))?;
        let current = (frame.sample_rate(), frame.channels());
        if *format.get_or_insert(current) != current {
            return Err(TtsCode::FormatChanged.as_str().into());
        }
        pcm.extend_from_slice(frame.pcm());
        let limit = astarot_tts::clip::MAX_DURATION.as_secs() as usize * current.0 as usize * 2 * current.1 as usize;
        if pcm.len() > limit {
            return Err(astarot_tts::ClipError::TooLong.code().into());
        }
    }
    let (rate, channels) = format.ok_or(astarot_tts::ClipError::Empty.code())?;
    Clip::new(pcm, rate, channels).map_err(|error| error.code().to_owned())
}

/// Why a conversion ended: the recording's own code, the speech's, or the voice changer's for its
/// worker ([`astarot_voice_conversion::Error::code`]).
struct Failed(String);

impl From<astarot_voice_conversion::Error> for Failed {
    fn from(error: astarot_voice_conversion::Error) -> Self {
        Self(error.code().to_owned())
    }
}

/// `speech` converted by the worker `prepared` describes: 48 kHz mono, from the voice on (the
/// worker's own delay before it is dropped, as the near-silence before speech is).
pub(super) fn convert(prepared: &PreparedRvc, speech: &Clip, token: &CancelToken) -> Result<Clip, String> {
    let frames: astarot_tts::playback::Frames = speech.frames_iter();
    let sample: Vec<u8> = astarot_tts::converted::to_conversion_rate(frames)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| speech_code(&error))?
        .concat();
    let mut converted = Vec::new();
    let check = || token.check().map_err(|error| Failed(speech_code(&error)));
    let mut sample = Some(sample);
    let mut make = || Ok(sample.take().unwrap_or_default());
    let mut write = |pcm: &[u8], _state: &'static str| {
        converted.extend_from_slice(pcm);
        Ok(())
    };
    astarot_voice_conversion::audition::convert_within(prepared, astarot_voice_conversion::audition::MAX_SPEECH_BYTES, &mut make, &mut write, &check)
        .and_then(|()| check())
        .map_err(|Failed(code)| code)?;
    let frame = AudioFrame::mono(converted, RATE).map_err(|_| FAILED.to_string())?;
    let voiced = astarot_tts::onset::skip_leading_silence(Box::new(std::iter::once(Ok(frame))));
    collect(voiced, token)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(parts: Vec<AudioFrame>) -> astarot_tts::playback::Frames {
        Box::new(parts.into_iter().map(Ok))
    }

    #[test]
    fn a_speech_is_one_clip_in_its_own_format_and_no_longer_than_a_phrase_may_be() {
        let token = CancelToken::new();
        let clip = collect(frames(vec![AudioFrame::mono(vec![1, 0], 24000).unwrap(), AudioFrame::mono(vec![2, 0], 24000).unwrap()]), &token).unwrap();
        assert_eq!((clip.pcm(), clip.sample_rate(), clip.channels()), (&[1u8, 0, 2, 0][..], 24000, 1));
        let changed = collect(frames(vec![AudioFrame::mono(vec![1, 0], 24000).unwrap(), AudioFrame::mono(vec![1, 0], 48000).unwrap()]), &token);
        assert_eq!(changed.unwrap_err(), "format_changed");
        assert_eq!(collect(frames(vec![]), &token).unwrap_err(), "saved_phrase_audio_empty");
        let long = vec![0u8; 8000 * 2 * 31];
        assert_eq!(collect(frames(vec![AudioFrame::mono(long, 8000).unwrap()]), &token).unwrap_err(), "saved_phrase_audio_too_long");
        token.cancel();
        assert_eq!(collect(frames(vec![AudioFrame::mono(vec![1, 0], 24000).unwrap()]), &token).unwrap_err(), "cancelled");
    }

    #[test]
    fn one_recording_runs_at_a_time_and_a_stop_keeps_nothing() {
        let recorder = Recorder::new();
        let (go, gone) = (Event::new(), Event::new());
        let waiting = go.clone();
        let started = recorder
            .start("saved_phrase_2", Duration::from_secs(5), Box::new(move |token, stage| {
                stage.set("converting");
                waiting.wait(Some(Duration::from_secs(5)));
                token.check().map_err(|error| speech_code(&error))
            }))
            .unwrap();
        assert_eq!((started["state"].clone(), started["slot"].clone()), (json!("recording"), json!("saved_phrase_2")));
        assert_eq!(recorder.start("saved_phrase_3", Duration::from_secs(5), Box::new(|_, _| Ok(()))).unwrap_err(), "saved_phrase_recording_busy");
        assert!(recorder.busy());
        recorder.stop();
        go.set();
        let done = gone.clone();
        let polled = std::thread::spawn({
            let recorder = recorder.clone();
            move || {
                while recorder.busy() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                done.set();
            }
        });
        assert!(gone.wait(Some(Duration::from_secs(5))));
        polled.join().unwrap();
        let status = recorder.status();
        assert_eq!((status["outcome"].clone(), status["last_slot"].clone(), status["error_code"].clone()), (json!("stopped"), json!("saved_phrase_2"), Value::Null));
        // A failure says its code; a recording that runs too long says so.
        recorder.start("saved_phrase_1", Duration::from_secs(5), Box::new(|_, _| Err("tts_engine_voice_unset".into()))).unwrap();
        while recorder.busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(recorder.status()["error_code"], "tts_engine_voice_unset");
        recorder.start("saved_phrase_1", Duration::from_millis(20), Box::new(|token, _| {
            token.wait(Duration::from_secs(5));
            token.check().map_err(|error| speech_code(&error))
        })).unwrap();
        while recorder.busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(recorder.status()["error_code"], TIMED_OUT.as_str());
        assert!(recorder.close(Duration::from_secs(1)));
        assert_eq!(recorder.start("saved_phrase_1", Duration::from_secs(5), Box::new(|_, _| Ok(()))).unwrap_err(), "saved_phrase_recording_closed");
    }
}
