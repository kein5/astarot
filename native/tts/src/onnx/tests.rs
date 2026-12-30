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

// With the stage-one directory and ORT_DYLIB_PATH set, run with --ignored --nocapture.
// Keep graph bytes resident in both arms so the only extra work is session creation.
#[test]
#[ignore = "requires local stage-one models, noise, phase and CPU ORT"]
fn switch_to_first_pcm() {
    assert_eq!(std::env::var("ORT_DISABLE_TELEMETRY").as_deref(), Ok("1"));
    let root = std::path::PathBuf::from(std::env::var_os(astarot_app_identity::env::ONNX_TTS_DIR).unwrap());
    let started = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    let voices = LocalVoices::preload(move || tx.send(()).unwrap());
    for _ in &VOICES {
        rx.recv_timeout(Duration::from_secs(15)).unwrap();
    }
    println!("preload_ms {}", started.elapsed().as_secs_f64() * 1000.);
    let router = AudioRouter::new(Arc::new(|_, _, _| panic!()));
    let mut options = BusOptions::new(Arc::new(router));
    let local = voices.clone();
    options.engine_factory = Some(Arc::new(move |engine, _| {
        assert_eq!(engine, ENGINE);
        Ok(Box::new(local.clone()))
    }));
    let bus = VoiceEventBus::new(VoiceSettings::default(), options);
    let cases = [("你好", 17664), ("こんにちは", 29184), ("Hello, world!", 28928), ("你好，世界！", 37376)];
    let graphs = VOICES.each_ref().map(|v| verified(&root.join(v.graph), v.digest).unwrap());
    for rebuild in [false, true] {
        for round in 0..10 {
            for (i, v) in VOICES.iter().enumerate() {
                let choice = settings(v);
                let (text, n) = cases[i];
                let start = Instant::now();
                bus.configure(choice);
                let mut previous = None;
                if rebuild {
                    let mut model = voices.slots[i].get().unwrap().lock().unwrap();
                    let session = Session::builder(astarot_onnx_runtime::environment().unwrap()).unwrap().with_intra_threads(1).unwrap().commit_from_memory(&graphs[i]).unwrap();
                    previous = Some(std::mem::replace(&mut model.session, session));
                }
                let ready = start.elapsed();
                let (mut frames, _) = bus.synthesize(text, Some(v.tag), &CancelToken::new()).unwrap();
                let frame = frames.next().unwrap().unwrap();
                let elapsed = start.elapsed();
                println!("switch {rebuild} {round} {} {:.3} {:.3}", v.id, ready.as_secs_f64() * 1000., elapsed.as_secs_f64() * 1000.);
                drop(previous);
                assert_eq!((frame.sample_rate(), frame.channels(), frame.pcm().len()), (24000, 1, 2 * n));
                assert!(frame.pcm().iter().any(|&x| x != 0));
                assert!(frames.next().is_none());
            }
        }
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
    let mut model = voices.slots[1].get().unwrap().lock().unwrap();
    assert!(model.run(input, &run).is_err());
    assert_eq!(model.run(input, &RunOptions::new().unwrap()).unwrap().len(), 33792 * 2);
    drop(model);
    voices.close();
    assert!(bus.close(Duration::from_secs(2)));
}
