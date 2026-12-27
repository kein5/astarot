//! Conversion sessions (`VcProcess`) with the stand-in worker, on a route in memory whose output,
//! microphone and monitor are astarot-test-fakes' stand-ins: what a session plays, what speech
//! through it sounds like, when it gives up and with which code, and how it ends.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use astarot_audio_routing::graph::Endpoint;
use astarot_audio_routing::monitor::{MonitorFactory, MonitorSpec};
use astarot_audio_routing::router::Output;
use astarot_audio_routing::sync::monotonic_ns;
use astarot_audio_routing::windows_route::{Capture, CaptureCallbacks};
use astarot_audio_routing::{managed_vc, windows_route};
use astarot_test_fakes::capture::{tone, ToneCapture};
use astarot_test_fakes::output::{FaultyOutput, MonitorFault, Played, Recorder};
use astarot_voice_conversion::process::PART;
use astarot_voice_conversion::protocol as p;
use astarot_voice_conversion::{Health, SpeakFailure, VcProcess, VcRoute};
use common::{converted, eventually, worker, Voice};

/// The managed VC input a conversion plays into.
const SINK: &str = "astarot.managed.vc";

fn endpoint(name: &str, media_class: &str) -> Endpoint {
    Endpoint { cookie: 1, serial: 2, name: name.into(), media_class: media_class.into() }
}

/// The clock the blocks are stamped with, started a while ago, as the app's has been.
fn clock_running() {
    monotonic_ns();
    std::thread::sleep(Duration::from_millis(400));
}

/// How the route's microphone behaves.
#[derive(Clone)]
enum Microphone {
    /// A quiet tone at a device's pace; its start fails with the code when there is one.
    Tone(Option<&'static str>),
    /// It starts, then says it failed, as a device that went away does.
    Fails(&'static str),
    /// A tone whose stop takes this long, as a device slow to let go.
    SlowToStop(Duration),
    /// This many 20 ms parts of the tone at once, then nothing, or after this pause one block more
    /// (four parts).
    Burst(usize, Option<Duration>),
}

/// A route in memory with the managed route's rules: the OS gate mutes the output, and one block
/// waits for the worker.
struct Route {
    ready_timeout: Duration,
    microphone: Microphone,
    /// From this bind on, the sink is another one.
    moves_at: Option<usize>,
    binds: AtomicUsize,
    /// How the output fails: `Missing`, it does not open (`vc_output_missing`).
    output: MonitorFault,
    played: Arc<Mutex<Played>>,
    monitors: Arc<Mutex<Vec<Arc<Mutex<Played>>>>>,
}

impl Default for Route {
    fn default() -> Self {
        Self {
            ready_timeout: Duration::from_secs(30),
            microphone: Microphone::Tone(None),
            moves_at: None,
            binds: AtomicUsize::new(0),
            output: MonitorFault::None,
            played: Arc::default(),
            monitors: Arc::default(),
        }
    }
}

impl Route {
    fn played(&self) -> Played {
        self.played.lock().unwrap().clone()
    }

    fn monitored(&self) -> Vec<Played> {
        self.monitors.lock().unwrap().iter().map(|played| played.lock().unwrap().clone()).collect()
    }
}

impl VcRoute for Route {
    fn gates_output(&self) -> bool {
        managed_vc::GATES_OUTPUT
    }
    fn drops_late_blocks(&self) -> bool {
        managed_vc::DROPS_LATE_BLOCKS
    }
    fn ready_timeout(&self) -> Duration {
        self.ready_timeout
    }
    fn input_blocks(&self) -> usize {
        managed_vc::INPUT_BLOCKS
    }
    fn bind(&self, _: &Endpoint, _: bool) -> astarot_audio_routing::Result<Endpoint> {
        let bind = self.binds.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(endpoint(if self.moves_at.is_some_and(|at| bind >= at) { "elsewhere" } else { SINK }, "Audio/Sink"))
    }
    fn output(&self, sink: &Endpoint) -> astarot_audio_routing::Result<Box<dyn Output>> {
        if let MonitorFault::Missing = self.output {
            return Err(astarot_audio_routing::Code::VcOutputMissing.into());
        }
        *self.played.lock().unwrap() = Played { device: sink.name.clone(), rate: p::RATE, channels: 1, ..Played::default() };
        Ok(Box::new(FaultyOutput::new(Box::new(Recorder::new(self.played.clone())), self.output.clone())))
    }
    fn capture(&self, _: &Endpoint, callbacks: CaptureCallbacks) -> Box<dyn Capture> {
        match &self.microphone {
            Microphone::Tone(fails) => Box::new(ToneCapture::new(fails.map(str::to_owned), callbacks)),
            Microphone::Fails(code) => Box::new(Failing { code, callbacks }),
            Microphone::SlowToStop(delay) => Box::new(SlowToStop { capture: ToneCapture::new(None, callbacks), delay: *delay }),
            Microphone::Burst(parts, then) => Box::new(Burst { parts: *parts, then: *then, callbacks: Some(callbacks), later: None }),
        }
    }
    fn monitor_factory(&self) -> MonitorFactory {
        let monitors = self.monitors.clone();
        Arc::new(move |device: &str, rate: u32, channels: u16, _: &[String]| {
            let played = Arc::new(Mutex::new(Played { device: device.into(), rate, channels, ..Played::default() }));
            monitors.lock().unwrap().push(played.clone());
            Ok(Box::new(Recorder::new(played)) as Box<dyn Output>)
        })
    }
}

/// The same route with a device route's rules: the output is gated here, a full queue of blocks
/// loses its oldest, a block older than 240 ms is not sent, and an answer may come a second
/// after its block.
struct DeviceRoute(Route);

impl VcRoute for DeviceRoute {
    fn gates_output(&self) -> bool {
        true
    }
    fn drops_late_blocks(&self) -> bool {
        true
    }
    fn ready_timeout(&self) -> Duration {
        self.0.ready_timeout()
    }
    fn input_blocks(&self) -> usize {
        windows_route::INPUT_BLOCKS
    }
    fn bind(&self, source: &Endpoint, wait: bool) -> astarot_audio_routing::Result<Endpoint> {
        self.0.bind(source, wait)
    }
    fn output(&self, sink: &Endpoint) -> astarot_audio_routing::Result<Box<dyn Output>> {
        self.0.output(sink)
    }
    fn capture(&self, source: &Endpoint, callbacks: CaptureCallbacks) -> Box<dyn Capture> {
        self.0.capture(source, callbacks)
    }
    fn monitor_factory(&self) -> MonitorFactory {
        self.0.monitor_factory()
    }
    fn max_age_ns(&self) -> i64 {
        p::DEVICE_MAX_AGE_NS
    }
}

/// A microphone that starts, then says it failed.
struct Failing {
    code: &'static str,
    callbacks: CaptureCallbacks,
}

impl Capture for Failing {
    fn start(&mut self) -> astarot_audio_routing::Result<()> {
        (self.callbacks.on_error)(self.code);
        Ok(())
    }
    fn request_stop(&self) {}
    fn stop(&mut self) {}
}

struct SlowToStop {
    capture: ToneCapture,
    delay: Duration,
}

impl Capture for SlowToStop {
    fn start(&mut self) -> astarot_audio_routing::Result<()> {
        self.capture.start()
    }
    fn request_stop(&self) {
        self.capture.request_stop();
    }
    fn stop(&mut self) {
        std::thread::sleep(self.delay);
        self.capture.stop();
    }
}

/// A microphone that hands over many parts at once (PipeWire's quanta can), then nothing, or one
/// block more after a pause.
struct Burst {
    parts: usize,
    then: Option<Duration>,
    callbacks: Option<CaptureCallbacks>,
    later: Option<std::thread::JoinHandle<()>>,
}

impl Capture for Burst {
    fn start(&mut self) -> astarot_audio_routing::Result<()> {
        let mut callbacks = self.callbacks.take().expect("one start");
        (callbacks.on_audio)(&tone().repeat(2 * self.parts));
        if let Some(pause) = self.then {
            self.later = Some(std::thread::spawn(move || {
                std::thread::sleep(pause);
                (callbacks.on_audio)(&tone().repeat(2 * 4));
            }));
        }
        Ok(())
    }
    fn request_stop(&self) {}
    fn stop(&mut self) {
        if let Some(later) = self.later.take() {
            let _ = later.join();
        }
    }
}

/// A started session of `voice` on `route`.
fn start(voice: &Voice, block_ms: Option<u32>, route: Arc<dyn VcRoute>, monitor: Option<MonitorSpec>) -> VcProcess {
    let process = VcProcess::rvc(&voice.options(block_ms), &worker(), None, route, monitor).unwrap();
    process.start(endpoint("microphone", "Audio/Source")).unwrap();
    process
}

/// The session's health once it has ended on its own.
fn ended(process: &VcProcess) -> Health {
    eventually("the session's end", || {
        let health = process.health();
        !health.pending && !health.requested
    });
    process.health()
}

/// The code a session that failed on its own ended with.
fn failed_with(voice: &Voice, block_ms: Option<u32>, route: Route) -> (Health, Arc<Route>) {
    let route = Arc::new(route);
    let process = start(voice, block_ms, route.clone(), None);
    let health = ended(&process);
    assert_eq!(health.state, "failed", "{health:?}");
    assert!(process.close(common::TIMEOUT));
    (health, route)
}

#[test]
fn a_session_plays_only_the_workers_answers_to_the_microphone() {
    clock_running();
    let voice = Voice::new("gpu");
    let route = Arc::new(Route::default());
    let process = start(&voice, Some(40), route.clone(), Some(MonitorSpec { device: "headphones".into(), volume: 100 }));
    eventually("three converted blocks", || process.health().converted_blocks >= 3);
    let health = process.health();
    assert_eq!((health.state.as_str(), health.requested, health.active, health.pending, health.conversion_verified), ("converted", true, true, false, true));
    assert_eq!((health.device.as_deref(), health.latency_ms, health.block_ms, health.error), (Some("gpu"), Some(52), Some(40), None));
    assert!(health.round_trip_ms.is_some());
    assert_eq!(voice.asked_block(), "40");
    // The managed route's OS gate mutes it, so every answer is played; never the microphone.
    let played = route.played();
    let block = p::Block::from_ms(40).unwrap().pcm_bytes();
    assert_eq!((played.device.as_str(), played.bytes.len() % block), (SINK, 0));
    let tone = tone();
    let microphone: Vec<u8> = tone.iter().cycle().take(block).copied().collect();
    assert!(played.bytes.chunks(block).all(|answer| answer == converted(&microphone)), "a block that is not the worker's answer was played");
    // The monitor hears the conversion once it is unmuted.
    assert!(route.monitored().is_empty(), "muted until told otherwise");
    process.set_monitor_muted(false);
    eventually("the monitor hears the conversion", || route.monitored().first().is_some_and(|monitor| !monitor.bytes.is_empty()));
    assert_eq!(route.monitored()[0].device, "headphones");
    assert!(process.close(common::TIMEOUT));
    let health = process.health();
    assert_eq!((health.state.as_str(), health.requested, health.active, health.stopping, health.error), ("stopped", false, false, false, None));
    assert!(route.played().closed && route.monitored()[0].closed);
}

#[test]
fn a_session_learns_its_block_from_the_worker_when_the_start_leaves_it() {
    clock_running();
    let voice = Voice::new("cpu");
    let route = Arc::new(Route::default());
    let process = start(&voice, None, route.clone(), None);
    eventually("a converted block", || process.health().converted_blocks >= 1);
    let health = process.health();
    assert_eq!((health.device.as_deref(), health.latency_ms, health.block_ms), (Some("cpu"), Some(1182), Some(80)));
    assert_eq!(voice.asked_block(), "auto");
    assert_eq!(route.played().bytes.len() % p::Block::default().pcm_bytes(), 0);
    assert!(process.close(common::TIMEOUT));
}

#[test]
fn silence_from_the_worker_is_played_as_silence_and_is_no_conversion() {
    clock_running();
    let voice = Voice::new("silence");
    let route = Arc::new(Route::default());
    let process = start(&voice, Some(40), route.clone(), None);
    eventually("an answer played", || !route.played().bytes.is_empty() && process.health().state == "idle");
    let health = process.health();
    assert_eq!((health.state.as_str(), health.converted_blocks, health.conversion_verified), ("idle", 0, false));
    assert!(route.played().bytes.iter().all(|&b| b == 0));
    assert!(process.close(common::TIMEOUT));
}

#[test]
fn a_worker_that_cannot_convert_ends_the_session_before_anything_plays() {
    clock_running();
    for (behaviour, code) in [("fail:vc_gpu_unavailable", "vc_gpu_unavailable"), ("block:120", "vc_ready_invalid"), ("exit", "vc_worker_eof")] {
        let (health, route) = failed_with(&Voice::new(behaviour), Some(40), Route::default());
        assert_eq!(health.error.as_deref(), Some(code), "{behaviour}");
        if behaviour != "exit" {
            assert!(route.played().device.is_empty(), "{behaviour}: the output was opened");
        }
    }
}

#[test]
fn a_worker_that_stops_answering_ends_the_session_once_its_block_is_too_old() {
    // One block, unanswered: the managed route's 160 ms end it, well before the second the
    // worker has for an answer. (With the microphone going on, the next block finds no room to
    // wait first: the overrun of the test below.)
    clock_running();
    let began = Instant::now();
    let (health, _) = failed_with(&Voice::new("stall"), Some(40), Route { microphone: Microphone::Burst(2, None), ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("vc_block_expired"));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_worker_that_never_says_ready_is_given_up_at_the_routes_time() {
    let began = Instant::now();
    let (health, _) = failed_with(&Voice::new("quiet"), Some(40), Route { ready_timeout: Duration::from_millis(300), ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("vc_worker_stalled"));
    assert!(began.elapsed() >= Duration::from_millis(300));
}

#[test]
fn a_stop_while_the_worker_loads_ends_the_session_without_an_error() {
    let voice = Voice::new("quiet");
    let process = start(&voice, Some(40), Arc::new(Route::default()), None);
    // The worker has started and is loading: the session waits for its ready packet.
    eventually("the worker's start", || voice.asked_block() == "40");
    assert!(process.health().pending);
    let began = Instant::now();
    assert!(process.close(common::TIMEOUT));
    assert!(began.elapsed() < Duration::from_secs(5), "the stop waited for the worker");
    let health = process.health();
    assert_eq!((health.state.as_str(), health.error), ("stopped", None));
}

#[test]
fn a_worker_that_cannot_be_run_ends_the_session_with_vc_worker_failed() {
    let voice = Voice::new("gpu");
    let not_a_program = voice.dir.path().join("worker");
    std::fs::write(&not_a_program, b"not a program").unwrap();
    let route: Arc<dyn VcRoute> = Arc::new(Route::default());
    let process = VcProcess::rvc(&voice.options(Some(40)), &not_a_program, None, route, None).unwrap();
    process.start(endpoint("microphone", "Audio/Source")).unwrap();
    assert_eq!(ended(&process).error.as_deref(), Some("vc_worker_failed"));
}

#[test]
fn the_sink_moving_away_ends_the_session() {
    clock_running();
    // Between the worker's start and the output's: the output is never opened.
    let (health, route) = failed_with(&Voice::new("gpu"), Some(40), Route { moves_at: Some(2), ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("vc_sink_changed"));
    assert!(route.played().device.is_empty());
    // While converting.
    let (health, route) = failed_with(&Voice::new("gpu"), Some(40), Route { moves_at: Some(6), ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("vc_sink_changed"));
    assert_eq!(route.played().device, SINK);
}

#[test]
fn an_output_that_fails_ends_the_session_with_its_code() {
    clock_running();
    let (health, _) = failed_with(&Voice::new("gpu"), Some(40), Route { output: MonitorFault::Missing, ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("vc_output_missing"));
    // The output's own code is shown as it is.
    let (health, route) = failed_with(&Voice::new("gpu"), Some(40), Route { output: MonitorFault::Unplugged, ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("output_disconnected"));
    assert!(route.played().bytes.is_empty());
}

#[test]
fn a_microphone_that_fails_ends_the_session_with_the_code_it_is_shown_by() {
    clock_running();
    // One of the capture's fixed codes, as Python showed it.
    let (health, _) = failed_with(&Voice::new("gpu"), Some(40), Route { microphone: Microphone::Tone(Some("asr_capture_start_timeout")), ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("asr_capture_start_timeout"));
    // Anything else a device says is never shown.
    let (health, _) = failed_with(&Voice::new("gpu"), Some(40), Route { microphone: Microphone::Fails("a driver's own words"), ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("vc_capture_failed"));
}

#[test]
fn blocks_handed_over_faster_than_the_worker_takes_them_overrun_the_managed_route() {
    // Two blocks at once: the second has no room to wait.
    clock_running();
    let (health, _) = failed_with(&Voice::new("gpu"), Some(40), Route { microphone: Microphone::Burst(4, None), ..Route::default() });
    assert_eq!(health.error.as_deref(), Some("vc_capture_overrun"));
}

#[test]
fn a_device_route_drops_the_blocks_a_slow_worker_would_answer_late_and_goes_on() {
    // Four blocks of 80 ms at once, to a worker that takes 300 ms for each: the voice stays in
    // time by losing the blocks it could only play late, rather than falling behind. A block in
    // time comes 1.5 s later: by its answer, the four were all taken from the queue.
    clock_running();
    let voice = Voice::new("slow:300");
    let microphone = Microphone::Burst(16, Some(Duration::from_millis(1500)));
    let route = Arc::new(DeviceRoute(Route { microphone, ..Route::default() }));
    let process = start(&voice, Some(80), route.clone(), None);
    eventually("the block in time converted", || process.health().converted_blocks == 2);
    let health = process.health();
    assert_eq!((health.state.as_str(), health.error.as_deref()), ("converted", None));
    // One of the four reached the worker, and the block in time.
    assert_eq!(std::fs::read_to_string(voice.runtime().join("blocks")).unwrap(), "2");
    // The round trip shown is the worker's 300 ms.
    assert!(health.round_trip_ms.is_some_and(|ms| (300..1000).contains(&ms)), "{health:?}");
    // A device route has no OS gate: muted until told otherwise, the answers are played as silence.
    let played = route.0.played();
    assert_eq!(played.bytes.len(), 2 * p::Block::from_ms(80).unwrap().pcm_bytes());
    assert!(played.bytes.iter().all(|&b| b == 0));
    assert!(process.close(common::TIMEOUT));
}

/// Speech of `ms` milliseconds at a level the microphone's tone never reaches, and half a sample.
fn speech(ms: usize) -> Vec<u8> {
    let mut speech: Vec<u8> = 5000i16.to_le_bytes().repeat(48 * ms);
    speech.push(1);
    speech
}

#[test]
fn speech_plays_through_the_conversion_in_place_of_the_microphone() {
    clock_running();
    let voice = Voice::new("gpu");
    let route = Arc::new(Route::default());
    let process = start(&voice, Some(40), route.clone(), None);
    eventually("converting", || process.speaking_available() && process.health().converted_blocks >= 1);
    // 1.2 s at one level, then 40 ms at another and half a sample, in pieces of 80 ms.
    let level = |value: i16, ms: usize| value.to_le_bytes().repeat(48 * ms);
    let said = [level(5000, 1200), level(7000, 40), vec![1]].concat();
    let mut firsts = Vec::new();
    let mut asked = Vec::new();
    let began = Instant::now();
    {
        let mut pieces = said.chunks(7680).map(|piece| {
            asked.push(began.elapsed());
            Ok::<_, String>(piece.to_vec())
        });
        let mut first = |_: i64, rate: u32| {
            firsts.push(rate);
            Ok(())
        };
        process.speak(&mut pieces, &|| Ok(()), &mut first).unwrap();
    }
    let took = began.elapsed();
    assert_eq!(firsts, [p::RATE], "the first audio is told once");
    // At most 0.4 s ahead of what plays: the 14th piece is asked for once 1.04 s of speech had
    // been sent, about 0.56 s in.
    assert!((Duration::from_millis(450)..Duration::from_millis(900)).contains(&asked[13]), "{asked:?}");
    // Back once all of it had time to play, and its quarter of a second after.
    assert!((Duration::from_millis(1240)..Duration::from_millis(2200)).contains(&took), "{took:?}");
    // The worker's answers to the speech were played: a whole block of it, and its last part.
    let block = p::Block::from_ms(40).unwrap().pcm_bytes();
    let answer = converted(&level(5000, 40));
    eventually("the speech is heard", || route.played().bytes.chunks(block).any(|played| played == answer));
    // Its last 40 ms, both of their 20 ms parts.
    let last = converted(&level(7000, 20));
    eventually("the speech's last 40 ms are heard", || route.played().bytes.chunks(PART).filter(|played| *played == last).count() == 2);
    // Whole pieces of 80 ms leave nothing over to send at the end.
    process.speak(&mut std::iter::once(Ok::<_, String>(speech(80)[..7680].to_vec())), &|| Ok(()), &mut |_, _| Ok(())).unwrap();
    assert!(process.close(common::TIMEOUT));
    // Over, it takes no more.
    assert_eq!(process.speak(&mut std::iter::once(Ok::<_, String>(vec![0; 2])), &|| Ok(()), &mut |_, _| Ok(())), Err(SpeakFailure::Unavailable));
}

/// #1563: proxy conversation hears the user's voice through the conversion's capture. The tap
/// hears the microphone as it was captured, also while speech takes its place in what is
/// converted, and nothing once it is taken away or the session has ended.
#[test]
fn the_microphone_tap_hears_the_microphone_and_never_the_speech_in_its_place() {
    clock_running();
    let voice = Voice::new("gpu");
    let route = Arc::new(Route::default());
    let heard = Arc::new(Mutex::new(Vec::<u8>::new()));
    let tap = {
        let heard = heard.clone();
        Arc::new(move |pcm: &[u8]| heard.lock().unwrap().extend_from_slice(pcm)) as astarot_voice_conversion::MicrophoneTap
    };
    let process = VcProcess::rvc(&voice.options(Some(40)), &worker(), None, route.clone(), None).unwrap();
    process.set_microphone_tap(Some(tap.clone()));
    process.start(endpoint("microphone", "Audio/Source")).unwrap();
    eventually("converting", || process.speaking_available());
    eventually("the tap hears the microphone", || heard.lock().unwrap().len() >= 4 * tone().len());
    // Speech goes through the conversion in place of the microphone (ADR-007).
    let before = heard.lock().unwrap().len();
    process.speak(&mut std::iter::once(Ok::<_, String>(speech(300))), &|| Ok(()), &mut |_, _| Ok(())).unwrap();
    let speech_part = converted(&5000i16.to_le_bytes().repeat(PART / 2));
    eventually("the speech is played", || route.played().bytes.chunks(PART).any(|played| played == speech_part));
    // The tap heard the microphone all the while: the capture's pieces of tone, never the speech.
    let during = heard.lock().unwrap()[before..].to_vec();
    assert!(during.len() >= 20 * tone().len(), "the tap stopped hearing while the speech played: {} bytes", during.len());
    assert!(during.chunks(tone().len()).all(|piece| piece == tone()), "the tap heard something other than the microphone");
    // Another tap in its place: the first hears nothing more. The capture calls a tap for one
    // piece at a time, so once the second has heard, a call of the first has ended.
    let other = Arc::new(AtomicUsize::new(0));
    let counts = other.clone();
    process.set_microphone_tap(Some(Arc::new(move |_: &[u8]| {
        counts.fetch_add(1, Ordering::SeqCst);
    })));
    eventually("the other tap hears", || other.load(Ordering::SeqCst) > 0);
    let kept = heard.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(heard.lock().unwrap().len(), kept, "a tap taken away still heard the microphone");
    // No tap, then the first again: it hears again.
    process.set_microphone_tap(None);
    process.set_microphone_tap(Some(tap));
    eventually("the tap hears again", || heard.lock().unwrap().len() > kept);
    // The session ended, it hears nothing: the close returns once the capture has stopped.
    assert!(process.close(common::TIMEOUT));
    let kept = heard.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(heard.lock().unwrap().len(), kept, "the tap heard the microphone after the session ended");
}

#[test]
fn speech_ends_with_the_callers_own_failure_and_is_not_played_on() {
    clock_running();
    let voice = Voice::new("gpu");
    let route = Arc::new(Route::default());
    let process = start(&voice, Some(40), route.clone(), None);
    eventually("converting", || process.speaking_available());
    let caller = |code: &str| Err::<(), SpeakFailure>(SpeakFailure::Caller(code.into()));
    // The speech's stream failed.
    let mut chunks = [Ok(speech(100)), Err("tts_failed".to_owned())].into_iter();
    assert_eq!(process.speak(&mut chunks, &|| Ok(()), &mut |_, _| Ok(())), caller("tts_failed"));
    // The caller was cancelled while the speech played.
    let began = Instant::now();
    let check = || if began.elapsed() > Duration::from_millis(100) { Err("tts_cancelled".to_owned()) } else { Ok(()) };
    assert_eq!(process.speak(&mut std::iter::once(Ok::<_, String>(speech(1000))), &check, &mut |_, _| Ok(())), caller("tts_cancelled"));
    assert!(began.elapsed() < Duration::from_millis(900), "the rest of the speech was waited for");
    // The caller could not take the first audio.
    assert_eq!(process.speak(&mut std::iter::once(Ok::<_, String>(speech(100))), &|| Ok(()), &mut |_, _| Err("tts_output_failed".into())), caller("tts_output_failed"));
    // What was left of the speech is not played: the microphone again.
    let microphone: Vec<u8> = tone().iter().cycle().take(2 * PART).copied().collect();
    let heard = route.played().bytes.len();
    eventually("the microphone again", || route.played().bytes[heard..].chunks(2 * PART).any(|played| played == converted(&microphone)));
    assert!(process.close(common::TIMEOUT));
}

#[test]
fn a_close_gives_up_at_its_time_and_a_later_one_waits_for_the_end() {
    clock_running();
    let voice = Voice::new("gpu");
    let route = Arc::new(Route { microphone: Microphone::SlowToStop(Duration::from_millis(800)), ..Route::default() });
    let process = start(&voice, Some(40), route.clone(), None);
    eventually("converting", || process.health().converted_blocks >= 1);
    let began = Instant::now();
    assert!(!process.close(Duration::from_millis(50)), "the microphone is still letting go");
    assert!(began.elapsed() < Duration::from_millis(700));
    let health = process.health();
    assert!(health.stopping && !health.requested, "{health:?}");
    assert!(!process.cleanup_failed(), "still stopping is not a failed cleanup");
    assert!(process.close(common::TIMEOUT));
    assert!(!process.cleanup_failed());
    assert_eq!(process.health().state, "stopped");
    // Closed, a close only says how it ended.
    assert!(process.close(Duration::ZERO));
}

#[test]
fn a_worker_slow_to_exit_settles_to_stopped_within_the_end_check_limit() {
    clock_running();
    let voice = Voice::new("gpu");
    let route = Arc::new(Route::default());
    let held = Arc::new(AtomicBool::new(true));
    let process = VcProcess::rvc(&voice.options(Some(40)), &worker(), None, route, None)
        .unwrap()
        .with_end_check_for_test(Duration::from_secs(5), Some(held.clone()));
    process.start(endpoint("microphone", "Audio/Source")).unwrap();
    eventually("converting", || process.health().converted_blocks >= 1);

    let began = Instant::now();
    assert!(!process.close(Duration::from_millis(100)), "worker is still tearing down");
    assert!(began.elapsed() < Duration::from_secs(2), "close must stay bounded by caller timeout");
    let health = process.health();
    assert!(health.stopping && !health.requested && health.error.is_none(), "{health:?}");
    assert!(!process.cleanup_failed(), "waiting for late exit is not a cleanup failure");

    held.store(false, Ordering::SeqCst);
    assert!(process.close(common::TIMEOUT), "late exit within limit settles cleanly");
    assert!(!process.cleanup_failed());
    let health = process.health();
    assert_eq!((health.state.as_str(), health.error.as_deref(), health.stopping), ("stopped", None, false));
}

#[test]
fn a_worker_still_alive_past_the_end_check_limit_ends_with_vc_cleanup_failed() {
    clock_running();
    let voice = Voice::new("gpu");
    let route = Arc::new(Route::default());
    let held = Arc::new(AtomicBool::new(true));
    let process = VcProcess::rvc(&voice.options(Some(40)), &worker(), None, route, None)
        .unwrap()
        .with_end_check_for_test(Duration::from_millis(200), Some(held));
    process.start(endpoint("microphone", "Audio/Source")).unwrap();
    eventually("converting", || process.health().converted_blocks >= 1);

    assert!(!process.close(common::TIMEOUT), "still alive at limit fails cleanup");
    assert!(process.cleanup_failed());
    let health = process.health();
    assert_eq!(
        (health.state.as_str(), health.error.as_deref(), health.stopping),
        ("failed", Some("vc_cleanup_failed"), false),
    );
}
