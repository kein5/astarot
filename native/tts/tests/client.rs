//! speech.cpp requests over real local HTTP. Ported from the Python backend's
//! tests/voice/test_tts.py, test_tts_model_options.py and the health checks of
//! test_tts_toggle.py (v0.5.2).

mod common;

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::*;
use serde_json::{json, Value};
use astarot_tts::sync::Event;
use astarot_tts::{AudioFrame, CancelToken, SpeechCppTts, SpeechError, SynthesisOptions};

fn none() -> SynthesisOptions {
    SynthesisOptions::default()
}

fn collect(client: &SpeechCppTts, text: &str, token: &CancelToken, options: &SynthesisOptions) -> Result<Vec<AudioFrame>, SpeechError> {
    client.synthesize_stream(text, "none", "ja", token, options).collect()
}

fn speak(url: &str) -> Result<Vec<AudioFrame>, SpeechError> {
    collect(&SpeechCppTts::new(url).unwrap(), "x", &CancelToken::new(), &none())
}

fn millis(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn pcm_contract_and_odd_http_boundaries() {
    for connection_close in [false, true] {
        let headers = if connection_close { vec![("Connection".to_string(), "close".to_string())] } else { vec![] };
        let server = PcmServer::start(ServerOptions { headers, ..Default::default() });
        let frames = collect(&SpeechCppTts::new(&server.url).unwrap(), "こんにちは", &CancelToken::new(), &none()).unwrap();
        assert_eq!(frames.iter().flat_map(|f| f.pcm().to_vec()).collect::<Vec<_>>(), [1, 0, 2, 0]);
        assert!(frames.iter().all(|f| f.sample_rate() == 48000 && f.channels() == 1));
        assert_eq!(server.posts(), vec![("/v1/audio/speech".to_string(), json!({"input": "こんにちは", "voice": "none", "language": "ja", "response_format": "pcm"}))]);
    }
}

#[test]
fn audio_arrives_before_response_completes() {
    let release = Event::new();
    let gate = release.clone();
    let server = PcmServer::start(ServerOptions {
        chunks: vec![vec![1, 0], vec![2, 0]],
        before_chunk: Some(Arc::new(move |i| {
            if i == 1 {
                gate.wait(Some(Duration::from_secs(2)));
            }
        })),
        ..Default::default()
    });
    let mut stream = SpeechCppTts::new(&server.url).unwrap().synthesize_stream("x", "none", "ja", &CancelToken::new(), &none());
    assert_eq!(stream.next().unwrap().unwrap().pcm(), [1, 0]);
    assert!(!release.is_set());
    release.set();
    stream.close();
}

#[test]
fn protocol_errors() {
    let cases: Vec<(ServerOptions, &str)> = vec![
        (ServerOptions { status: 400, ..Default::default() }, "http_400"),
        (ServerOptions { status: 404, ..Default::default() }, "http_404"),
        (ServerOptions { status: 500, ..Default::default() }, "http_500"),
        (ServerOptions { status: 503, ..Default::default() }, "http_503"),
        (ServerOptions { content_type: "audio/wav".into(), ..Default::default() }, "expected_pcm"),
        (ServerOptions { rate: None, ..Default::default() }, "invalid_sample_rate"),
        (ServerOptions { rate: Some("0".into()), ..Default::default() }, "invalid_sample_rate"),
        (ServerOptions { rate: Some("bad".into()), ..Default::default() }, "invalid_sample_rate"),
        (ServerOptions { rate: Some("999999".into()), ..Default::default() }, "invalid_sample_rate"),
        (ServerOptions { chunks: vec![vec![1]], ..Default::default() }, "truncated_pcm"),
        (ServerOptions { chunks: vec![], ..Default::default() }, "empty_pcm"),
        (ServerOptions { status: 302, headers: vec![("Location".into(), "https://example.com".into())], ..Default::default() }, "http_302"),
        (ServerOptions { truncate: true, ..Default::default() }, "transport_error"),
    ];
    for (options, code) in cases {
        let server = PcmServer::start(options);
        let error = collect(&SpeechCppTts::new(&server.url).unwrap(), "secret", &CancelToken::new(), &none()).unwrap_err();
        assert_eq!(error.code(), code);
    }
}

#[test]
fn a_refusal_that_names_the_caption_the_instructions_or_the_text_says_which() {
    // As speech.cpp 0.15.0 refuses Irodori-TTS v5's caption, instructions and text past its tokens.
    let refusal = |param: &str| {
        let message = format!("the {param} is 389 tokens long and Irodori-TTS takes at most 256; shorten it");
        json!({"error": {"message": message, "type": "invalid_request_error", "param": param, "code": "unsupported_value"}}).to_string().into_bytes()
    };
    let json_reply = |status: u16, body: Vec<u8>| ServerOptions { status, content_type: "application/json".into(), rate: None, chunks: vec![body], ..Default::default() };
    // JSON with blanks after it, to the given number of bytes.
    let padded = |mut body: Vec<u8>, length: usize| {
        body.resize(length, b' ');
        body
    };
    for (options, code) in [
        (json_reply(400, refusal("voice_caption")), "tts_voice_caption_refused"),
        (json_reply(400, refusal("instructions")), "tts_instructions_refused"),
        (json_reply(400, refusal("input")), "tts_text_refused"),
        // Another field, or none, keeps the status: the client checks the voice and the seed itself.
        (json_reply(400, refusal("voice")), "http_400"),
        (json_reply(400, br#"{"error":{"message":"bad"}}"#.to_vec()), "http_400"),
        (json_reply(400, br#"{"error":{"param":7}}"#.to_vec()), "http_400"),
        (json_reply(400, b"not json".to_vec()), "http_400"),
        // A body of 8 KiB or more is not read to its end; one a byte shorter is.
        (json_reply(400, [refusal("voice_caption"), vec![b' '; 9000]].concat()), "http_400"),
        (json_reply(400, padded(refusal("voice_caption"), 8191)), "tts_voice_caption_refused"),
        (json_reply(400, padded(refusal("voice_caption"), 8192)), "http_400"),
        // Only a 400 is read: a 404 that names the model (another model on the address) stays one.
        (json_reply(404, refusal("model")), "http_404"),
        (json_reply(500, refusal("input")), "http_500"),
    ] {
        let server = PcmServer::start(options);
        let error = collect(&SpeechCppTts::new(&server.url).unwrap(), "secret", &CancelToken::new(), &none()).unwrap_err();
        assert_eq!(error.code(), code);
        // The code is all that is kept: never the server's message, which can quote the text.
        assert_eq!(error.detail(), None);
    }
}

#[test]
fn a_refusal_whose_body_stalls_keeps_its_status_after_a_chunk_timeout() {
    let release = Event::new();
    let gate = release.clone();
    let server = PcmServer::start(ServerOptions {
        status: 400,
        content_type: "application/json".into(),
        rate: None,
        chunks: vec![br#"{"error":{"param":"input"}}"#.to_vec()],
        before_chunk: Some(Arc::new(move |_| {
            gate.wait(Some(Duration::from_secs(5)));
        })),
        ..Default::default()
    });
    // The body is waited for as long as a later chunk (200 ms), not for the first audio's 10 s.
    let client = SpeechCppTts::with_timeouts(&server.url, millis(200), Duration::from_secs(10)).unwrap();
    let started = Instant::now();
    let error = collect(&client, "x", &CancelToken::new(), &none()).unwrap_err();
    release.set();
    assert_eq!(error.code(), "http_400");
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
}

#[test]
fn a_refusal_is_not_read_past_8_kib() {
    let release = Event::new();
    let gate = release.clone();
    // 8 KiB of the body arrive, and the rest stalls: the client does not wait for any of it.
    let server = PcmServer::start(ServerOptions {
        status: 400,
        content_type: "application/json".into(),
        rate: None,
        chunks: vec![vec![b' '; 8192], br#"{"error":{"param":"input"}}"#.to_vec()],
        before_chunk: Some(Arc::new(move |index| {
            if index == 1 {
                gate.wait(Some(Duration::from_secs(5)));
            }
        })),
        ..Default::default()
    });
    let client = SpeechCppTts::with_timeouts(&server.url, Duration::from_secs(10), Duration::from_secs(10)).unwrap();
    let started = Instant::now();
    let error = collect(&client, "x", &CancelToken::new(), &none()).unwrap_err();
    release.set();
    assert_eq!(error.code(), "http_400");
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
}

#[test]
fn content_type_parameters_and_case_are_accepted() {
    let server = PcmServer::start(ServerOptions { content_type: "Audio/PCM; rate=48000".into(), ..Default::default() });
    assert!(speak(&server.url).is_ok());
}

#[test]
fn invalid_requests_never_post() {
    let server = PcmServer::start(ServerOptions::default());
    let client = SpeechCppTts::new(&server.url).unwrap();
    for (text, options, code) in [
        (" \n", none(), "invalid_text"),
        (&*"x".repeat(4001), none(), "invalid_text"),
        ("x", SynthesisOptions { seed: Some(9_007_199_254_740_992), ..none() }, "invalid_seed"),
        ("x", SynthesisOptions { instructions: "a\u{1b}".into(), ..none() }, "invalid_instructions"),
        ("x", SynthesisOptions { instructions: "x".repeat(4001), ..none() }, "invalid_instructions"),
        ("x", SynthesisOptions { voice_caption: "声".repeat(501), ..none() }, "invalid_voice_caption"),
        ("x", SynthesisOptions { voice_caption: "a\u{1b}".into(), ..none() }, "invalid_voice_caption"),
        ("x", SynthesisOptions { style_tag: "calm]ignore[".into(), ..none() }, "invalid_style_tag"),
        ("x", SynthesisOptions { style_tag: "<whisper>".into(), ..none() }, "invalid_style_tag"),
        ("x", SynthesisOptions { style_tag: "calm\nslow".into(), ..none() }, "invalid_style_tag"),
        ("x", SynthesisOptions { style_tag: "a".repeat(101), ..none() }, "invalid_style_tag"),
    ] {
        assert_eq!(collect(&client, text, &CancelToken::new(), &options).unwrap_err().code(), code);
    }
    assert!(server.posts().is_empty());
}

#[test]
fn cancel_interrupts_a_stalled_response() {
    for stall in ["headers", "audio", "refusal"] {
        let (arrived, release) = (Event::new(), Event::new());
        let wait: Arc<dyn Fn() + Send + Sync> = {
            let (arrived, release) = (arrived.clone(), release.clone());
            Arc::new(move || {
                arrived.set();
                release.wait(Some(Duration::from_secs(2)));
            })
        };
        let server = match stall {
            "headers" => PcmServer::start(ServerOptions { before_headers: Some(wait), ..Default::default() }),
            "audio" => PcmServer::start(ServerOptions { before_chunk: Some(Arc::new(move |_| wait())), ..Default::default() }),
            // A 400's body is read for the field it names (#1998), and the cancel still wins over the status.
            _ => PcmServer::start(ServerOptions {
                status: 400,
                content_type: "application/json".into(),
                rate: None,
                chunks: vec![br#"{"error":{"param":"input"}}"#.to_vec()],
                before_chunk: Some(Arc::new(move |_| wait())),
                ..Default::default()
            }),
        };
        let token = CancelToken::new();
        let (url, worker_token) = (server.url.clone(), token.clone());
        let worker = thread::spawn(move || collect(&SpeechCppTts::new(&url).unwrap(), "x", &worker_token, &none()));
        assert!(arrived.wait(Some(Duration::from_secs(1))));
        let started = Instant::now();
        token.cancel();
        let result = worker.join().unwrap();
        release.set();
        assert!(started.elapsed() < millis(500));
        assert_eq!(result.unwrap_err().code(), "cancelled");
    }
}

#[test]
fn initial_audio_timeout() {
    let release = Event::new();
    let gate = release.clone();
    let server = PcmServer::start(ServerOptions {
        before_chunk: Some(Arc::new(move |_| {
            gate.wait(Some(millis(500)));
        })),
        ..Default::default()
    });
    let client = SpeechCppTts::with_timeouts(&server.url, millis(50), millis(50)).unwrap();
    assert_eq!(collect(&client, "x", &CancelToken::new(), &none()).unwrap_err().code(), "first_audio_timeout");
    release.set();
}

#[test]
fn initial_inference_can_exceed_subsequent_read_timeout() {
    for delay_headers in [false, true] {
        let delay: Arc<dyn Fn() + Send + Sync> = Arc::new(|| thread::sleep(millis(80)));
        let server = if delay_headers {
            PcmServer::start(ServerOptions { before_headers: Some(delay), ..Default::default() })
        } else {
            PcmServer::start(ServerOptions {
                before_chunk: Some(Arc::new(move |i| {
                    if i == 0 {
                        delay();
                    }
                })),
                ..Default::default()
            })
        };
        let client = SpeechCppTts::with_timeouts(&server.url, millis(20), millis(500)).unwrap();
        let frames = collect(&client, "x", &CancelToken::new(), &none()).unwrap();
        assert_eq!(frames.iter().flat_map(|f| f.pcm().to_vec()).collect::<Vec<_>>(), [1, 0, 2, 0]);
    }
}

#[test]
fn a_slow_first_batch_allows_a_longer_gap_before_the_next_pcm() {
    let server = PcmServer::start(ServerOptions {
        chunks: vec![vec![1, 0], vec![2, 0]],
        before_chunk: Some(Arc::new(|i| thread::sleep(millis(if i == 0 { 900 } else { 2200 })))),
        ..Default::default()
    });
    let frames = speak(&server.url).unwrap();
    assert_eq!(frames.iter().flat_map(|f| f.pcm().iter().copied()).collect::<Vec<_>>(), [1, 0, 2, 0]);
}

#[test]
fn read_timeout_is_short_again_after_first_pcm() {
    let release = Event::new();
    let gate = release.clone();
    let server = PcmServer::start(ServerOptions {
        chunks: vec![vec![1, 0], vec![2, 0]],
        before_chunk: Some(Arc::new(move |i| {
            if i > 0 {
                gate.wait(Some(Duration::from_secs(1)));
            } else {
                thread::sleep(millis(80));
            }
        })),
        ..Default::default()
    });
    let client = SpeechCppTts::with_timeouts(&server.url, millis(20), millis(500)).unwrap();
    let mut stream = client.synthesize_stream("x", "none", "ja", &CancelToken::new(), &none());
    assert_eq!(stream.next().unwrap().unwrap().pcm(), [1, 0]);
    let started = Instant::now();
    let error = stream.next().unwrap().unwrap_err();
    assert_eq!((error.code(), error.detail()), ("transport_error", Some("stalled")), "#861: a stream that stopped");
    assert!(started.elapsed() < millis(300));
    release.set();
}

#[test]
fn first_audio_budget_includes_header_wait() {
    let server = PcmServer::start(ServerOptions { before_headers: Some(Arc::new(|| thread::sleep(millis(40)))), before_chunk: Some(Arc::new(|_| thread::sleep(millis(40)))), ..Default::default() });
    let client = SpeechCppTts::with_timeouts(&server.url, Duration::from_secs(2), millis(60)).unwrap();
    assert_eq!(collect(&client, "x", &CancelToken::new(), &none()).unwrap_err().code(), "first_audio_timeout");
}

#[test]
fn a_transport_error_says_how_the_answer_failed() {
    // #861: a read of the speech that failed after it began keeps how it failed beside the code.
    let server = PcmServer::start(ServerOptions { truncate: true, ..Default::default() });
    let error = speak(&server.url).unwrap_err();
    assert_eq!((error.code(), error.detail()), ("transport_error", Some("ended_early")));
    let url = {
        let server = PcmServer::start(ServerOptions::default());
        server.url.clone()
    };
    let error = speak(&url).unwrap_err();
    assert_eq!((error.code(), error.detail()), ("transport_error", Some("socket")));
    // The detail is not part of what the error is.
    assert_eq!(error, astarot_tts::SpeechError::new(astarot_tts::Code::TransportError));
}

#[test]
fn server_not_running() {
    let url = {
        let server = PcmServer::start(ServerOptions::default());
        server.url.clone()
    };
    assert_eq!(speak(&url).unwrap_err().code(), "transport_error");
}

#[test]
fn health_check_never_synthesizes() {
    let server = PcmServer::start(ServerOptions::default());
    SpeechCppTts::new(&server.url).unwrap().check_health().unwrap();
    assert!(server.posts().is_empty());
}

#[test]
fn health_failures_are_bounded_safe_codes() {
    for options in [
        ServerOptions { health_status: 503, ..Default::default() },
        ServerOptions { health_body: br#"{"status":"loading"}"#.to_vec(), ..Default::default() },
        ServerOptions { health_body: b"private path and transcript".to_vec(), ..Default::default() },
        ServerOptions { health_body: vec![b'x'; 5000], ..Default::default() },
    ] {
        let server = PcmServer::start(options);
        assert_eq!(SpeechCppTts::new(&server.url).unwrap().check_health().unwrap_err().code(), "speech_server_not_ready");
        assert!(server.posts().is_empty());
    }
}

fn card(seed: bool, instructions: bool, maximum: u64) -> Value {
    let mut options = vec![];
    if seed {
        options.push(json!({"name": "seed", "type": "int", "minimum": 0, "maximum": maximum}));
    }
    if instructions {
        options.push(json!({"name": "instructions", "type": "string"}));
    }
    json!({"data": [{"id": "tts-test", "speech": {"task": "synthesis", "options": options}}]})
}

const MAX: u64 = 9_007_199_254_740_991;

fn catalog(document: Value) -> (ServerOptions, Arc<Mutex<Vec<String>>>) {
    let gets: Arc<Mutex<Vec<String>>> = Arc::default();
    let record = gets.clone();
    let options = ServerOptions { model_document: Arc::new(Mutex::new(document)), before_get: Some(Arc::new(move |path| record.lock().unwrap().push(path.to_owned()))), ..Default::default() };
    (options, gets)
}

#[test]
fn post_sends_zero_and_instruction_separately_and_basic_mode_skips_catalog() {
    let (options, gets) = catalog(card(true, true, MAX));
    let server = PcmServer::start(options);
    let client = SpeechCppTts::new(&server.url).unwrap();
    collect(&client, "本文", &CancelToken::new(), &SynthesisOptions { seed: Some(0), instructions: "ゆっくり\n話す".into(), ..none() }).unwrap();
    assert_eq!(
        server.posts(),
        vec![("/v1/audio/speech".to_string(), json!({"input": "本文", "voice": "none", "language": "ja", "response_format": "pcm", "seed": 0, "instructions": "ゆっくり\n話す"}))]
    );
    assert_eq!(*gets.lock().unwrap(), vec!["/v1/models"]);
    collect(&client, "次", &CancelToken::new(), &none()).unwrap();
    assert_eq!(gets.lock().unwrap().len(), 1);
    assert_eq!(server.posts().last().unwrap().1, json!({"input": "次", "voice": "none", "language": "ja", "response_format": "pcm"}));
}

/// Irodori-TTS v5's options as speech.cpp 0.15.0 lists them (shortened): instructions, a voice
/// caption and the tags' scale (#1998).
fn v5_card() -> Value {
    json!({"data": [{"id": "Irodori-TTS-v5-Small", "speech": {"task": "synthesis", "options": [
        {"name": "seed", "type": "int", "minimum": 0, "maximum": MAX},
        {"name": "instructions", "type": "string"},
        {"name": "voice_caption", "type": "string"},
        {"name": "cfg_scale_tag", "type": "float", "default": 5, "minimum": 0}
    ]}}]})
}

#[test]
fn a_voice_caption_is_sent_as_its_own_member_and_a_tag_before_the_text() {
    let (options, gets) = catalog(v5_card());
    let server = PcmServer::start(options);
    let client = SpeechCppTts::new(&server.url).unwrap();
    let options = SynthesisOptions { voice_caption: "落ち着いた低い声".into(), style_tag: " calm, measured narration ".into(), instructions: "穏やかに".into(), ..none() };
    collect(&client, "明日は晴れです。", &CancelToken::new(), &options).unwrap();
    assert_eq!(
        server.posts(),
        vec![("/v1/audio/speech".to_string(), json!({"model": "Irodori-TTS-v5-Small", "input": "[calm, measured narration]明日は晴れです。",
            "voice": "none", "language": "ja", "response_format": "pcm", "instructions": "穏やかに", "voice_caption": "落ち着いた低い声"}))]
    );
    assert_eq!(*gets.lock().unwrap(), vec!["/v1/models"]);
    // The tag alone, and blanks that are none. A request with a tag names the model it was checked
    // against, which speech.cpp refuses if it holds another by then; one without a tag does not.
    collect(&client, "次", &CancelToken::new(), &SynthesisOptions { style_tag: "whispering".into(), voice_caption: " \n".into(), ..none() }).unwrap();
    assert_eq!(server.posts().last().unwrap().1, json!({"model": "Irodori-TTS-v5-Small", "input": "[whispering]次", "voice": "none", "language": "ja", "response_format": "pcm"}));
    collect(&client, "次", &CancelToken::new(), &SynthesisOptions { voice_caption: "低い声".into(), ..none() }).unwrap();
    assert_eq!(server.posts().last().unwrap().1, json!({"input": "次", "voice": "none", "language": "ja", "response_format": "pcm", "voice_caption": "低い声"}));
}

/// Irodori-TTS v5 Small MF's options as speech.cpp 0.16.0 lists them (shortened): instructions,
/// and neither a voice caption nor any option of the guidance it learned. Its family and version say
/// that it reads tags.
fn v5_mf_card() -> Value {
    json!({"data": [{"id": "Irodori-TTS-v5-Small-MF", "speech": {"task": "synthesis", "architecture": "irodori-tts", "version": "v5", "finetune": "MF",
        "options": [
            {"name": "seed", "type": "int", "minimum": 0, "maximum": MAX},
            {"name": "instructions", "type": "string"},
            {"name": "original_text", "type": "string"}
    ]}}]})
}

#[test]
fn irodori_tts_v5_mf_gets_a_tag_before_the_text_and_never_a_voice_caption() {
    let (options, gets) = catalog(v5_mf_card());
    let server = PcmServer::start(options);
    let client = SpeechCppTts::new(&server.url).unwrap();
    let options = SynthesisOptions { style_tag: "calm, measured narration".into(), instructions: "穏やかに".into(), ..none() };
    collect(&client, "明日は晴れです。", &CancelToken::new(), &options).unwrap();
    assert_eq!(
        server.posts(),
        vec![("/v1/audio/speech".to_string(), json!({"model": "Irodori-TTS-v5-Small-MF", "input": "[calm, measured narration]明日は晴れです。",
            "voice": "none", "language": "ja", "response_format": "pcm", "instructions": "穏やかに"}))]
    );
    assert_eq!(*gets.lock().unwrap(), vec!["/v1/models"]);
    // It refuses a voice caption with every voice (speech.cpp 0.16.0), so none is posted.
    let error = collect(&client, "次", &CancelToken::new(), &SynthesisOptions { voice_caption: "低い声".into(), ..none() }).unwrap_err();
    assert_eq!(error.code(), "tts_voice_caption_unsupported");
    assert_eq!(server.posts().len(), 1);
}

#[test]
fn unsupported_or_unknown_options_never_post() {
    for (document, options, code) in [
        (card(true, false, MAX), SynthesisOptions { instructions: "private phrase".into(), ..none() }, "tts_instructions_unsupported"),
        (card(false, true, MAX), SynthesisOptions { seed: Some(1), ..none() }, "tts_seed_unsupported"),
        (card(true, true, 42), SynthesisOptions { seed: Some(43), ..none() }, "tts_seed_out_of_range"),
        (json!({"data": []}), SynthesisOptions { seed: Some(0), ..none() }, "tts_model_options_unavailable"),
        // Irodori-TTS v4 takes instructions alone: it refuses a caption, and would read a tag aloud.
        (card(true, true, MAX), SynthesisOptions { voice_caption: "低い声".into(), ..none() }, "tts_voice_caption_unsupported"),
        (card(true, true, MAX), SynthesisOptions { style_tag: "calm".into(), ..none() }, "tts_tags_unsupported"),
        (json!({"data": []}), SynthesisOptions { style_tag: "calm".into(), ..none() }, "tts_model_options_unavailable"),
    ] {
        let server = PcmServer::start(catalog(document).0);
        let error = collect(&SpeechCppTts::new(&server.url).unwrap(), "private text", &CancelToken::new(), &options).unwrap_err();
        assert_eq!(error.code(), code);
        assert!(server.posts().is_empty());
    }
}

/// Decided on 2026-12-23: the text is read without a saved value the running model does not take.
/// The value stays saved, and a model that takes it gets it again.
#[test]
fn a_saved_option_goes_only_to_a_model_that_takes_it() {
    let role = |role: &str| [("voice", "none"), ("seed", "43"), ("instructions", "穏やかに"), ("voice_caption", "低い声"), ("style_tag", "calm")].map(|(field, value)| (format!("{role}_{field}"), json!(value)));
    let settings = astarot_tts::VoiceSettings::from_value(&role("japanese").into_iter().chain(role("multilingual")).collect()).unwrap();
    for role in ["japanese", "multilingual"] {
        for (document, sent) in [
            (card(false, false, MAX), json!({"input": "本文"})),
            (card(true, false, MAX), json!({"input": "本文", "seed": 43})),
            (card(false, true, MAX), json!({"input": "本文", "instructions": "穏やかに"})),
            // It takes a seed, and none above 42.
            (card(true, true, 42), json!({"input": "本文", "instructions": "穏やかに"})),
            (v5_card(), json!({"input": "[calm]本文", "seed": 43, "instructions": "穏やかに", "voice_caption": "低い声", "model": "Irodori-TTS-v5-Small"})),
        ] {
            let server = PcmServer::start(catalog(document).0);
            let client = SpeechCppTts::new(&server.url).unwrap();
            let read = collect(&client, "本文", &CancelToken::new(), &settings.options_for_role(role).unwrap());
            assert!(read.is_ok(), "{role}, {sent}: {read:?}");
            let mut body = json!({"voice": "none", "language": "ja", "response_format": "pcm"});
            body.as_object_mut().unwrap().extend(sent.as_object().unwrap().clone());
            assert_eq!(server.posts(), [("/v1/audio/speech".to_string(), body)], "{role}");
        }
    }
}

#[test]
fn model_change_rechecks_capability_before_next_generation() {
    let (options, _) = catalog(card(true, true, MAX));
    let document = options.model_document.clone();
    let server = PcmServer::start(options);
    let client = SpeechCppTts::new(&server.url).unwrap();
    let softly = SynthesisOptions { instructions: "softly".into(), ..none() };
    collect(&client, "one", &CancelToken::new(), &softly).unwrap();
    *document.lock().unwrap() = card(true, false, MAX);
    assert_eq!(collect(&client, "two", &CancelToken::new(), &softly).unwrap_err().code(), "tts_instructions_unsupported");
    assert_eq!(server.posts().len(), 1);
}

#[test]
fn bounded_catalog_rejects_bad_documents() {
    for body in [b"not-json-private-path".to_vec(), vec![b'x'; 65537], br#"{"data":[{"id":"tts","speech":{"task":"synthesis","options":null}}]}"#.to_vec()] {
        let server = PcmServer::start(ServerOptions { models_body: Some(body), ..Default::default() });
        assert_eq!(SpeechCppTts::new(&server.url).unwrap().get_model_options(None).unwrap_err().code(), "tts_model_options_unavailable");
    }
}

#[test]
fn catalog_cancel_interrupts_before_audio() {
    let (entered, release) = (Event::new(), Event::new());
    let (hook_entered, hook_release) = (entered.clone(), release.clone());
    let (mut options, _) = catalog(card(true, true, MAX));
    options.before_get = Some(Arc::new(move |_| {
        hook_entered.set();
        hook_release.wait(Some(Duration::from_secs(2)));
    }));
    let server = PcmServer::start(options);
    let token = CancelToken::new();
    let (url, worker_token) = (server.url.clone(), token.clone());
    let worker = thread::spawn(move || collect(&SpeechCppTts::new(&url).unwrap(), "text", &worker_token, &SynthesisOptions { seed: Some(0), ..none() }));
    assert!(entered.wait(Some(Duration::from_secs(1))));
    let started = Instant::now();
    token.cancel();
    let result = worker.join().unwrap();
    assert!(started.elapsed() < millis(500));
    release.set();
    assert_eq!(result.unwrap_err().code(), "cancelled");
    assert!(server.posts().is_empty());
}

#[test]
fn catalog_timeout_is_safe_and_never_posts() {
    let (mut options, _) = catalog(card(true, true, MAX));
    options.before_get = Some(Arc::new(|_| thread::sleep(millis(150))));
    let server = PcmServer::start(options);
    let client = SpeechCppTts::with_timeouts(&server.url, millis(30), Duration::from_secs(10)).unwrap();
    let started = Instant::now();
    assert_eq!(client.get_model_options(None).unwrap_err().code(), "tts_model_options_unavailable");
    assert!(started.elapsed() < millis(140), "the whole exchange is bounded by the timeout");
    assert!(server.posts().is_empty());
}

#[test]
fn ambiguous_or_invalid_capability_is_not_treated_as_supported() {
    let mut document = card(true, true, MAX);
    let row = document["data"][0].clone();
    document["data"].as_array_mut().unwrap().push(row);
    let server = PcmServer::start(catalog(document).0);
    assert_eq!(SpeechCppTts::new(&server.url).unwrap().get_model_options(None).unwrap_err().code(), "tts_model_options_unavailable");
}

#[test]
fn model_options_are_read() {
    let server = PcmServer::start(catalog(card(true, true, MAX)).0);
    let options = SpeechCppTts::new(&server.url).unwrap().get_model_options(None).unwrap();
    // The card lists no voices: none, and the voice is typed as before (#1266).
    assert_eq!(serde_json::to_value(options).unwrap(), json!({"model": "tts-test", "seed": {"minimum": 0, "maximum": MAX}, "instructions": true,
        "voice_caption": false, "tags": false, "voices": []}));
    let server = PcmServer::start(catalog(v5_card()).0);
    let v5 = SpeechCppTts::new(&server.url).unwrap().get_model_options(None).unwrap();
    assert_eq!((v5.instructions, v5.voice_caption, v5.tags), (true, true, true));
}

#[test]
fn switching_between_pdd_and_mf_keeps_the_saved_voice_and_sends_only_supported_options() {
    let settings = astarot_tts::VoiceSettings::from_value(&json!({
        "japanese_codec_decoder":"w384-48k", "japanese_voice_caption":"低い声", "japanese_seed":"42"
    })).unwrap();
    let saved = settings.to_value();
    for model in ["PDD-4step", "MF", "PDD-2step", "MF", "PDD-4step"] {
        let mut card = v5_mf_card();
        let id = format!("Irodori-TTS-v5-Small-{model}");
        card["data"][0]["id"] = json!(id);
        card["data"][0]["speech"]["finetune"] = json!(model);
        let mut body = json!({"input":"本文","voice":"none","language":"ja","response_format":"pcm","seed":42});
        if model != "MF" {
            let options = card["data"][0]["speech"]["options"].as_array_mut().unwrap();
            options.push(json!({"name":"voice_caption","type":"string"}));
            options.push(json!({"name":"codec_decoder","type":"string","choices":["original","w768-48k","w384-48k"]}));
            body["model"] = json!(id);
            body["codec_decoder"] = json!("w384-48k");
            body["voice_caption"] = json!("低い声");
        }
        let server = PcmServer::start(catalog(card).0);
        let client = SpeechCppTts::new(&server.url).unwrap();
        collect(&client, "本文", &CancelToken::new(), &settings.options_for_role("japanese").unwrap()).unwrap();
        assert_eq!(server.posts()[0].1, body);
        assert_eq!(settings.to_value(), saved);
    }
}

#[test]
fn saved_decoder_respects_the_running_servers_choices_and_scope() {
    let mut card = v5_card();
    card["data"][0]["speech"]["options"].as_array_mut().unwrap()
        .push(json!({"name":"codec_decoder","type":"string","choices":["original","w768-48k"]}));
    let server = PcmServer::start(catalog(card).0);
    let client = SpeechCppTts::new(&server.url).unwrap();
    for (mode, decoder, expected) in [
        ("bundled", "original", None),
        ("bundled", "w384-48k", None),
        ("bundled", "w768-48k", Some("w768-48k")),
        ("external", "w768-48k", None),
    ] {
        let settings = astarot_tts::VoiceSettings::from_value(&json!({
            "japanese_codec_decoder":decoder, "japanese_server":mode,
        })).unwrap();
        assert_eq!(settings.options_for_role("multilingual").unwrap().codec_decoder, None);
        collect(&client, "本文", &CancelToken::new(), &settings.options_for_role("japanese").unwrap()).unwrap();
        assert_eq!(server.posts().last().unwrap().1.get("codec_decoder").and_then(Value::as_str), expected);
    }
    assert!(astarot_tts::VoiceSettings::from_value(&json!({"japanese_codec_decoder":"other"})).is_err());
}

#[test]
fn sends_max_seconds_when_model_advertises_it_and_uses_spoken_text_only() {
    let mut doc = v5_card();
    doc["data"][0]["speech"]["options"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "max_seconds", "type": "float", "exclusive_minimum": 0, "maximum": 655.36}));
    let server = PcmServer::start(catalog(doc).0);
    let client = SpeechCppTts::new(&server.url).unwrap();
    // 38 ASCII chars -> 3.5 + 38 * 0.15 = 9.2 s; the long style tag must not inflate it.
    let text = "a".repeat(38);
    let options = SynthesisOptions { seed: Some(1), style_tag: "very long calm measured narration tag".into(), ..none() };
    collect(&client, &text, &CancelToken::new(), &options).unwrap();
    let body = &server.posts()[0].1;
    assert_eq!(body["max_seconds"], json!(9.2));

    // When the model advertises a tighter maximum, clamp to it; when minimum exceeds budget, omit.
    let tight = json!({"data": [{"id": "m", "speech": {"task": "synthesis", "options": [
        {"name": "seed", "type": "int", "minimum": 0, "maximum": MAX},
        {"name": "max_seconds", "type": "float", "minimum": 1.0, "maximum": 6.5}
    ]}}]});
    let server = PcmServer::start(catalog(tight).0);
    collect(&SpeechCppTts::new(&server.url).unwrap(), &text, &CancelToken::new(), &SynthesisOptions { seed: Some(1), ..none() }).unwrap();
    assert_eq!(server.posts()[0].1["max_seconds"], json!(6.5));

    let high_min = json!({"data": [{"id": "m", "speech": {"task": "synthesis", "options": [
        {"name": "seed", "type": "int", "minimum": 0, "maximum": MAX},
        {"name": "max_seconds", "type": "float", "minimum": 20.0, "maximum": 60.0}
    ]}}]});
    let server = PcmServer::start(catalog(high_min).0);
    collect(&SpeechCppTts::new(&server.url).unwrap(), "Hello", &CancelToken::new(), &SynthesisOptions { seed: Some(1), ..none() }).unwrap();
    assert_eq!(server.posts()[0].1.get("max_seconds"), None);
}

#[test]
fn runaway_short_utterance_stream_stops_cleanly_at_text_budget() {
    // 8 kHz mono s16le -> 16,000 bytes/s; "Hello" has a 5.0 s budget -> 80,000 bytes.
    // The server tries to stream 10 s (10 chunks of 1 s each) in basic mode without /v1/models.
    let one_sec = [1u8, 0].repeat(8_000);
    let server = PcmServer::start(ServerOptions {
        rate: Some("8000".into()),
        chunks: vec![one_sec; 10],
        ..Default::default()
    });
    let client = SpeechCppTts::new(&server.url).unwrap();
    let frames = collect(&client, "Hello", &CancelToken::new(), &none()).unwrap();
    let total_bytes: usize = frames.iter().map(|f| f.pcm().len()).sum();
    assert_eq!(total_bytes, 80_000, "capped cleanly at 5.0 s without error");
    assert_eq!(server.posts()[0].1.get("max_seconds"), None, "basic mode still omits max_seconds");
}

#[test]
fn long_text_exceeding_hard_ceiling_still_reports_audio_duration_limit() {
    // 1,000 ASCII chars -> budget hits the 60 s hard ceiling; 61 s at 8 kHz triggers AudioDurationLimit.
    let one_sec = [1u8, 0].repeat(8_000);
    let server = PcmServer::start(ServerOptions {
        rate: Some("8000".into()),
        chunks: vec![one_sec; 61],
        ..Default::default()
    });
    let client = SpeechCppTts::new(&server.url).unwrap();
    let err = collect(&client, &"a".repeat(1_000), &CancelToken::new(), &none()).unwrap_err();
    assert_eq!(err.code(), "audio_duration_limit");
}
