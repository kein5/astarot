//! Real-binary smoke test for in-app `irodori-cpu` (ADR-029). Ignored in default `cargo test`
//! runs because it requires an `irodori-cpu` Linux binary and an Irodori-TTS v5 GGUF model on disk.
//!
//! Run explicitly:
//! ASTAROT_IRODORI_CPU_WORKER=<path/to/irodori-cpu> \
//! ASTAROT_IRODORI_CPU_MODEL=<path/to/irodori-v5.gguf> \
//! [ASTAROT_IRODORI_CPU_CACHE=<path/to/cache>] \
//! [ASTAROT_IRODORI_CPU_VOICE=<path/to/voice.gguf>] \
//! cargo test --manifest-path native/tts/Cargo.toml --test irodori_cpu_real -- --ignored --nocapture

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use astarot_tts::irodori_cpu::{Files, IrodoriCpu, OwnedLauncher};
use astarot_tts::settings::{IrodoriCpuAsk, IrodoriPrecision, SpeechRequest, IRODORI_CPU};
use astarot_tts::{CancelToken, SynthesisOptions};

#[test]
#[ignore = "requires a real irodori-cpu binary and Irodori-TTS v5 GGUF model"]
fn synthesizes_real_audio_with_irodori_cpu_worker() {
    let worker = PathBuf::from(std::env::var("ASTAROT_IRODORI_CPU_WORKER").expect("ASTAROT_IRODORI_CPU_WORKER"));
    let model = PathBuf::from(std::env::var("ASTAROT_IRODORI_CPU_MODEL").expect("ASTAROT_IRODORI_CPU_MODEL"));
    let voice_file = std::env::var("ASTAROT_IRODORI_CPU_VOICE").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
    let temp = tempfile::tempdir().unwrap();
    let cache_dir = std::env::var("ASTAROT_IRODORI_CPU_CACHE")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().to_path_buf());
    let decoder = std::env::var("ASTAROT_IRODORI_CPU_DECODER").ok().filter(|s| !s.is_empty());

    let files = Files { worker, model, voice_file: voice_file.clone(), fast_24k_source: None, cache_dir };
    let engine = IrodoriCpu::new(Arc::new(OwnedLauncher), Arc::new(move || Ok(files.clone())));
    let ask = IrodoriCpuAsk { precision: IrodoriPrecision::Int8, threads: None, low_memory: false };

    let started = Instant::now();
    engine.prepare(ask, decoder.as_deref() == Some("fast-24k"), &|| false).unwrap();
    eprintln!("irodori-cpu ready in {:?}: {}", started.elapsed(), engine.status());

    let request = SpeechRequest {
        url: String::new(),
        voice: if voice_file.is_some() { "custom".into() } else { "none".into() },
        language: "ja",
        text: "こんにちは。テストです。".into(),
        engine: IRODORI_CPU,
        engine_voice: None,
        coeiroink: None,
        audio_query: None,
        voicevox_device: None,
        irodori_cpu: Some(ask),
    };
    let options = SynthesisOptions { saved: true, codec_decoder: decoder, ..SynthesisOptions::default() };
    let t0 = Instant::now();
    let frames = engine.synthesize(&request, &CancelToken::new(), &options).unwrap();
    let mut total_samples = 0usize;
    let mut rate = 0u32;
    for frame in frames {
        let frame = frame.unwrap();
        rate = frame.sample_rate();
        total_samples += frame.pcm().len() / 2;
    }
    eprintln!("synthesized {total_samples} samples at {rate} Hz in {:?}", t0.elapsed());
    assert_eq!(rate, 48_000);
    assert!(total_samples > 12_000, "expected audible speech");
    engine.stop();
}
