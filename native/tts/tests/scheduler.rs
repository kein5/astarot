//! The speech worker's queueing, interruption and expiry. Ported from the Python backend's
//! tests/voice/test_scheduler.py, test_spoken_scheduler.py, test_tts_toggle.py,
//! test_tts_model_options.py and test_speech_through_conversion.py (v0.5.2).

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use common::*;
use astarot_tts::clock::monotonic_ns;
use astarot_tts::converted::ConvertedRouter;
use astarot_tts::playback::{FirstAudio, Frames, Monitor, OutputSink, SpeechRouter};
use astarot_tts::scheduler::{BusOptions, ProviderFactory, SpeechStart, Synthesizer};
use astarot_tts::settings::{EngineVoice, Platform, SpeechRequest, VoiceSettings, VoicevoxAsk};
use astarot_tts::sync::Event;
use astarot_tts::{AudioFrame, CancelToken, Source, SpeechError, SpeechMessageEvent, SynthesisOptions, TtsError, VoiceEventBus};

type Speak = Arc<dyn Fn(&str, &CancelToken, &SynthesisOptions) -> Result<Frames, TtsError> + Send + Sync>;

struct FnSynth(Speak);

impl Synthesizer for FnSynth {
    fn synthesize_stream(&self, request: &SpeechRequest, token: &CancelToken, options: &SynthesisOptions) -> Result<Frames, TtsError> {
        (self.0)(&request.text, token, options)
    }
}

fn provider(speak: impl Fn(&str, &CancelToken, &SynthesisOptions) -> Result<Frames, TtsError> + Send + Sync + 'static) -> ProviderFactory {
    let speak: Speak = Arc::new(speak);
    Arc::new(move |_url: &str| -> Result<Box<dyn Synthesizer>, TtsError> { Ok(Box::new(FnSynth(speak.clone()))) })
}

fn frames(pcm: Vec<u8>) -> Frames {
    Box::new(std::iter::once(Ok(AudioFrame::mono(pcm, 48000).unwrap())))
}

/// Waits on the token, then yields one sample unless cancelled.
fn blocking(entered: Event) -> ProviderFactory {
    provider(move |_, token, _| {
        entered.set();
        token.wait(Duration::from_secs(2));
        token.check()?;
        Ok(frames(vec![1, 0]))
    })
}

fn original() -> VoiceSettings {
    VoiceSettings { mode: "original".into(), output_device: "cable".into(), ..external() }
}

fn speech_settings() -> VoiceSettings {
    VoiceSettings { mic_mode: "translated".into(), direct_policy: "mix".into(), output_device: "cable".into(), ..external() }
}

fn bus(settings: VoiceSettings, sink: &Sink, configure: impl FnOnce(&mut BusOptions)) -> VoiceEventBus {
    let mut options = BusOptions::new(router(sink).0);
    configure(&mut options);
    VoiceEventBus::new(settings, options)
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn close(bus: &VoiceEventBus) {
    assert!(bus.close(Duration::from_secs(3)));
}

#[test]
fn fake_http_to_explicit_output_once() {
    let server = PcmServer::start(ServerOptions { rate: Some("24000".into()), ..Default::default() });
    let sink = Sink::default();
    let (router, opens) = router(&sink);
    let settings = VoiceSettings { output_device: "virtual-cable".into(), japanese_url: server.url.clone(), ..original() };
    let bus = VoiceEventBus::new(settings, BusOptions::new(router));
    assert!(bus.publish(chat("one"), None, None));
    assert!(!bus.publish(chat("one"), None, None));
    until2(|| bus.status().completed == 1);
    assert_eq!(server.posts().len(), 1);
    assert_eq!(*opens.lock().unwrap(), vec![("virtual-cable".to_string(), 24000, 1)]);
    assert_eq!(sink.bytes(), [1, 0, 2, 0]);
    assert_eq!(*sink.closed.lock().unwrap(), vec![true]);
    let status = bus.status();
    assert!(status.last_first_write_ms.is_some());
    assert_eq!((status.duplicates, status.sample_rate), (1, Some(24000)));
    close(&bus);
}

#[test]
fn off_partial_and_remote_never_open_outputs() {
    let sink = Sink::default();
    let off = bus(VoiceSettings::default(), &sink, |_| {});
    assert!(!off.publish(chat("one"), None, None));
    assert!(!off.worker_started());
    off.configure(original());
    for source in ["mic", "speaker", "ocr"] {
        assert!(!off.publish(SpeechMessageEvent { source: Source::parse(source), ..chat(source) }, None, None));
    }
    assert!(!off.publish(SpeechMessageEvent { is_final: false, ..chat("partial") }, None, None));
    assert!(!off.publish(SpeechMessageEvent { original_text: " ".into(), ..chat("blank") }, None, None));
    assert!(!off.publish(SpeechMessageEvent { event_id: String::new(), ..chat("") }, None, None));
    assert!(!off.worker_started());
    close(&off);
}

#[test]
fn bounded_queue_cancel_and_old_generation() {
    let entered = Event::new();
    let bus = bus(original(), &Sink::default(), |o| o.provider_factory = blocking(entered.clone()));
    let old = bus.generation();
    assert!(bus.publish(chat("active"), None, None));
    assert!(entered.wait(Some(Duration::from_secs(1))));
    for i in 0..20 {
        bus.publish(chat(&i.to_string()), None, None);
    }
    let status = bus.status();
    assert_eq!((status.queued, status.dropped, status.expired), (4, 16, 0));
    bus.cancel();
    assert!(!bus.publish(chat("stale"), Some(old), None));
    until2(|| !bus.status().active);
    assert_eq!((bus.status().queued, bus.status().cancelled), (0, 1));
    close(&bus);
}

#[test]
fn expired_jobs_do_not_speak() {
    let sink = Sink::default();
    let bus = bus(original(), &sink, |o| o.provider_factory = provider(|_, _, _| Ok(frames(vec![1, 0]))));
    assert!(bus.publish(SpeechMessageEvent { timestamp_ns: monotonic_ns() - 6_000_000_000, ..chat("old") }, None, None));
    until2(|| bus.status().dropped == 1);
    assert_eq!((bus.status().completed, bus.status().expired), (0, 1));
    assert!(sink.data.lock().unwrap().is_empty());
    close(&bus);
}

#[test]
fn stopping_speech_is_not_reported_as_expired() {
    let entered = Event::new();
    let bus = bus(original(), &Sink::default(), |o| o.provider_factory = blocking(entered.clone()));
    bus.publish(chat("active"), None, None);
    assert!(entered.wait(Some(Duration::from_secs(1))));
    bus.publish(chat("waiting"), None, None);
    bus.cancel();
    until2(|| !bus.status().active);
    assert_eq!((bus.status().dropped, bus.status().expired), (1, 0));
    close(&bus);
}

#[test]
fn errors_are_private_and_worker_recovers() {
    let sink = Sink::default();
    let attempts = Arc::new(Mutex::new(0));
    let reports: Arc<Mutex<Vec<String>>> = Arc::default();
    let (counter, record) = (attempts.clone(), reports.clone());
    let bus = bus(original(), &sink, |o| {
        o.provider_factory = provider(move |_, _, _| {
            let mut count = counter.lock().unwrap();
            *count += 1;
            if *count == 1 {
                // Python: RuntimeError("secret spoken text / path / token").
                return Err(TtsError::Output);
            }
            Ok(frames(vec![1, 0]))
        });
        o.on_failure = Some(Arc::new(move |code: &str| record.lock().unwrap().push(code.to_owned())));
    });
    bus.publish(chat("first"), None, None);
    until2(|| bus.status().errors == 1);
    assert_eq!(bus.status().last_error.as_deref(), Some("audio_output_error"));
    assert_eq!(bus.status().last_error_detail, None, "only a transport_error has a detail");
    assert_eq!(*reports.lock().unwrap(), vec!["audio_output_error"]);
    bus.publish(chat("second"), None, None);
    until2(|| bus.status().completed == 1);
    assert_eq!(bus.status().last_error, None);
    close(&bus);
}

#[test]
fn a_transport_error_keeps_how_it_failed_beside_its_code() {
    // #861: the status tells a stopped, broken or malformed answer of the speech server apart,
    // with a fixed word, and forgets it with the next speech that completes.
    let sink = Sink::default();
    let attempts = Arc::new(Mutex::new(0));
    let reports: Arc<Mutex<Vec<String>>> = Arc::default();
    let (counter, record) = (attempts.clone(), reports.clone());
    let bus = bus(original(), &sink, |o| {
        o.provider_factory = provider(move |_, _, _| {
            let mut count = counter.lock().unwrap();
            *count += 1;
            if *count == 1 {
                return Err(TtsError::Speech(SpeechError::transport("ended_early")));
            }
            Ok(frames(vec![1, 0]))
        });
        o.on_failure = Some(Arc::new(move |code: &str| record.lock().unwrap().push(code.to_owned())));
    });
    bus.publish(chat("first"), None, None);
    until2(|| bus.status().errors == 1);
    let status = bus.status();
    assert_eq!((status.last_error.as_deref(), status.last_error_detail.as_deref()), (Some("transport_error"), Some("ended_early")));
    assert_eq!(*reports.lock().unwrap(), vec!["transport_error"], "the failure report keeps the code alone");
    bus.publish(chat("second"), None, None);
    until2(|| bus.status().completed == 1);
    let status = bus.status();
    assert_eq!((status.last_error, status.last_error_detail), (None, None));
    close(&bus);
}

#[test]
fn an_unexpected_provider_failure_is_private_and_the_worker_recovers() {
    // The other half of Python's `test_errors_are_private_and_worker_recovers`: an arbitrary
    // exception with secret text. Its Rust counterpart is a panic in the provider; neither
    // the message nor the panic reaches the status or the failure report.
    let sink = Sink::default();
    let attempts = Arc::new(Mutex::new(0));
    let reports: Arc<Mutex<Vec<String>>> = Arc::default();
    let (counter, record) = (attempts.clone(), reports.clone());
    let bus = bus(original(), &sink, |o| {
        o.provider_factory = provider(move |_, _, _| {
            let mut count = counter.lock().unwrap();
            *count += 1;
            if *count == 1 {
                drop(count);
                panic!("secret spoken text / path / token");
            }
            Ok(frames(vec![1, 0]))
        });
        o.on_failure = Some(Arc::new(move |code: &str| record.lock().unwrap().push(code.to_owned())));
    });
    bus.publish(chat("first"), None, None);
    until2(|| bus.status().errors == 1);
    let status = bus.status();
    assert_eq!(status.last_error.as_deref(), Some("audio_output_error"));
    assert!(!serde_json::to_string(&status).unwrap().contains("secret"));
    assert_eq!(*reports.lock().unwrap(), vec!["audio_output_error"]);
    bus.publish(chat("second"), None, None);
    until2(|| bus.status().completed == 1);
    assert_eq!(bus.status().last_error, None);
    assert_eq!(sink.bytes(), vec![1, 0]);
    close(&bus);
}

#[test]
fn settings_errors_never_show_their_message() {
    // English without a multilingual server: a settings error, shown only by class.
    let bus = bus(original(), &Sink::default(), |_| {});
    bus.publish(SpeechMessageEvent { source_language: Some("English".into()), ..chat("en") }, None, None);
    until2(|| bus.status().errors == 1);
    assert_eq!(bus.status().last_error.as_deref(), Some("language_or_text_unavailable"));
    close(&bus);
}

#[test]
fn speechcpp_has_its_own_whole_request_deadline() {
    let release = Event::new();
    let gate = release.clone();
    let server = PcmServer::start(ServerOptions {
        before_chunk: Some(Arc::new(move |_| { gate.wait(Some(Duration::from_secs(1))); })),
        ..Default::default()
    });
    let settings = VoiceSettings { japanese_url: server.url.clone(), ..original() };
    let bus = bus(settings, &Sink::default(), |o| o.speechcpp_timeout = Some(ms(50)));
    bus.publish(chat("one"), None, None);
    until2(|| bus.status().errors == 1);
    assert_eq!(bus.status().last_error.as_deref(), Some("request_timeout"));
    release.set();
    close(&bus);
}

#[test]
fn whole_request_deadline() {
    let release = Event::new();
    let gate = release.clone();
    let server = PcmServer::start(ServerOptions {
        before_chunk: Some(Arc::new(move |_| {
            gate.wait(Some(Duration::from_secs(1)));
        })),
        ..Default::default()
    });
    let settings = VoiceSettings { japanese_url: server.url.clone(), ..original() };
    let bus = bus(settings, &Sink::default(), |o| o.request_timeout = ms(50));
    bus.publish(chat("one"), None, None);
    until2(|| bus.status().errors == 1);
    assert_eq!(bus.status().last_error.as_deref(), Some("request_timeout"));
    release.set();
    close(&bus);
}

#[test]
fn real_timeout_still_cancels_its_own_utterance() {
    let tokens: Arc<Mutex<Vec<CancelToken>>> = Arc::default();
    let record = tokens.clone();
    let sink = Sink::default();
    let bus = bus(original(), &sink, |o| {
        o.request_timeout = ms(50);
        o.provider_factory = provider(move |_, token, _| {
            record.lock().unwrap().push(token.clone());
            token.wait(Duration::from_secs(2));
            token.check()?;
            Ok(frames(vec![1, 0]))
        });
    });
    assert!(bus.publish(chat("one"), None, None));
    until2(|| bus.status().errors == 1);
    assert_eq!(tokens.lock().unwrap()[0].reason().code(), "request_timeout");
    assert_eq!(bus.status().last_error.as_deref(), Some("request_timeout"));
    assert!(sink.data.lock().unwrap().is_empty());
    close(&bus);
}

#[test]
fn a_finished_utterances_timer_cannot_cancel_the_next() {
    let tokens: Arc<Mutex<Vec<CancelToken>>> = Arc::default();
    let (entered, release) = (Event::new(), Event::new());
    let (record, hook_entered, hook_release) = (tokens.clone(), entered.clone(), release.clone());
    let sink = Sink::default();
    let bus = bus(original(), &sink, |o| {
        o.request_timeout = ms(150);
        o.provider_factory = provider(move |_, token, _| {
            let count = {
                let mut tokens = record.lock().unwrap();
                tokens.push(token.clone());
                tokens.len()
            };
            if count == 2 {
                hook_entered.set();
                hook_release.wait(Some(Duration::from_secs(5)));
            }
            token.check()?;
            Ok(frames(vec![1, 0]))
        });
    });
    assert!(bus.publish(chat("first"), None, None));
    until2(|| bus.status().completed == 1);
    // The first timer's deadline passes while the second utterance is held, well before the
    // second's own: a first timer left running would set the first token, or the second's.
    thread::sleep(ms(120));
    assert!(bus.publish(chat("second"), None, None));
    assert!(entered.wait(Some(Duration::from_secs(1))));
    thread::sleep(ms(60));
    let tokens_now = tokens.lock().unwrap().clone();
    assert!(!tokens_now[0].is_set() && !tokens_now[1].is_set());
    release.set();
    until2(|| bus.status().completed == 2);
    assert_eq!(bus.status().errors, 0);
    close(&bus);
}

fn mic_event(id: &str, text: &str) -> SpeechMessageEvent {
    SpeechMessageEvent { translated_text: Some(text.into()), ..mic(id) }
}

#[test]
fn final_mic_translation_is_spoken_once_and_remote_partial_missing_are_rejected() {
    let server = PcmServer::start(ServerOptions::default());
    let sink = Sink::default();
    let bus = bus(VoiceSettings { multilingual_url: server.url.clone(), ..speech_settings() }, &sink, |_| {});
    for rejected in [
        SpeechMessageEvent { is_final: false, ..mic("a") },
        SpeechMessageEvent { translated_text: None, ..mic("a") },
        SpeechMessageEvent { translated_text: Some(" ".into()), ..mic("a") },
        SpeechMessageEvent { source: Source::parse("speaker"), ..chat("x") },
        SpeechMessageEvent { source: Source::parse("ocr"), ..chat("x") },
        SpeechMessageEvent { source: Source::parse("remote"), ..chat("x") },
    ] {
        assert!(!bus.publish(rejected, None, None));
    }
    assert!(bus.publish(mic("session:utterance"), None, None));
    assert!(!bus.publish(SpeechMessageEvent { revision: 2, ..mic("session:utterance") }, None, None));
    until2(|| bus.status().completed == 1);
    assert_eq!(server.posts(), vec![("/v1/audio/speech".to_string(), serde_json::json!({"input": "Hello", "voice": "ryan", "language": "en", "response_format": "pcm"}))]);
    assert_eq!(sink.bytes(), [1, 0, 2, 0]);
    close(&bus);
}

#[test]
fn mic_stop_interrupts_http_and_rejects_old_generation_but_preserves_chat() {
    let (entered, release) = (Event::new(), Event::new());
    let (hook_entered, hook_release) = (entered.clone(), release.clone());
    let server = PcmServer::start(ServerOptions {
        before_chunk: Some(Arc::new(move |_| {
            if !hook_entered.is_set() {
                hook_entered.set();
                hook_release.wait(Some(Duration::from_secs(2)));
            }
        })),
        ..Default::default()
    });
    let sink = Sink::default();
    let settings = VoiceSettings { mode: "original".into(), multilingual_url: server.url.clone(), japanese_url: server.url.clone(), ..speech_settings() };
    let bus = bus(settings, &sink, |_| {});
    // A Japanese translation, so both requests legitimately share one server.
    let spoken = SpeechMessageEvent { target_language: Some("ja".into()), ..mic_event("session:utterance", "訳文") };
    let generation = bus.source_generation(&Source::Mic);
    assert!(bus.publish(spoken, None, Some(generation)));
    assert!(entered.wait(Some(Duration::from_secs(1))));
    assert!(bus.publish(chat("chat"), None, None));
    bus.cancel_source(&Source::Mic);
    assert!(!bus.publish(mic("late"), None, Some(generation)));
    until2(|| bus.status().completed == 1);
    let inputs: Vec<String> = server.posts().iter().map(|(_, body)| body["input"].as_str().unwrap().to_owned()).collect();
    assert_eq!(inputs, ["訳文", "こんにちは"]);
    assert_eq!(sink.bytes(), [1, 0, 2, 0]);
    assert_eq!(bus.status().cancelled, 1);
    release.set();
    close(&bus);
}

#[test]
fn mic_with_invalid_or_old_receipt_time_never_opens_output() {
    let sink = Sink::default();
    let bus = bus(VoiceSettings { multilingual_url: "http://127.0.0.1:8081".into(), ..speech_settings() }, &sink, |_| {});
    for stamp in [0, monotonic_ns() + 10_000_000_000] {
        assert!(!bus.publish(SpeechMessageEvent { timestamp_ns: stamp, ..mic(&stamp.to_string()) }, None, None));
    }
    bus.publish(SpeechMessageEvent { timestamp_ns: monotonic_ns() - 6_000_000_000, ..mic("old") }, None, None);
    until2(|| bus.status().dropped == 3);
    assert_eq!(bus.status().completed, 0);
    assert!(sink.data.lock().unwrap().is_empty());
    close(&bus);
}

#[test]
fn queued_chat_precedes_mic_and_overflow_evicts_oldest_mic() {
    for overflow in [false, true] {
        let (entered, release) = (Event::new(), Event::new());
        let spoken: Arc<Mutex<Vec<String>>> = Arc::default();
        let (record, hook_entered, hook_release) = (spoken.clone(), entered.clone(), release.clone());
        let settings = VoiceSettings { mode: "original".into(), multilingual_url: "http://localhost:8081".into(), ..speech_settings() };
        let bus = bus(settings, &Sink::default(), |o| {
            o.capacity = 2;
            o.provider_factory = provider(move |text, token, _| {
                record.lock().unwrap().push(text.to_owned());
                if text == "active" {
                    hook_entered.set();
                    assert!(hook_release.wait(Some(Duration::from_secs(2))));
                }
                token.check()?;
                Ok(frames(vec![1, 0]))
            });
        });
        assert!(bus.publish(mic_event("active", "active"), None, None));
        assert!(entered.wait(Some(Duration::from_secs(1))));
        assert!(bus.publish(mic_event("old", "old"), None, None));
        assert!(bus.publish(SpeechMessageEvent { source_language: Some("ja".into()), ..SpeechMessageEvent::new("chat", Source::Chat, "chat") }, None, None));
        if overflow {
            assert!(bus.publish(mic_event("new", "new"), None, None));
        }
        release.set();
        until2(|| bus.status().completed == 3);
        assert_eq!(*spoken.lock().unwrap(), ["active", "chat", if overflow { "new" } else { "old" }]);
        assert_eq!(bus.status().dropped, overflow as u64);
        close(&bus);
    }
}

#[test]
fn mic_cannot_evict_queued_chat_or_cancel_active_chat() {
    let (entered, release) = (Event::new(), Event::new());
    let spoken: Arc<Mutex<Vec<String>>> = Arc::default();
    let (record, hook_entered, hook_release) = (spoken.clone(), entered.clone(), release.clone());
    let settings = VoiceSettings { mode: "original".into(), multilingual_url: "http://localhost:8081".into(), ..speech_settings() };
    let bus = bus(settings, &Sink::default(), |o| {
        o.capacity = 2;
        o.provider_factory = provider(move |text, token, _| {
            if record.lock().unwrap().is_empty() {
                hook_entered.set();
                assert!(hook_release.wait(Some(Duration::from_secs(2))));
            }
            token.check()?;
            record.lock().unwrap().push(text.to_owned());
            Ok(frames(vec![1, 0]))
        });
    });
    for identity in ["active", "chat1", "chat2"] {
        assert!(bus.publish(SpeechMessageEvent { source_language: Some("ja".into()), ..SpeechMessageEvent::new(identity, Source::Chat, identity) }, None, None));
        assert!(entered.wait(Some(Duration::from_secs(1))));
    }
    assert!(!bus.publish(mic("session:utterance"), None, None));
    bus.cancel_source(&Source::Mic);
    release.set();
    until2(|| bus.status().completed == 3);
    assert_eq!(*spoken.lock().unwrap(), ["active", "chat1", "chat2"]);
    assert_eq!((bus.status().cancelled, bus.status().dropped), (0, 1));
    close(&bus);
}

#[test]
fn start_deadline_includes_inference_and_output_open() {
    for delay in ["headers", "pcm", "output"] {
        let (entered, release) = (Event::new(), Event::new());
        let stall: Arc<dyn Fn() + Send + Sync> = {
            let (entered, release) = (entered.clone(), release.clone());
            // The stall outlasts the wait below, so expiry happens while the
            // server (or the device) is still blocked; teardown releases it.
            Arc::new(move || {
                entered.set();
                release.wait(Some(Duration::from_secs(10)));
            })
        };
        let server = match delay {
            "headers" => PcmServer::start(ServerOptions { before_headers: Some(stall.clone()), ..Default::default() }),
            "pcm" => {
                let stall = stall.clone();
                PcmServer::start(ServerOptions { before_chunk: Some(Arc::new(move |_| stall())), ..Default::default() })
            }
            _ => PcmServer::start(ServerOptions::default()),
        };
        let sink = Sink::default();
        let output_stall = (delay == "output").then(|| stall.clone());
        let output_sink = sink.clone();
        let factory = move |_: &str, _: u32, _: u16| -> Result<Box<dyn OutputSink>, TtsError> {
            if let Some(stall) = &output_stall {
                stall();
            }
            Ok(Box::new(output_sink.clone()))
        };
        let mut options = BusOptions::new(Arc::new(astarot_tts::playback::AudioRouter::new(Arc::new(factory))));
        options.max_age = ms(150);
        let bus = VoiceEventBus::new(VoiceSettings { multilingual_url: server.url.clone(), ..speech_settings() }, options);
        assert!(bus.publish(mic("session:utterance"), None, None));
        assert!(entered.wait(Some(Duration::from_secs(1))));
        if delay == "output" {
            thread::sleep(ms(200));
            release.set();
        }
        until(|| bus.status().errors == 1, Duration::from_secs(3));
        assert_eq!(bus.status().last_error.as_deref(), Some("speech_expired"), "{delay}");
        assert!(sink.data.lock().unwrap().is_empty());
        release.set();
        close(&bus);
    }
}

/// The start deadline of the two tests below. The first chunk must reach the bus before it (and,
/// when it is sound, the output): connecting and opening the output can take more than Python's
/// 150 ms on a loaded machine, and the deadline would then expire before the order these tests
/// check.
const START_DEADLINE: Duration = Duration::from_secs(1);

#[test]
fn start_deadline_never_truncates_started_speech() {
    // Samples loud enough to be sound: near-silence before the voice is not written (#556).
    let server = PcmServer::start(ServerOptions {
        chunks: vec![vec![0, 16], vec![0, 32]],
        before_chunk: Some(Arc::new(|i| {
            if i == 1 {
                // Past the deadline: audible speech has started, so it is not cut.
                thread::sleep(START_DEADLINE + ms(250));
            }
        })),
        ..Default::default()
    });
    let sink = Sink::default();
    let bus = bus(VoiceSettings { multilingual_url: server.url.clone(), ..speech_settings() }, &sink, |o| o.max_age = START_DEADLINE);
    assert!(bus.publish(mic("session:utterance"), None, None));
    until(|| bus.status().completed == 1, Duration::from_secs(5));
    assert_eq!(sink.bytes(), [0, 16, 0, 32]);
    assert_eq!(bus.status().errors, 0);
    close(&bus);
}

#[test]
fn silent_pcm_does_not_disable_start_deadline() {
    let release = Event::new();
    let gate = release.clone();
    let server = PcmServer::start(ServerOptions {
        chunks: vec![vec![0, 0], vec![0, 16]],
        before_chunk: Some(Arc::new(move |i| {
            if i == 1 {
                gate.wait(Some(Duration::from_secs(10)));
            }
        })),
        ..Default::default()
    });
    let sink = Sink::default();
    let bus = bus(VoiceSettings { multilingual_url: server.url.clone(), ..speech_settings() }, &sink, |o| o.max_age = START_DEADLINE);
    assert!(bus.publish(mic("session:utterance"), None, None));
    until(|| bus.status().errors == 1, Duration::from_secs(5));
    assert_eq!(bus.status().last_error.as_deref(), Some("speech_expired"));
    // The silence before the voice is held back, not played (#556).
    assert_eq!(sink.bytes(), Vec::<u8>::new());
    assert_eq!(bus.status().last_first_write_ms, None);
    release.set();
    close(&bus);
}

#[test]
fn disabled_bus_rejects_both_sources_until_explicit_enable() {
    let sink = Sink::default();
    let settings = VoiceSettings { mode: "original".into(), mic_mode: "translated".into(), output_device: "cable".into(), ..external() };
    let bus = bus(settings, &sink, |o| {
        o.enabled = false;
        o.provider_factory = provider(|_, _, _| Ok(frames(vec![1, 0])));
    });
    let spoken_mic = |id: &str| SpeechMessageEvent { translated_text: Some("訳文".into()), target_language: Some("Japanese".into()), ..mic(id) };
    assert!(!bus.publish(chat("off-chat"), None, None));
    assert!(!bus.publish(spoken_mic("off-mic"), None, None));
    let old = bus.generation();
    assert!(bus.set_enabled(true, Some(old)));
    assert!(bus.publish(chat("on-chat"), None, None));
    assert!(bus.publish(spoken_mic("on-mic"), None, None));
    until2(|| bus.status().completed == 2);
    assert_eq!(sink.bytes(), [1, 0, 1, 0]);
    bus.set_enabled(false, None);
    bus.set_muted(true);
    bus.set_muted(false);
    bus.configure((*bus.settings()).clone());
    assert!(!bus.status().tts_enabled);
    assert!(!bus.publish(chat("still-off"), None, None));
    close(&bus);
}

#[test]
fn off_cancels_active_and_queue_and_invalidates_delayed_enable() {
    let (entered, release) = (Event::new(), Event::new());
    let (hook_entered, hook_release) = (entered.clone(), release.clone());
    let bus = bus(original(), &Sink::default(), |o| {
        o.provider_factory = provider(move |_, token, _| {
            hook_entered.set();
            hook_release.wait(Some(Duration::from_secs(2)));
            token.check()?;
            Ok(frames(vec![1, 0]))
        })
    });
    bus.publish(chat("active"), None, None);
    assert!(entered.wait(Some(Duration::from_secs(1))));
    bus.publish(chat("queued"), None, None);
    let old = bus.status().tts_generation;
    assert!(bus.set_enabled(false, None));
    assert_eq!(bus.status().queued, 0);
    assert!(bus.status().tts_stopping);
    assert!(!bus.set_enabled(true, Some(old)));
    let newer = bus.status().tts_generation;
    bus.set_enabled(false, None); // Repeated OFF still revokes queued enables.
    assert!(!bus.set_enabled(true, Some(newer)));
    assert!(bus.set_enabled(true, Some(bus.generation())));
    assert!(!bus.publish(chat("late-final"), Some(old), None));
    release.set();
    until2(|| !bus.status().active);
    assert!(!bus.status().tts_stopping);
    assert_eq!(bus.status().cancelled, 1);
    close(&bus);
}

#[test]
fn mute_invalidates_both_edges_and_blocks_enable() {
    let bus = bus(original(), &Sink::default(), |o| o.provider_factory = provider(|_, _, _| Ok(frames(vec![1, 0]))));
    let first = bus.generation();
    bus.set_muted(true);
    assert!(bus.status().muted);
    assert!(!bus.publish(chat("muted"), None, None));
    assert!(!bus.set_enabled(true, None));
    bus.set_muted(true); // No edge, no new generation.
    assert_eq!(bus.generation(), first + 1);
    bus.set_muted(false);
    assert_eq!(bus.generation(), first + 2);
    assert!(bus.publish(chat("unmuted"), Some(first + 2), None));
    until2(|| bus.status().completed == 1);
    close(&bus);
    assert!(!bus.set_enabled(true, None), "nothing re-enables a closed bus");
    assert!(bus.status().closed);
}

#[test]
fn status_observations_strictly_increase() {
    let bus = bus(original(), &Sink::default(), |_| {});
    let ids: Vec<i64> = (0..100).map(|_| bus.status().observation_id.parse().unwrap()).collect();
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    let status = serde_json::to_value(bus.status()).unwrap();
    for key in [
        "accepted",
        "completed",
        "dropped",
        "expired",
        "duplicates",
        "cancelled",
        "errors",
        "last_error",
        "last_error_detail",
        "last_first_write_ms",
        "sample_rate",
        "monitor_error",
        "queued",
        "active",
        "mode",
        "closed",
        "muted",
        "tts_enabled",
        "tts_generation",
        "tts_stopping",
        "observation_id",
    ] {
        assert!(status.get(key).is_some(), "{key}");
    }
    close(&bus);
}

#[test]
fn mic_translation_uses_target_language_generation_options() {
    let card = serde_json::json!({"data": [{"id": "tts-test", "speech": {"task": "synthesis", "options": [
        {"name": "seed", "type": "int", "minimum": 0, "maximum": 9007199254740991u64}, {"name": "instructions", "type": "string"}]}}]});
    let server = PcmServer::start(ServerOptions { model_document: Arc::new(Mutex::new(card)), ..Default::default() });
    let settings = VoiceSettings {
        multilingual_url: server.url.clone(),
        japanese_seed: "1".into(),
        multilingual_seed: "2".into(),
        japanese_instructions: "日本語用".into(),
        multilingual_instructions: "English style".into(),
        ..speech_settings()
    };
    let bus = bus(settings, &Sink::default(), |_| {});
    assert!(bus.publish(SpeechMessageEvent { translated_text: Some("hello".into()), target_language: Some("English".into()), ..mic("mic") }, None, None));
    until2(|| bus.status().completed == 1);
    let body = &server.posts()[0].1;
    assert_eq!((body["seed"].as_u64(), body["instructions"].as_str(), body["input"].as_str()), (Some(2), Some("English style"), Some("hello")));
    close(&bus);
}

struct Played {
    played: Mutex<Vec<(usize, bool)>>,
    available: bool,
}

impl SpeechRouter for Played {
    fn play(&self, frames: Frames, _device: &str, _token: &CancelToken, first: FirstAudio<'_>, monitor: Option<Arc<dyn Monitor>>) -> Result<(), TtsError> {
        self.played.lock().unwrap().push((frames.count(), monitor.is_some()));
        first(1, 48000)?;
        Ok(())
    }
}

impl ConvertedRouter for Played {
    fn available(&self) -> bool {
        self.available
    }
}

fn run_conversion(conversion: &str, available: bool) -> (usize, usize, Vec<bool>) {
    let device = Arc::new(Played { played: Mutex::default(), available: true });
    let converted = Arc::new(Played { played: Mutex::default(), available });
    let hooks: Arc<Mutex<Vec<bool>>> = Arc::default();
    let record = hooks.clone();
    let mut options = BusOptions::new(device.clone());
    options.provider_factory = provider(|_, _, _| Ok(frames([1, 0].repeat(480))));
    options.converted_router = Some(converted.clone());
    options.on_first_audio = Some(Arc::new(move |_event: &SpeechMessageEvent, start: SpeechStart| record.lock().unwrap().push(start.converted)));
    let settings = VoiceSettings { japanese_server: "external".into(), conversion: conversion.into(), ..original() };
    let bus = VoiceEventBus::new(settings, options);
    assert!(bus.publish(chat("e1"), None, None));
    until2(|| bus.status().completed + bus.status().errors > 0);
    close(&bus);
    let device_count = device.played.lock().unwrap().len();
    let converted_played = converted.played.lock().unwrap().clone();
    assert!(converted_played.iter().all(|(_, monitor)| !monitor), "the conversion gets no speech monitor");
    let result = (device_count, converted_played.len(), hooks.lock().unwrap().clone());
    result
}

#[test]
fn tts_goes_through_the_conversion_only_when_asked_and_when_one_runs() {
    assert_eq!(run_conversion("on", true), (0, 1, vec![true]));
    assert_eq!(run_conversion("on", false), (1, 0, vec![false]));
    assert_eq!(run_conversion("off", true), (1, 0, vec![false]));
}

/// In-app VOICEVOX with the conversion on: `(speech played on the device, played through the
/// conversion, the leading near-silence dropped)`.
fn run_in_app_conversion(style: &str) -> (usize, usize, bool) {
    let device = Arc::new(Played { played: Mutex::default(), available: true });
    let converted = Arc::new(Played { played: Mutex::default(), available: true });
    let mut options = BusOptions::new(device.clone());
    // 0.1 s of near-silence before one loud sample, as an AudioQuery's prePhonemeLength gives.
    let speak: Speak = Arc::new(|_, _, _| Ok(Box::new([vec![0u8; 4800], vec![0x00, 0x40]].into_iter().map(|pcm| Ok(AudioFrame::mono(pcm, 24000).unwrap())))));
    options.engine_factory = Some(Arc::new(move |engine: &str, url: &str| -> Result<Box<dyn Synthesizer>, TtsError> {
        assert_eq!((engine, url), ("voicevox_core", ""), "in-app VOICEVOX has no URL");
        Ok(Box::new(FnSynth(speak.clone())))
    }));
    options.converted_router = Some(converted.clone());
    let settings = VoiceSettings { japanese_engine: "voicevox_core".into(), engine_voice_id: style.into(), conversion: "on".into(), ..original() };
    let bus = VoiceEventBus::new(settings, options);
    assert!(bus.publish(chat("e1"), None, None));
    until2(|| bus.status().completed + bus.status().errors > 0);
    close(&bus);
    let played: Vec<(usize, bool)> = device.played.lock().unwrap().iter().chain(converted.played.lock().unwrap().iter()).cloned().collect();
    let (device_count, converted_count) = (device.played.lock().unwrap().len(), converted.played.lock().unwrap().len());
    (device_count, converted_count, played.iter().all(|(frames, _)| *frames == 1))
}

#[test]
fn a_voicevox_character_whose_terms_forbid_conversion_plays_as_itself() {
    // Zundamon (style 3) goes through the running conversion; Amehare Hau (style 10) carries
    // `no_voice_conversion` in the catalog and plays on the device as is (ADR-019, ★3 (a)).
    assert_eq!(run_in_app_conversion("3"), (0, 1, true));
    assert_eq!(run_in_app_conversion("10"), (1, 0, true), "the near-silence before the voice is dropped too");
}

// #1971: the resource budget counts the device and the voice in-app VOICEVOX is asked for by each
// message queued or speaking, and by speech made apart from the queue: a change of tab leaves
// queued chat, which replaces a worker asked for another device or voice model. A change of the
// settings empties the queue.
#[test]
fn what_in_app_voicevox_is_asked_for_is_known_until_the_speech_ends() {
    let sink = Sink::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let speaking = calls.clone();
    let speak: Speak = Arc::new(move |_, token, _| {
        speaking.fetch_add(1, Ordering::SeqCst);
        token.wait(Duration::from_secs(5));
        token.check()?;
        Ok(frames(vec![1, 0]))
    });
    let settings = VoiceSettings { japanese_engine: "voicevox_core".into(), engine_voice_id: "3".into(), voicevox_core_device: "gpu".into(), ..original() };
    let asked = VoicevoxAsk { device: settings.voicevox_device_on(Platform::current()), style: 3 };
    let bus = bus(settings, &sink, |o| {
        o.engine_factory = Some(Arc::new(move |_: &str, _: &str| -> Result<Box<dyn Synthesizer>, TtsError> { Ok(Box::new(FnSynth(speak.clone()))) }));
    });
    assert_eq!(bus.voicevox_asks(), []);

    assert!(bus.publish(chat("e1"), None, None));
    until2(|| calls.load(Ordering::SeqCst) == 1);
    assert_eq!(bus.voicevox_asks(), [asked], "the message speaking");
    assert!(bus.publish(chat("e2"), None, None));
    let english = SpeechMessageEvent { source_language: Some("English".into()), ..SpeechMessageEvent::new("e3", Source::Chat, "Hello") };
    assert!(bus.publish(english, None, None));
    assert_eq!(bus.voicevox_asks(), [asked], "each ask once; English is not read by in-app VOICEVOX");
    bus.cancel();
    until2(|| bus.voicevox_asks().is_empty());

    // A saved phrase recorded: speech made apart from the queue.
    let token = CancelToken::new();
    thread::scope(|scope| {
        let apart = scope.spawn(|| bus.synthesize("こんにちは", Some("ja"), &token).map(|_| ()));
        until2(|| calls.load(Ordering::SeqCst) == 2);
        assert_eq!(bus.voicevox_asks(), [asked], "speech made apart from the queue");
        token.cancel();
        assert!(apart.join().unwrap().is_err());
    });
    assert_eq!(bus.voicevox_asks(), []);
    close(&bus);
}

#[test]
fn a_panicking_first_audio_readout_never_stops_speech() {
    let sink = Sink::default();
    let bus = bus(original(), &sink, |o| {
        o.provider_factory = provider(|_, _, _| Ok(frames(vec![1, 0])));
        o.on_first_audio = Some(Arc::new(|_: &SpeechMessageEvent, _: SpeechStart| panic!("readout failure")));
    });
    assert!(bus.publish(chat("one"), None, None));
    until2(|| bus.status().completed == 1);
    assert_eq!(sink.bytes(), [1, 0]);
    close(&bus);
}

#[test]
fn the_first_audio_readout_tells_the_wait_in_the_queue_apart_from_the_synthesis() {
    let sink = Sink::default();
    let times: Arc<Mutex<Vec<(i64, SpeechStart)>>> = Arc::default();
    let record = times.clone();
    let bus = bus(original(), &sink, |o| {
        o.provider_factory = provider(|_, _, _| {
            thread::sleep(Duration::from_millis(30));
            Ok(frames(vec![1, 0]))
        });
        o.on_first_audio = Some(Arc::new(move |event: &SpeechMessageEvent, start: SpeechStart| record.lock().unwrap().push((event.timestamp_ns, start))));
    });
    // The second is queued before the first is read: the worker cannot have it done by then.
    assert!(bus.publish(chat("one"), None, None));
    assert!(bus.publish(chat("two"), None, None));
    until2(|| bus.status().completed == 2);
    close(&bus);
    let times = times.lock().unwrap().clone();
    assert_eq!(times.len(), 2);
    for (published, start) in &times {
        assert!(*published <= start.queued_ns && start.queued_ns <= start.synthesis_ns && start.synthesis_ns <= start.written_ns, "{times:?}");
        // The engine's 30 ms come after the request, so they count as synthesis.
        assert!(start.written_ns - start.synthesis_ns >= 25_000_000, "{times:?}");
    }
    let (first, second) = (times[0].1, times[1].1);
    assert!(second.synthesis_ns >= first.written_ns, "it waited for the message before it: {times:?}");
}

#[test]
fn japanese_plays_through_the_engine_and_speechcpp_keeps_the_rest() {
    let used: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let sink = Sink::default();
    let (speechcpp_used, engine_used) = (used.clone(), used.clone());
    let bus = bus(
        VoiceSettings {
            japanese_engine: "voicevox".into(),
            engine_voice_id: "3".into(),
            engine_voice_speaker: "ずんだもん".into(),
            engine_voice_style: "ノーマル".into(),
            japanese_seed: "7".into(),
            ..original()
        },
        &sink,
        |o| {
            o.provider_factory = Arc::new(move |url: &str| -> Result<Box<dyn Synthesizer>, TtsError> {
                speechcpp_used.lock().unwrap().push(("speechcpp".into(), url.into()));
                Ok(Box::new(FnSynth(Arc::new(|_, _, _| Ok(frames(vec![1, 0]))))))
            });
            o.engine_factory = Some(Arc::new(move |engine: &str, url: &str| -> Result<Box<dyn Synthesizer>, TtsError> {
                engine_used.lock().unwrap().push((engine.into(), url.into()));
                Ok(Box::new(EngineSynth))
            }));
        },
    );
    assert!(bus.publish(chat("ja"), None, None));
    until2(|| bus.status().completed == 1);
    close(&bus);
    assert_eq!(*used.lock().unwrap(), vec![("voicevox".to_string(), "http://127.0.0.1:50021".to_string())]);
    assert_eq!(sink.bytes(), [2, 0]);
}

struct EngineSynth;

impl Synthesizer for EngineSynth {
    fn synthesize_stream(&self, request: &SpeechRequest, _token: &CancelToken, options: &SynthesisOptions) -> Result<Frames, TtsError> {
        assert_eq!(request.engine_voice, Some(EngineVoice { id: "3".into(), speaker: "ずんだもん".into(), style: "ノーマル".into() }));
        assert_eq!(*options, SynthesisOptions::default(), "the seed is speech.cpp's");
        Ok(Box::new(std::iter::once(Ok(AudioFrame::mono(vec![2, 0], 24000).unwrap()))))
    }
}

#[test]
fn an_engine_without_a_client_or_voice_is_a_safe_error() {
    let bus = bus(VoiceSettings { japanese_engine: "voicevox".into(), engine_voice_id: "3".into(), ..original() }, &Sink::default(), |_| {});
    assert!(bus.publish(chat("one"), None, None));
    until2(|| bus.status().errors == 1);
    assert_eq!(bus.status().last_error.as_deref(), Some("language_or_text_unavailable"));
    bus.configure(VoiceSettings { japanese_engine: "coeiroink".into(), ..original() });
    assert!(bus.publish(chat("two"), None, None));
    until2(|| bus.status().errors == 2);
    assert_eq!(bus.status().last_error.as_deref(), Some("tts_engine_voice_unset"));
    close(&bus);
}

#[test]
fn a_panic_outside_an_utterance_leaves_the_bus_usable() {
    let sink = Sink::default();
    let attempts = Arc::new(Mutex::new(0));
    let counter = attempts.clone();
    let bus = bus(original(), &sink, |o| {
        o.provider_factory = provider(move |_, _, _| {
            let mut count = counter.lock().unwrap();
            *count += 1;
            if *count == 1 {
                return Err(TtsError::Output);
            }
            Ok(frames(vec![1, 0]))
        });
        // The failure report runs outside the utterance's own guard.
        o.on_failure = Some(Arc::new(|_: &str| panic!("report failure")));
    });
    assert!(bus.publish(chat("first"), None, None));
    until2(|| bus.status().errors == 1 && !bus.worker_started());
    assert!(!bus.status().active);
    assert!(bus.publish(chat("second"), None, None), "a new worker takes over");
    until2(|| bus.status().completed == 1);
    close(&bus);
}

#[test]
fn typed_chat_waiting_behind_a_long_utterance_does_not_expire_but_microphone_speech_does() {
    // Decision 61 (b): typed chat leaves out the time it waited while the worker spoke an earlier
    // message, so messages sent one after another are all spoken. Microphone speech keeps
    // Python's rule and expires after `max_age` in the queue. `max_age` is 300 ms here; the first
    // message takes 600 ms.
    let (entered, release) = (Event::new(), Event::new());
    let spoken: Arc<Mutex<Vec<String>>> = Arc::default();
    let (record, hook_entered, hook_release) = (spoken.clone(), entered.clone(), release.clone());
    let settings = VoiceSettings { mode: "original".into(), multilingual_url: "http://localhost:8081".into(), ..speech_settings() };
    let bus = bus(settings, &Sink::default(), |o| {
        o.max_age = ms(300);
        o.provider_factory = provider(move |text, token, _| {
            record.lock().unwrap().push(text.to_owned());
            if text == "long" {
                hook_entered.set();
                assert!(hook_release.wait(Some(Duration::from_secs(2))));
            }
            token.check()?;
            Ok(frames(vec![1, 0]))
        });
    });
    let chat_event = |id: &str| SpeechMessageEvent { source_language: Some("ja".into()), ..SpeechMessageEvent::new(id, Source::Chat, id) };
    assert!(bus.publish(chat_event("long"), None, None));
    assert!(entered.wait(Some(Duration::from_secs(1))));
    assert!(bus.publish(chat_event("next"), None, None));
    assert!(bus.publish(chat_event("last"), None, None));
    assert!(bus.publish(mic_event("heard", "heard"), None, None));
    thread::sleep(ms(600));
    release.set();
    until2(|| {
        let status = bus.status();
        status.completed + status.dropped == 4 && !status.active && status.queued == 0
    });
    assert_eq!(*spoken.lock().unwrap(), ["long", "next", "last"]);
    let status = bus.status();
    assert_eq!((status.completed, status.expired), (3, 1), "only the microphone's message expired");

    // Chat that waits while nothing speaks still expires (`expired_jobs_do_not_speak`).
    assert!(bus.publish(SpeechMessageEvent { timestamp_ns: monotonic_ns() - 400_000_000, ..chat_event("stale") }, None, None));
    until2(|| bus.status().expired == 2);
    assert_eq!(spoken.lock().unwrap().len(), 3);
    close(&bus);
}

type Warmed = Arc<Mutex<Vec<(String, String, String)>>>;

/// A bus whose warm-ups are recorded and signal `done`.
fn warming_bus(settings: VoiceSettings, sink: &Sink, done: Event) -> (VoiceEventBus, Warmed) {
    let warmed: Warmed = Arc::default();
    let seen = warmed.clone();
    let bus = bus(settings, sink, move |options| {
        options.warm_up = Arc::new(move |url: &str, voice: &str, language: &str, _token: &CancelToken| -> Result<(), TtsError> {
            seen.lock().unwrap().push((url.to_owned(), voice.to_owned(), language.to_owned()));
            done.set();
            Ok(())
        });
    });
    (bus, warmed)
}

#[test]
fn warming_readies_the_server_that_will_speak_once_while_it_stays_ready() {
    // #556: the server that will speak the translation is readied while the text is translated.
    let sink = Sink::default();
    let done = Event::new();
    let settings = VoiceSettings { multilingual_url: "http://127.0.0.1:9".into(), multilingual_voice: "ryan".into(), ..speech_settings() };
    let (bus, warmed) = warming_bus(settings, &sink, done.clone());
    assert!(bus.warm(&Source::Mic, "English"));
    assert!(done.wait(Some(Duration::from_secs(2))), "the warm-up ran");
    assert_eq!(*warmed.lock().unwrap(), [("http://127.0.0.1:9".to_owned(), "ryan".to_owned(), "en".to_owned())]);
    // The server stays ready for a while after it was readied, so nothing more is sent.
    assert!(!bus.warm(&Source::Mic, "English"));
    assert_eq!(warmed.lock().unwrap().len(), 1);
    // Nothing is played.
    assert_eq!(sink.writes(), 0);
    close(&bus);
}

#[test]
fn warming_sends_nothing_where_speech_cannot_follow() {
    let sink = Sink::default();
    let done = Event::new();
    let remote = |settings: VoiceSettings| VoiceSettings { multilingual_url: "http://127.0.0.1:9".into(), japanese_url: "http://127.0.0.1:9".into(), ..settings };
    // The microphone's translated voice is off.
    let (bus, warmed) = warming_bus(remote(VoiceSettings { mic_mode: "off".into(), ..speech_settings() }), &sink, done.clone());
    assert!(!bus.warm(&Source::Mic, "English"));
    // An installed engine speaks Japanese.
    let (engine, _) = warming_bus(remote(VoiceSettings { japanese_engine: "voicevox".into(), ..speech_settings() }), &sink, done.clone());
    assert!(!engine.warm(&Source::Mic, "Japanese"));
    // Muted.
    let (muted, _) = warming_bus(remote(speech_settings()), &sink, done.clone());
    muted.set_muted(true);
    assert!(!muted.warm(&Source::Mic, "English"));
    assert!(warmed.lock().unwrap().is_empty());
    for bus in [bus, engine, muted] {
        close(&bus);
    }
}

#[test]
fn speech_that_starts_stops_a_warm_up_under_way() {
    // The speech must not wait behind the warm-up on the server.
    let sink = Sink::default();
    let (entered, stopped) = (Event::new(), Event::new());
    let (e, s) = (entered.clone(), stopped.clone());
    let settings = VoiceSettings { multilingual_url: "http://127.0.0.1:9".into(), ..speech_settings() };
    let bus = bus(settings, &sink, move |options| {
        options.provider_factory = provider(|_, _, _| Ok(frames(vec![1, 0])));
        options.warm_up = Arc::new(move |_: &str, _: &str, _: &str, token: &CancelToken| -> Result<(), TtsError> {
            e.set();
            if token.wait(Duration::from_secs(2)) {
                s.set();
            }
            Ok(())
        });
    });
    assert!(bus.warm(&Source::Mic, "English"));
    assert!(entered.wait(Some(Duration::from_secs(2))), "the warm-up started");
    assert!(bus.publish(mic_event("m-1", "Hello"), None, None));
    assert!(stopped.wait(Some(Duration::from_secs(2))), "the speech stopped the warm-up");
    close(&bus);
}

/// A saved phrase's audio (#1746): one second of a 22.05 kHz stereo clip.
fn clip() -> Arc<astarot_tts::Clip> {
    Arc::new(astarot_tts::Clip::new([3u8, 0, 4, 0].repeat(22050), 22050, 2).unwrap())
}

#[test]
fn only_plugin_speech_counts_as_synthesized_when_playing_identical_clips() {
    use astarot_tts::scheduler::ClipOrigin;
    let flags = Arc::new(Mutex::new(Vec::new()));
    let record = flags.clone();
    let mut options = BusOptions::new(Arc::new(Played { played: Mutex::default(), available: true }));
    options.on_first_audio = Some(Arc::new(move |_, start| record.lock().unwrap().push(start.synthesized)));
    let bus = VoiceEventBus::new(original(), options);
    let pcm = clip();
    assert!(bus.publish_clip(chat("recording"), pcm.clone(), None));
    until2(|| bus.status().completed == 1);
    assert!(bus.publish_clip_from(chat("plugin"), pcm, ClipOrigin::PluginTts, None));
    until2(|| bus.status().completed == 2);
    close(&bus);
    assert_eq!(*flags.lock().unwrap(), [false, true]);
}

#[test]
fn a_saved_phrases_audio_plays_as_it_is_past_the_conversion_and_never_synthesizes() {
    let device = Arc::new(Played { played: Mutex::default(), available: true });
    let converted = Arc::new(Played { played: Mutex::default(), available: true });
    let through: Arc<Mutex<Vec<bool>>> = Arc::default();
    let record = through.clone();
    let mut options = BusOptions::new(device.clone());
    options.provider_factory = provider(|_, _, _| panic!("a clip is not synthesized"));
    options.converted_router = Some(converted.clone());
    options.on_first_audio = Some(Arc::new(move |_: &SpeechMessageEvent, start: SpeechStart| record.lock().unwrap().push(start.converted)));
    let settings = VoiceSettings { conversion: "on".into(), ..original() };
    let bus = VoiceEventBus::new(settings, options);
    // Its text may be empty: a phrase can be only its audio.
    assert!(bus.publish_clip(SpeechMessageEvent::new("clip-1", Source::Chat, ""), clip(), None));
    until2(|| bus.status().completed == 1);
    close(&bus);
    assert_eq!(*device.played.lock().unwrap(), vec![(1, false)], "played on the speech output");
    assert!(converted.played.lock().unwrap().is_empty(), "never through the conversion");
    assert_eq!(*through.lock().unwrap(), vec![false]);
}

#[test]
fn a_saved_phrases_audio_reaches_the_output_in_its_own_format() {
    let sink = Sink::default();
    let (router, opens) = router(&sink);
    let bus = VoiceEventBus::new(original(), BusOptions::new(router));
    assert!(bus.publish_clip(chat("clip-1"), clip(), None));
    until2(|| bus.status().completed == 1);
    close(&bus);
    assert_eq!(*opens.lock().unwrap(), vec![("cable".to_owned(), 22050, 2)]);
    assert_eq!(sink.bytes(), [3u8, 0, 4, 0].repeat(22050));
}

#[test]
fn a_saved_phrases_audio_follows_the_rules_of_typed_chat() {
    let sink = Sink::default();
    // Speech off, muted, chat not read, an older generation, a microphone message and a repeat:
    // nothing is queued.
    let off = bus(original(), &sink, |o| o.enabled = false);
    assert!(!off.publish_clip(chat("a"), clip(), None));
    close(&off);
    let muted = bus(original(), &sink, |_| {});
    muted.set_muted(true);
    assert!(!muted.publish_clip(chat("a"), clip(), None));
    close(&muted);
    let not_read = bus(VoiceSettings { mode: "off".into(), ..original() }, &sink, |_| {});
    assert!(!not_read.publish_clip(chat("a"), clip(), None));
    close(&not_read);
    let bus = bus(original(), &sink, |_| {});
    let generation = bus.generation();
    bus.cancel();
    assert!(!bus.publish_clip(chat("a"), clip(), Some(generation)));
    assert!(!bus.publish_clip(mic("a"), clip(), None), "only chat plays a clip");
    assert!(bus.publish_clip(chat("b"), clip(), Some(bus.generation())));
    assert!(!bus.publish_clip(chat("b"), clip(), None), "each message plays once");
    until2(|| bus.status().completed == 1);
    close(&bus);
    assert_eq!(sink.bytes().len(), 22050 * 4, "the clip played once, whole");
}

#[test]
fn cancelling_one_message_leaves_the_rest_of_its_source() {
    // Proxy conversation stops its own answer (#1746): the saved phrase the user pressed as it
    // yields, queued behind the answer, plays.
    let sink = Sink::default();
    let entered = Event::new();
    let bus = bus(original(), &sink, |o| o.provider_factory = blocking(entered.clone()));
    assert!(bus.publish(chat("answer-1"), None, None));
    assert!(entered.wait(Some(Duration::from_secs(1))), "the answer speaks");
    assert!(bus.publish(chat("answer-2"), None, None));
    assert!(bus.publish_clip(chat("phrase"), clip(), None));
    // A queued message goes, and the one speaking speaks on.
    bus.cancel_event(&Source::Chat, "answer-2");
    // Another source's message of the same id, and an id nothing has, change nothing.
    bus.cancel_event(&Source::Mic, "answer-1");
    bus.cancel_event(&Source::Chat, "nothing");
    let status = bus.status();
    assert_eq!((status.dropped, status.cancelled, status.active, status.queued), (1, 0, true, 1));
    // The one speaking stops, and what waits behind it plays.
    bus.cancel_event(&Source::Chat, "answer-1");
    until2(|| bus.status().completed == 1);
    let status = bus.status();
    assert_eq!((status.dropped, status.cancelled), (1, 1));
    close(&bus);
    assert_eq!(sink.bytes(), [3u8, 0, 4, 0].repeat(22050), "only the phrase was heard");
}

#[test]
fn stop_cuts_a_saved_phrases_audio_short_and_it_may_play_longer_than_a_synthesis() {
    // An output that takes the clip's first 50 blocks, then holds the next one until the speech is
    // stopped: the clip plays on past the time a synthesis is given, until Stop.
    struct Held(Sink, Event);
    impl OutputSink for Held {
        fn write(&mut self, pcm: &[u8], token: &CancelToken) -> Result<(), TtsError> {
            if self.0.writes() == 50 {
                self.1.set();
                token.wait(Duration::from_secs(10));
            }
            self.0.write(pcm, token)
        }
        fn close(&mut self, drain: bool, token: &CancelToken) -> Result<(), TtsError> {
            self.0.close(drain, token)
        }
    }
    let (sink, held) = (Sink::default(), Event::new());
    let (writing, holding) = (sink.clone(), held.clone());
    let factory = move |_: &str, _: u32, _: u16| -> Result<Box<dyn OutputSink>, TtsError> { Ok(Box::new(Held(writing.clone(), holding.clone()))) };
    let mut options = BusOptions::new(Arc::new(astarot_tts::playback::AudioRouter::new(Arc::new(factory))));
    // A synthesis would be given 200 ms; the clip of two seconds is given its own length.
    options.request_timeout = ms(200);
    let bus = VoiceEventBus::new(original(), options);
    let long = Arc::new(astarot_tts::Clip::new([1u8, 0].repeat(48000 * 2), 48000, 1).unwrap());
    assert!(bus.publish_clip(chat("long"), long, None));
    assert!(held.wait(Some(Duration::from_secs(5))), "the clip reached its 50th block");
    thread::sleep(ms(400));
    assert_eq!((bus.status().errors, bus.status().active), (0, true), "not ended by the synthesis' time limit");
    bus.cancel();
    until2(|| bus.status().cancelled == 1);
    assert_eq!(sink.writes(), 50, "stopped before its end");
    assert_eq!(*sink.closed.lock().unwrap(), vec![false], "what was queued is discarded");
    close(&bus);
}

#[test]
fn a_phrase_is_made_into_speech_as_written_without_playing_it_and_its_voice_is_checked_first() {
    // #1746: recording a saved phrase. The words as written, in their language, whatever the mode.
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let record = asked.clone();
    let sink = Sink::default();
    let bus = bus(VoiceSettings { mode: "translated".into(), conversion: "on".into(), ..original() }, &sink, |o| {
        o.provider_factory = provider(move |text, _, _| {
            record.lock().unwrap().push(text.to_owned());
            Ok(frames([1, 0].repeat(480)))
        });
    });
    assert!(bus.can_synthesize("こんにちは", Some("Japanese")).is_ok());
    let (made, convertible) = bus.synthesize("こんにちは", Some("Japanese"), &CancelToken::new()).unwrap();
    assert_eq!(made.map(Result::unwrap).map(AudioFrame::into_pcm).collect::<Vec<_>>().concat(), [1u8, 0].repeat(480));
    assert!(convertible, "the settings send it through the conversion");
    assert_eq!(*asked.lock().unwrap(), vec!["こんにちは".to_owned()]);
    assert_eq!((sink.writes(), bus.status().accepted), (0, 0), "nothing was played or queued");
    close(&bus);
    // A bundled server that does not run: the voice is not there, and nothing is asked.
    let bundled = VoiceSettings { japanese_server: "bundled".into(), ..original() };
    let bus = VoiceEventBus::new(bundled, {
        let mut options = BusOptions::new(router(&sink).0);
        options.resolve_server = Some(Arc::new(|_: &str| Err(TtsError::Speech(SpeechError::new(astarot_tts::Code::SpeechServerNotReady)))));
        options
    });
    assert_eq!(bus.can_synthesize("こんにちは", Some("Japanese")).unwrap_err().failure_code(), "speech_server_not_ready");
    close(&bus);
}

#[test]
fn runaway_short_utterance_finishes_within_text_budget_and_next_mic_speech_plays() {
    // #556: a short utterance whose server streams 20 s of runaway PCM is bounded to its 5 s text
    // budget and completes cleanly, so the queued next microphone utterance plays without expiring.
    let one_sec = [0x00u8, 0x10].repeat(8_000);
    let server = PcmServer::start(ServerOptions {
        rate: Some("8000".into()),
        chunks: vec![one_sec; 20],
        ..Default::default()
    });
    let sink = Sink::default();
    let bus = bus(VoiceSettings { multilingual_url: server.url.clone(), ..speech_settings() }, &sink, |_| {});
    assert!(bus.publish(mic_event("runaway", "Hello"), None, None));
    assert!(bus.publish(mic_event("next", "World"), None, None));
    until2(|| bus.status().completed == 2);
    let status = bus.status();
    assert_eq!((status.completed, status.errors, status.expired, status.dropped), (2, 0, 0, 0));
    assert_eq!(sink.bytes().len(), 80_000 * 2, "each 5 s-bounded short utterance wrote exactly 80,000 bytes");
    close(&bus);
}
