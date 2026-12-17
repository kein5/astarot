//! The speech.cpp client against a real `speech serve` of Irodori-TTS v5 (#1998): the voice
//! caption, the instructions and a tag go through, and the server's refusals of what is too long
//! come back as the field it names. Ignored by default: the model is a download under its own
//! terms, never part of the repository or CI.
//!
//! ```text
//! speech serve irodori-tts-v5 --port 18531
//! ASTAROT_SPEECHCPP_V5_URL=http://127.0.0.1:18531 cargo test -p astarot-tts --test speechcpp_v5_real -- --ignored
//! ```

use astarot_tts::{AudioFrame, CancelToken, SpeechCppTts, SpeechError, SynthesisOptions};

fn client() -> SpeechCppTts {
    let url = std::env::var("ASTAROT_SPEECHCPP_V5_URL").unwrap_or_else(|_| panic!("set ASTAROT_SPEECHCPP_V5_URL to run this test"));
    SpeechCppTts::new(&url).unwrap()
}

fn speak(client: &SpeechCppTts, text: &str, options: &SynthesisOptions) -> Result<Vec<AudioFrame>, SpeechError> {
    client.synthesize_stream(text, "none", "ja", &CancelToken::new(), options).collect()
}

#[test]
#[ignore = "needs speech serve with Irodori-TTS v5"]
fn the_caption_the_instructions_and_a_tag_are_spoken_by_v5() {
    let client = client();
    let options = client.get_model_options(None).unwrap();
    assert!(options.voice_caption && options.tags && options.instructions, "{options:?}");
    let options = SynthesisOptions {
        seed: Some(1),
        instructions: "穏やかに、ゆっくりと".into(),
        voice_caption: "落ち着いた低い声の中年男性".into(),
        style_tag: "calm, measured narration".into(),
        ..SynthesisOptions::default()
    };
    // A tag typed in the message goes as it is, after the one of the settings.
    let frames = speak(&client, "明日の東京は晴れです。<whisper>ここだけの話ですが、</whisper>午後は少し暑くなりそうです。", &options).unwrap();
    let samples: usize = frames.iter().map(|frame| frame.pcm().len() / 2).sum();
    let rate = frames[0].sample_rate();
    eprintln!("{:.2} s of audio at {rate} Hz", samples as f64 / rate as f64);
    assert!(samples > rate as usize, "at least a second of speech");
}

#[test]
#[ignore = "needs speech serve with Irodori-TTS v5"]
fn what_is_too_long_for_v5_is_refused_by_the_field() {
    let client = client();
    // 500 characters, within the app's bound, but 389 tokens of the 256 v5 takes.
    let kanji: String = "低音域豊潤渋味深淵声質重厚感溢中年紳士穏和落着朗読調".chars().cycle().take(500).collect();
    let caption = SynthesisOptions { voice_caption: kanji.clone(), ..SynthesisOptions::default() };
    assert_eq!(speak(&client, "明日。", &caption).unwrap_err().code(), "tts_voice_caption_refused");
    let instructions = SynthesisOptions { instructions: kanji, ..SynthesisOptions::default() };
    assert_eq!(speak(&client, "明日。", &instructions).unwrap_err().code(), "tts_instructions_refused");
    // 2750 characters, within the app's 4000, but past the 1024 tokens of a text.
    let text = "明日の東京は晴れです。".repeat(250);
    assert_eq!(speak(&client, &text, &SynthesisOptions::default()).unwrap_err().code(), "tts_text_refused");
}

#[test]
#[ignore = "set ASTAROT_SPEECHCPP_V5_URL to a PDD4 or PDD2 server"]
fn the_same_saved_voice_uses_all_three_pdd_decoders() {
    let client = client();
    let mut outputs = Vec::new();
    for decoder in ["original", "w384-48k", "w768-48k"] {
        let settings = astarot_tts::VoiceSettings::from_value(&serde_json::json!({
            "japanese_voice_caption": "穏やかな低い声", "japanese_seed": "42", "japanese_codec_decoder": decoder
        })).unwrap();
        let frames = speak(&client, "今日はいい天気ですね。", &settings.options_for_role("japanese").unwrap()).unwrap();
        assert_eq!(frames[0].sample_rate(), 48000);
        let pcm: Vec<_> = frames.iter().flat_map(|frame| frame.pcm().iter().copied()).collect();
        assert!(pcm.len() > 24000 && pcm.iter().any(|byte| *byte != 0));
        assert!(!outputs.contains(&pcm), "{decoder} repeated another decoder's audio");
        outputs.push(pcm);
    }
}
