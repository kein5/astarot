use super::*;
use crate::playback::AudioRouter;
use crate::settings::LanguageVoice;
use crate::{BusOptions, Source, SpeechMessageEvent, VoiceEventBus, VoiceSettings};
use std::time::{Duration, Instant};

fn settings(voice: &Voice) -> VoiceSettings {
    let mut settings = VoiceSettings { mode: "original".into(), ..Default::default() };
    settings.language_voices.insert(voice.tag.into(), LanguageVoice { model: if voice.tag == "ja" { "japanese" } else { "multilingual" }.into(), voice: voice.id.into() });
    settings
}

#[test]
fn local_requests_never_resolve_a_server_or_wait_for_loading() {
    for voice in &VOICES {
        let mut settings = settings(voice);
        let mut event = SpeechMessageEvent::new("local", Source::Chat, "test");
        event.source_language = Some(voice.tag.into());
        let request = settings.request_for(&event, Some(&|_| panic!())).unwrap();
        assert_eq!(request.engine, ENGINE);
        assert_eq!(request.voice, voice.id);
        assert!(request.url.is_empty());
        let token = CancelToken::new();
        let voices = LocalVoices::default();
        let run = || voices.synthesize_stream(&request, &token, &SynthesisOptions::default()).err().unwrap();
        assert_eq!(run().failure_code(), NOT_READY.code());
        token.cancel();
        assert_eq!(run().failure_code(), Code::Cancelled.as_str());
        settings.language_voices.get_mut(voice.tag).unwrap().voice = "onnx:unknown".into();
        assert!(settings.request_for(&event, None).is_err());
    }
    assert!(settings(&VOICES[1]).local_voice("ja").unwrap().is_some());
    assert!(index("onnx:k2-ja", "en").is_none());
}

#[test]
fn corrupted_fixture_is_rejected_before_ort() {
    let file = tempfile::NamedTempFile::new().unwrap();
    assert!(verified(file.path(), VOICES[0].digest).is_none());
}

#[test]
fn only_active_inputs_load_and_the_last_release_invalidates_pending_work() {
    let voices = LocalVoices::default();
    assert!(voices.0.lock().unwrap().worker.is_none());
    let (jobs, rx) = std::sync::mpsc::channel();
    voices.0.lock().unwrap().worker = Some(Worker { jobs, thread: std::thread::spawn(|| {}) });
    let acquire = || voices.acquire(VOICES[1].id, "ja").unwrap();
    let first = acquire();
    let other = acquire();
    let Job::Load(1, pending) = rx.try_recv().unwrap() else { panic!() };
    assert!(rx.try_recv().is_err());
    assert!(Arc::ptr_eq(&first._slot, &other._slot));
    drop(first);
    assert!(pending.upgrade().is_some());
    drop(other);
    assert!(pending.upgrade().is_none());
    let replacement = acquire();
    assert!(matches!(rx.try_recv(), Ok(Job::Load(1, _))));
    assert!(pending.upgrade().is_none());
    drop(replacement);
    voices.close();
    assert!(voices.acquire(VOICES[1].id, "ja").is_none());
}

#[test]
#[ignore = "requires local stage-one models, noise, phase and CPU ORT"]
fn shared_sessions_and_sentence_cancellation() {
    assert_eq!(std::env::var("ORT_DISABLE_TELEMETRY").as_deref(), Ok("1"));
    let voices = LocalVoices::default();
    let router = AudioRouter::new(Arc::new(|_, _, _| panic!()));
    let mut options = BusOptions::new(Arc::new(router));
    let local = voices.clone();
    options.engine_factory = Some(Arc::new(move |engine, _| {
        assert_eq!(engine, ENGINE);
        Ok(Box::new(local.clone()))
    }));
    let bus = VoiceEventBus::new(VoiceSettings::default(), options);
    let cases = [("你好", 17664), ("こんにちは", 29184), ("Hello, world!", 28928), ("你好，世界！", 37376)];
    for (v, (text, n)) in VOICES.iter().zip(cases) {
        bus.configure(settings(v));
        let first = voices.acquire(v.id, v.tag).unwrap();
        let other = voices.acquire(v.id, v.tag).unwrap();
        drop(first);
        let start = Instant::now();
        while !voices.ready(v.id, v.tag) {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        let (mut frames, _) = bus.synthesize(text, Some(v.tag), &CancelToken::new()).unwrap();
        let frame = frames.next().unwrap().unwrap();
        assert_eq!((frame.sample_rate(), frame.channels(), frame.pcm().len()), (24000, 1, 2 * n));
        assert!(frame.pcm().iter().any(|&x| x != 0));
        // A sentence that already owns the model can finish after OFF, but a
        // new request cannot reach it, and the worker releases it afterwards.
        let session = other._slot.model.get().unwrap().as_ref().unwrap().clone();
        let noise = Arc::downgrade(&session.model.as_ref().unwrap().lock().unwrap().noise);
        drop(other);
        assert!(!voices.ready(v.id, v.tag));
        assert!(noise.upgrade().is_some());
        drop(session);
        let start = Instant::now();
        while noise.upgrade().is_some() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let lease = voices.acquire(VOICES[1].id, "ja").unwrap();
    let start = Instant::now();
    while !voices.ready(VOICES[1].id, "ja") {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(1));
    }
    bus.configure(settings(&VOICES[1]));
    let token = CancelToken::new();
    let (mut frames, _) = bus.synthesize("こんにちは。ありがとう。", Some("ja"), &token).unwrap();
    assert_eq!(frames.next().unwrap().unwrap().pcm().len(), 29184 * 2);
    token.cancel();
    assert_eq!(frames.next().unwrap().unwrap_err().own(), Some(Code::Cancelled));
    assert!(bus.synthesize("こんにちは。未対応。", Some("ja"), &CancelToken::new()).is_err());
    let cancelled = CancelToken::new();
    let run = cancellable_run(&cancelled).unwrap();
    cancelled.cancel();
    let input = phones(VOICES[1].id, "ありがとう").unwrap();
    let mut model = lease._slot.model.get().unwrap().as_ref().unwrap().model.as_ref().unwrap().lock().unwrap();
    assert!(model.run(input, &run).is_err());
    assert_eq!(model.run(input, &RunOptions::new().unwrap()).unwrap().len(), 33792 * 2);
    drop(model);
    drop(lease);
    voices.close();
    assert!(bus.close(Duration::from_secs(2)));
}
