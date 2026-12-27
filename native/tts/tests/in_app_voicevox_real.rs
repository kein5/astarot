//! In-app VOICEVOX with the real worker and the official VOICEVOX files on the PC that runs the
//! test. Ignored by default: the files are downloads under their own terms, never part of the
//! repository or CI.
//!
//! ```text
//! ASTAROT_VOICEVOX_WORKER=<built astarot-voicevox-worker> ASTAROT_VOICEVOX_RUNTIME=<runtime folder with lib/> \
//! ASTAROT_VOICEVOX_MODEL=<0.vvm> cargo test --manifest-path native/tts/Cargo.toml --test in_app_voicevox_real -- --ignored
//! ```
//!
//! `ASTAROT_VOICEVOX_DEVICE=gpu` tries the GPU route (Windows with the DirectML build).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use astarot_tts::in_app_voicevox::{Files, InAppVoicevox, OwnedLauncher};
use astarot_tts::settings::{AudioQueryScales, Device, EngineVoice, SpeechRequest, VOICEVOX_CORE};
use astarot_tts::CancelToken;

fn var(name: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_else(|| panic!("set {name} to run this test"))
}

#[test]
#[ignore = "needs the worker and the official VOICEVOX files"]
fn a_message_is_read_by_the_real_worker_after_its_measurement() {
    let files = Files { worker: var("ASTAROT_VOICEVOX_WORKER"), runtime: var("ASTAROT_VOICEVOX_RUNTIME"), model: var("ASTAROT_VOICEVOX_MODEL") };
    let device = if std::env::var("ASTAROT_VOICEVOX_DEVICE").as_deref() == Ok("gpu") { Device::Gpu } else { Device::Cpu };
    let voicevox = InAppVoicevox::new(Arc::new(OwnedLauncher), Arc::new(move |_| Ok(files.clone())));
    let started = Instant::now();
    voicevox.prepare(device, 3, &|| false).unwrap();
    eprintln!("measured and started in {:?}: {}", started.elapsed(), voicevox.status());
    let request = SpeechRequest {
        url: String::new(),
        voice: "3".into(),
        language: "ja",
        text: "こんにちは。今日はアプリの中のボイスボックスで読み上げています。".into(),
        engine: VOICEVOX_CORE,
        engine_voice: Some(EngineVoice { id: "3".into(), speaker: "ずんだもん".into(), style: "ノーマル".into() }),
        coeiroink: None,
        audio_query: Some(AudioQueryScales::default()),
        voicevox_device: Some(device),
        irodori_cpu: None,
    };
    let asked = Instant::now();
    let mut frames = voicevox.synthesize(&request, &CancelToken::new()).unwrap();
    let first = frames.next().unwrap().unwrap();
    eprintln!("first frame after {:?}", asked.elapsed());
    let mut samples = first.pcm().len() / 2;
    for frame in frames {
        let frame = frame.unwrap();
        assert_eq!((frame.sample_rate(), frame.channels()), (24_000, 1));
        samples += frame.pcm().len() / 2;
    }
    assert!(samples > 24_000 * 2, "two sentences of speech: {samples} samples");
    // A stop ends a long message at its next part.
    let token = CancelToken::new();
    let mut long = voicevox.synthesize(&SpeechRequest { text: request.text.repeat(5), ..request.clone() }, &token).unwrap();
    assert!(long.next().unwrap().is_ok());
    token.cancel();
    assert!(long.any(|frame| frame.is_err()));
    voicevox.stop();
    assert_eq!(voicevox.status()["state"], "stopped");
}
