//! Talk AI's proxy conversation (#980, #1563) through the connection the UI uses: its switch among
//! the experimental features, the first-run notice and the consent of each start, its settings,
//! and a session from what the listening recognition hears to the answer in the user's voice,
//! with the user stepping in.
//!
//! The listening recognition is the speech.cpp stand-in (`common::fake_asr`) on fake devices
//! (`common::fake_capture`); the engine is an OpenAI-compatible stand-in on a loopback port; the
//! speech is `common::fake_tts` into `common::fake_voice`, and the voice conversion is its RVC
//! worker stand-in. No model, device or network beyond this PC.

mod common;

use common::fake_asr::FakeAsr;
use common::fake_capture::{FakeCapture, Sound, speech};
use common::fake_tts::FakeTts;
use common::fake_voice::{FakeVoice, source};
use common::net::eventually;
use common::{Setup, Ui, error_code, rvc_files};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use astarot_core::config::Platform;
use astarot_transcription::capture::Source;

/// Speech into a virtual cable on Windows: the virtual microphone.
const OUTPUT: &str = "Windows WASAPI: CABLE Input (VB-Audio Virtual Cable)";

fn on() -> Value {
    json!({ "saved_phrases": false, "talk_ai_proxy": true })
}

#[test]
fn the_proxy_waits_for_its_switch_its_notice_and_the_consent_of_each_start() {
    let ui = Ui::with(Setup::default());
    ui.ready();
    // Off by default: nothing of it answers but its settings.
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(json!({})))), "talk_proxy_disabled");
    assert_eq!(error_code(&ui.request("/get/data/talk_ai_proxy_readiness", None)), "talk_proxy_disabled");
    assert_eq!(error_code(&ui.request("/get/data/talk_ai_proxy_transcript", None)), "talk_proxy_disabled");
    let idle = ui.ok("/get/data/talk_ai_status", None);
    assert_eq!((idle["mode"].clone(), idle["proxy_state"].clone(), idle["phase"].clone()), (Value::Null, Value::Null, json!("idle")));

    ui.ok("/set/data/experimental_features", Some(on()));
    let readiness = ui.ok("/get/data/talk_ai_proxy_readiness", None);
    assert_eq!(readiness["backend"], "openai");
    assert_eq!(readiness["destination"], "https://api.openai.com/v1");
    assert_eq!(readiness["cloud"], true);
    assert_eq!(readiness["notice_acknowledged"], false);
    let missing: Vec<&str> = readiness["missing"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(
        missing,
        ["talk_proxy_names_required", "talk_proxy_model_required", "talk_key_required", "talk_proxy_speech_required", "talk_proxy_listening_required"]
    );

    // Consent to this destination and to the virtual microphone, and the sending band, every time.
    let consent = json!({
        "backend": "openai", "destination": "https://api.openai.com/v1",
        "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true,
    });
    for (change, code) in [
        (json!({ "destination": "https://other.invalid/v1" }), "talk_proxy_consent_required"),
        (json!({ "backend": "local" }), "talk_proxy_consent_required"),
        (json!({ "consent": { "proxy": false } }), "talk_proxy_consent_required"),
        (json!({ "virtual_mic_ack": false }), "talk_proxy_consent_required"),
        (json!({ "indicator_visible": false }), "talk_indicator_required"),
    ] {
        let mut asked = consent.clone();
        for (field, value) in change.as_object().unwrap() {
            asked[field] = value.clone();
        }
        assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(asked))), code, "{change}");
    }
    // The first start needs the first-run notice acknowledged, then what is missing.
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(consent.clone()))), "talk_proxy_notice_required");
    assert_eq!(error_code(&ui.request("/set/data/talk_ai_proxy_notice_ack", Some(json!(2)))), "talk_settings_invalid");
    ui.ok("/set/data/talk_ai_proxy_notice_ack", Some(json!(1)));
    assert_eq!(ui.ok("/get/data/talk_ai_proxy_readiness", None)["notice_acknowledged"], true);
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(consent))), "talk_proxy_names_required");

    // The settings take what the proxy can use, and refuse the rest.
    for (endpoint, value) in [
        ("/set/data/talk_ai_proxy_names", json!(["a", "b", "c", "d", "e", "f"])),
        ("/set/data/talk_ai_proxy_names", json!([""])),
        ("/set/data/talk_ai_proxy_instructions", json!("x".repeat(1001))),
        ("/set/data/talk_ai_proxy_backend", json!("gemini")),
        ("/set/data/talk_ai_proxy_model", json!("has space")),
        ("/set/data/talk_ai_proxy_local_url", json!("http://8.8.8.8/v1")),
        ("/set/data/talk_ai_proxy_options", json!({ "per_minute": 0 })),
        ("/set/data/talk_ai_proxy_options", json!({ "unknown": true })),
    ] {
        assert_eq!(error_code(&ui.request(endpoint, Some(value.clone()))), "talk_settings_invalid", "{endpoint} {value}");
    }
    ui.ok("/set/data/talk_ai_proxy_names", Some(json!(["みお", "Mio"])));
    ui.ok("/set/data/talk_ai_proxy_instructions", Some(json!("十分ほど席を外しています。")));
    let options = ui.ok("/set/data/talk_ai_proxy_options", Some(json!({ "auto_stop_minutes": 0 })));
    assert_eq!((options["auto_stop_minutes"].clone(), options["resume_seconds"].clone()), (json!(0), json!(20)));
    let missing = ui.ok("/get/data/talk_ai_proxy_readiness", None)["missing"].clone();
    assert!(!missing.as_array().unwrap().contains(&json!("talk_proxy_names_required")));

    ui.ok("/run/shutdown", None);
    let saved = ui.saved();
    assert_eq!(saved["TALK_AI_PROXY_NAMES"], json!(["みお", "Mio"]));
    assert_eq!(saved["TALK_AI_PROXY_NOTICE_ACK"], 1);
    // The names and the note never reach the log.
    let log = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default();
    assert!(!log.contains("みお") && !log.contains("席を外して"), "the proxy's settings reached the log");
    ui.stop();
}

/// An OpenAI-compatible engine on a loopback port: every request it read, and the answer it
/// gives to each.
struct Engine {
    base: String,
    bodies: Arc<Mutex<Vec<Value>>>,
}

impl Engine {
    fn start(answer: &'static str) -> Engine {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&bodies);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut request = Vec::new();
                let mut chunk = [0u8; 8192];
                let body = loop {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    request.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap()))
                            .unwrap_or(0);
                        if rest.len() >= length {
                            break rest.to_owned();
                        }
                    }
                    if read == 0 {
                        break String::new();
                    }
                };
                if let Ok(body) = serde_json::from_str(&body) {
                    seen.lock().unwrap().push(body);
                }
                let content = json!({ "choices": [{ "message": { "role": "assistant", "content": answer } }] }).to_string();
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}", content.len());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        Engine { base, bodies }
    }
}

#[test]
fn a_named_turn_is_answered_in_the_users_voice_and_the_user_steps_in() {
    let engine = Engine::start(r#"{"action":"reply","text":"みおは今、席を外しています。"}"#);
    let asr = FakeAsr::start();
    // One utterance when the test says so, not one every few blocks.
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.text.lock().unwrap() = "みお、いる？".into();
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let voice = FakeVoice::new();
    let tts = FakeTts::speechcpp(0.3);
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": true, "terms": [] },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_INSTRUCTIONS": "十分ほど席を外しています。",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    // Speech into the virtual cable, in the original's voice.
    let answer = ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    assert_eq!(answer["status"], 200, "{answer}");
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    assert_eq!(ui.ok("/run/enable_tts", Some(json!({ "generation": generation })))["tts_enabled"], true);
    let missing = ui.ok("/get/data/talk_ai_proxy_readiness", None)["missing"].clone();
    assert_eq!(missing, json!(["talk_proxy_listening_required"]), "everything but the listening is ready");
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    assert_eq!(ui.ok("/get/data/talk_ai_proxy_readiness", None)["missing"], json!([]));

    let started = ui.ok(
        "/set/enable/talk_ai_proxy",
        Some(json!({
            "backend": "local", "destination": engine.base,
            "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true,
        })),
    );
    let session_id = started["session_id"].clone();
    assert_eq!((started["mode"].clone(), started["provider_id"].clone()), (json!("proxy"), json!("local")));
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");
    assert_eq!(status()["share_output"], true, "the answers go into the virtual microphone");
    // One talk AI session at a time.
    let direct = ui.request("/set/enable/talk_ai", Some(json!({ "provider": "openai", "destination": "wss://api.openai.com/v1/realtime", "consent": { "audio": true } })));
    assert_eq!(error_code(&direct), "talk_already_running");

    // Someone nearby calls the user by name.
    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(1500)]);
    eventually("the engine is asked", || !engine.bodies.lock().unwrap().is_empty());
    let body = engine.bodies.lock().unwrap()[0].clone();
    assert_eq!(body["model"], "stand-in");
    assert!(body["messages"][2]["content"].as_str().unwrap().contains("みお、いる？"));
    assert!(body["messages"][1]["content"].as_str().unwrap().contains("十分ほど席を外しています。"));
    // The answer is spoken in the user's voice into the virtual cable, after the notice.
    eventually("the answer is spoken", || tts.requests().iter().any(|r| r["input"].as_str().is_some_and(|text| text.contains("席を外しています"))));
    let spoken = tts.requests().into_iter().find(|r| r["input"].as_str().is_some_and(|text| text.contains("席を外しています"))).unwrap();
    assert_eq!(spoken["input"], "みおの代理のAIです。みおは今、席を外しています。");
    eventually("it plays on the virtual cable", || voice.played().iter().any(|p| p.device == OUTPUT));
    let transcript = || ui.ok("/get/data/talk_ai_proxy_transcript", None);
    eventually("the transcript says it was spoken", || transcript()["entries"][1]["outcome"] == "spoken");
    let entries = transcript()["entries"].clone();
    assert_eq!((entries[0]["role"].clone(), entries[0]["text"].clone()), (json!("heard"), json!("みお、いる？")));
    assert_eq!((entries[1]["role"].clone(), entries[1]["text"].clone()), (json!("proxy"), json!("みおは今、席を外しています。")));

    // Typed text is the user stepping in; Resume listens again.
    ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "ただいま" })));
    eventually("the proxy yields to typed text", || status()["proxy_state"] == "yielded");
    assert_eq!(error_code(&ui.request("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": 0 })))), "talk_not_ready");
    ui.ok("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": session_id })));
    eventually("Resume listens again", || status()["proxy_state"] == "listening");
    // So is the user's microphone, which the session listens to while nothing recognises it.
    eventually("the microphone is watched", || capture.running(Source::Mic) == 1);
    capture.hear(Source::Mic, &[speech(800)]);
    eventually("the proxy yields to the user's voice", || status()["proxy_state"] == "yielded");

    // Ending it keeps the transcript for the user until it is cleared.
    let ended = ui.ok("/set/disable/talk_ai_proxy", None);
    assert_eq!(ended["mode"], "proxy");
    eventually("the session ends", || status()["phase"] == "idle");
    assert_eq!(status()["proxy_state"], Value::Null);
    eventually("the microphone is let go", || capture.running(Source::Mic) == 0);
    assert_eq!(transcript()["entries"].as_array().unwrap().len(), 2);
    ui.ok("/set/data/talk_ai_proxy_clear_transcript", None);
    assert_eq!(transcript()["entries"], json!([]));

    // Nothing that was heard or said reaches the log.
    let log = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default();
    assert!(!log.contains("席を外して") && !log.contains("みお、いる"), "the conversation reached the log");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    ui.stop();
}

/// #1746: a saved phrase of audio only, pressed while the proxy answers, is the user stepping in.
/// The proxy stops its own answer, and the audio queued behind it plays.
#[test]
fn a_saved_phrases_audio_pressed_while_the_proxy_answers_plays_after_the_answer_stops() {
    let engine = Engine::start(r#"{"action":"reply","text":"みおは今、席を外しています。"}"#);
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.text.lock().unwrap() = "みお、いる？".into();
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let voice = FakeVoice::new();
    // Three seconds of answer, given slowly: it still speaks when the phrase is pressed.
    let tts = FakeTts::speechcpp(3.0);
    tts.set_pace(Duration::from_millis(20));
    let saved = json!({
        "EXPERIMENTAL_FEATURES": { "saved_phrases": true, "talk_ai_proxy": true },
        "SAVED_PHRASES": { "saved_phrase_1": { "text": "" } },
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    let answer = ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    assert_eq!(answer["status"], 200, "{answer}");
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    assert_eq!(ui.ok("/run/enable_tts", Some(json!({ "generation": generation })))["tts_enabled"], true);
    // Half a second of a 22.05 kHz stereo tone, the slot's only audio.
    let files = tempfile::tempdir().unwrap();
    let wav = files.path().join("laugh.wav");
    let pcm: Vec<u8> = (0..22050usize).flat_map(|i| (if i % 40 < 20 { 900i16 } else { -900 }).to_le_bytes()).collect();
    astarot_tts::Clip::new(pcm, 22050, 2).unwrap().save(&wav).unwrap();
    ui.ok("/run/import_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_1", "path": wav.to_string_lossy() })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    ui.ok(
        "/set/enable/talk_ai_proxy",
        Some(json!({
            "backend": "local", "destination": engine.base,
            "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true,
        })),
    );
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");

    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(1500)]);
    eventually("the proxy answers", || status()["proxy_state"] == "answering");
    eventually("its answer speaks", || ui.ok("/get/data/voice_status", None)["active"] == true);
    let pressed = ui.ok("/run/play_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_1" })));
    assert_eq!(pressed, json!({ "slot": "saved_phrase_1" }));
    eventually("the proxy yields", || status()["proxy_state"] == "yielded");
    let played = || voice.played().iter().filter(|p| p.device == OUTPUT).map(|p| (p.rate, p.channels, p.bytes.len())).collect::<Vec<_>>();
    eventually("the audio plays, whole", || played().contains(&(22050, 2, 22050 * 4 / 2)));
    let answered: usize = played().iter().filter(|(rate, _, _)| *rate == 24000).map(|(_, _, bytes)| bytes).sum();
    assert!(answered < 24000 * 2 * 3, "the answer was stopped short: {answered} bytes");
    let ended = ui.ok("/get/data/talk_ai_proxy_transcript", None)["entries"][1]["outcome"].clone();
    assert_eq!(ended, "yielded");

    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    ui.stop();
}

/// #1563, the design's 4.5: while the voice conversion runs on the microphone, the session hears
/// the user through the conversion's capture and opens no capture of its own. Once the conversion
/// stops, it opens its own again.
#[test]
fn the_user_steps_in_through_the_voice_conversion_without_a_second_capture() {
    let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    // The conversion's microphone is the fake's tone, about 1,400 loud.
    let voice = FakeVoice::new();
    voice.set_sources(Some(&["Mic (Realtek)"]));
    voice.set_outputs(&[OUTPUT]);
    let tts = FakeTts::speechcpp(0.3);
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        // Louder than the tone: the tone is no voice yet.
        "MIC_THRESHOLD": 2000,
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    // The voice conversion runs on the microphone, into the virtual cable.
    let (_files, options) = rvc_files("convert");
    let started = ui.request("/run/start_direct_voice", Some(json!({ "source": source("Mic (Realtek)").id.to_json(), "mode": "converted", "options": options })));
    assert_eq!(started["status"], 200, "{started}");
    eventually("the conversion runs", || ui.ok("/get/data/direct_voice_state", None)["active"] == true);
    assert_eq!(voice.captures(), 1);
    let consent = || json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    let status = || ui.ok("/get/data/talk_ai_status", None);

    // The session hears the microphone through the conversion: no capture of its own. The tone
    // is quieter than the threshold, so the session goes on listening past its checks.
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy listens", || status()["proxy_state"] == "listening");
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(status()["proxy_state"], "listening", "the quiet tone was taken as the user's voice");
    assert_eq!((capture.running(Source::Mic), voice.captures()), (0, 1), "a second capture of the microphone");
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");

    // As loud as the threshold, the conversion's microphone is the user speaking: the proxy yields.
    ui.ok("/set/data/mic_threshold", Some(json!(300)));
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy yields to the user's voice in the conversion", || status()["proxy_state"] == "yielded");
    assert_eq!((capture.running(Source::Mic), voice.captures()), (0, 1), "a second capture of the microphone");
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");

    // Also while the microphone is recognised, which says nothing here: the conversion is heard.
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    eventually("the microphone is recognised", || capture.running(Source::Mic) == 1);
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy yields to the conversion beside the recognition", || status()["proxy_state"] == "yielded");
    assert_eq!((capture.running(Source::Mic), voice.captures()), (1, 1), "a capture beside the recognition's and the conversion's");
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "mic" })));
    eventually("the recognition lets the microphone go", || capture.running(Source::Mic) == 0);

    // The conversion stopped, the session opens a capture of its own; it lets it go at the end.
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy yields to the conversion", || status()["proxy_state"] == "yielded");
    ui.ok("/run/stop_direct_voice", None);
    eventually("the microphone is watched", || capture.running(Source::Mic) == 1);
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");
    eventually("the microphone is let go", || capture.running(Source::Mic) == 0);
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    ui.stop();
}

#[test]
fn turning_the_feature_off_ends_the_open_session() {
    let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let voice = FakeVoice::new();
    let tts = FakeTts::speechcpp(0.3);
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent.clone()));
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(consent))), "talk_already_running");
    // A setting it was started with ends it.
    ui.ok("/set/data/talk_ai_proxy_model", Some(json!("another")));
    eventually("a new setting ends the session", || status()["phase"] == "idle");
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent));
    eventually("the proxy listens again", || status()["proxy_state"] == "listening");
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_proxy": false })));
    eventually("turning the feature off ends the session", || status()["phase"] == "idle");
    assert_eq!(error_code(&ui.request("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": 1 })))), "talk_proxy_disabled");
    // Listening that stops for good fails a session.
    ui.ok("/set/data/experimental_features", Some(on()));
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent));
    eventually("the proxy listens once more", || status()["proxy_state"] == "listening");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    // It waits a few seconds first: a restart of the recognition passes.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while status()["phase"] != "failed" {
        assert!(std::time::Instant::now() < deadline, "a session without listening did not fail: {}", status());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(status()["error"], "talk_proxy_listening_failed");
    ui.stop();
}

/// #1516, #1561: a hum on the listening device, louder than silence but never as loud as the
/// listening threshold (300), is recognised as words now and then. The proxy does not take such
/// a final, even one that says the user's name: the core tells it how long the final's sound
/// lasted, and the proxy wants 350 ms of voice. The listening captions are not judged: the final
/// is shown and processed as before. Speech after it is answered.
#[test]
fn noise_the_listening_recognition_wrote_words_for_does_not_reach_the_proxy() {
    let engine = Engine::start(r#"{"action":"reply","text":"みおは今、席を外しています。"}"#);
    let asr = FakeAsr::start();
    // An utterance after 50 blocks of sound (1 s), placed in the audio as speech.cpp places them.
    asr.behaviour.realtime_after.store(50, Ordering::SeqCst);
    asr.behaviour.realtime_hears_sound.store(true, Ordering::SeqCst);
    asr.behaviour.realtime_places.store(true, Ordering::SeqCst);
    *asr.behaviour.text.lock().unwrap() = "みお、いる？".into();
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Speaker, Some("alsa.out"));
    // The fake's tone is at half the device's rate: at 16 kHz the rate conversions keep about a
    // quarter of it (a hum of 600 arrives at about 150, speech of 3000 at about 780).
    capture.set_format(Source::Speaker, 16000, 1);
    let voice = FakeVoice::new();
    let tts = FakeTts::speechcpp(0.3);
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent));
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");

    // The hum's final is shown and settled as the captions settle any final: it is not judged.
    let mark = ui.lines().len();
    capture.hear(Source::Speaker, &[Sound { level: 600, duration: Duration::from_millis(1200) }]);
    let caption = |state: &str| {
        ui.wait_from(mark, state, |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == state)["result"].clone()
    };
    assert_eq!(caption("final")["text"], "みお、いる？", "the hum's final is shown");
    let outcome = caption("outcome");
    assert_ne!(outcome["reason"], "quiet", "the listening captions are not judged: {outcome}");
    // A final the proxy took would be asked about after its pause (1 s): nothing is.
    std::thread::sleep(Duration::from_secs(2));
    assert!(engine.bodies.lock().unwrap().is_empty(), "the hum reached the engine");
    let transcript = || ui.ok("/get/data/talk_ai_proxy_transcript", None);
    assert_eq!((transcript()["entries"].clone(), transcript()["silent"].clone()), (json!([]), json!(0)), "the hum was taken as a turn");
    assert_eq!(status()["proxy_state"], "listening");

    // Speech is heard and answered.
    capture.hear(Source::Speaker, &[speech(1500)]);
    eventually("the engine is asked", || !engine.bodies.lock().unwrap().is_empty());
    eventually("the speech is in the transcript", || transcript()["entries"][0]["role"] == "heard");
    assert!(transcript()["entries"][0]["text"].as_str().unwrap().contains("みお、いる？"));
    ui.ok("/set/disable/talk_ai_proxy", None);
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    ui.stop();
}

/// The avatar parameter `ASTAROT/Proxy` the OSC link sent to `socket` within `wait`, if any. The
/// link's other parameters are passed over.
fn proxy_parameter(socket: &std::net::UdpSocket, wait: Duration) -> Option<bool> {
    use astarot_adapters::osc::{OscArg, decode_packet};
    socket.set_read_timeout(Some(wait)).unwrap();
    let mut buffer = [0u8; 4096];
    loop {
        let (size, _) = socket.recv_from(&mut buffer).ok()?;
        for message in decode_packet(&buffer[..size]).unwrap() {
            if let ("/avatar/parameters/ASTAROT/Proxy", Some(OscArg::Bool(on))) = (message.address.as_str(), message.args.first()) {
                return Some(*on);
            }
        }
    }
}

/// The values the link sent to the parameters `names` (a bool each): the first `count` within
/// five seconds, then any more within `quiet`, so that a value sent twice shows. The link's other
/// parameters are passed over.
fn badge_values(socket: &std::net::UdpSocket, names: &[&str], count: usize, quiet: Duration) -> Vec<(String, bool)> {
    use astarot_adapters::osc::{OscArg, decode_packet};
    let mut values = Vec::new();
    let mut deadline = Instant::now() + Duration::from_secs(5);
    let mut buffer = [0u8; 4096];
    loop {
        let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { return values };
        socket.set_read_timeout(Some(left)).unwrap();
        let Ok((size, _)) = socket.recv_from(&mut buffer) else { return values };
        for message in decode_packet(&buffer[..size]).unwrap() {
            let name = message.address.strip_prefix("/avatar/parameters/").filter(|name| names.contains(name));
            if let (Some(name), Some(OscArg::Bool(on))) = (name, message.args.first()) {
                values.push((name.to_string(), *on));
                if values.len() == count {
                    deadline = Instant::now() + quiet;
                }
            }
        }
    }
}

/// A run for the avatar link's badge (#1566): the proxy hears the speaker and answers into the
/// virtual microphone, and VRChat's OSC port is a socket on a loopback address of its own.
struct BadgeRun {
    ui: Ui,
    /// VRChat's OSC port.
    vrchat: std::net::UdpSocket,
    opened: common::fake_osc::Opened,
    engine: Engine,
    // What the run hears and speaks through, kept until it ends.
    _asr: FakeAsr,
    _capture: FakeCapture,
    _voice: FakeVoice,
    _tts: FakeTts,
}

impl BadgeRun {
    /// The run, ready to start a proxy session: text to speech on and the speaker heard.
    fn start() -> BadgeRun {
        let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
        let asr = FakeAsr::start();
        asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
        capture.set_default(Source::Speaker, Some("alsa.out"));
        let voice = FakeVoice::new();
        let tts = FakeTts::speechcpp(0.3);
        let vrchat = std::net::UdpSocket::bind(("127.0.0.2", 0)).unwrap();
        let saved = json!({
            "EXPERIMENTAL_FEATURES": on(),
            "OSC_IP_ADDRESS": "127.0.0.2",
            "OSC_PORT": vrchat.local_addr().unwrap().port(),
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true },
                "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            },
            "TALK_AI_PROXY_NAMES": ["みお"],
            "TALK_AI_PROXY_BACKEND": "local",
            "TALK_AI_PROXY_LOCAL_URL": engine.base,
            "TALK_AI_PROXY_MODEL": "stand-in",
            "TALK_AI_PROXY_NOTICE_ACK": 1,
        });
        let (open_osc, opened) = common::fake_osc::factory(false);
        let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
        setup.services.voice = voice.platform();
        setup.services.transcription.capture = capture.factory();
        setup.services.adapters.osc = open_osc;
        let ui = Ui::with(setup);
        ui.ready();
        // Receiving is set up on its own thread at start-up; it says so when it is done.
        ui.wait_endpoint(0, "/run/enable_osc_query");
        ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
        let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
        ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
        ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
        eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
        BadgeRun { ui, vrchat, opened, engine, _asr: asr, _capture: capture, _voice: voice, _tts: tts }
    }

    fn status(&self) -> Value {
        self.ui.ok("/get/data/talk_ai_status", None)
    }

    /// Starts a proxy session to the stand-in engine and waits until it listens.
    fn start_proxy(&self) {
        let consent = json!({ "backend": "local", "destination": self.engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
        self.ui.ok("/set/enable/talk_ai_proxy", Some(consent));
        eventually("the proxy listens", || self.status()["proxy_state"] == "listening");
    }
}

/// #1566, decided in PR #1649 (★1 (b), ★2 (a)): the badge is a part of the avatar link (#382), with
/// its own switch, on by default, and its own name. It goes only while the link is on.
#[test]
fn the_avatar_link_shows_the_proxy_while_it_answers() {
    let run = BadgeRun::start();
    let (ui, vrchat) = (&run.ui, &run.vrchat);
    assert_eq!(ui.ok("/get/data/avatar_parameters", None)["proxy"], true, "the badge's switch starts on");

    // The avatar link is off (its default): nothing goes, and the proxy works the same.
    run.start_proxy();
    assert_eq!(proxy_parameter(vrchat, Duration::from_millis(1000)), None, "nothing while the link is off");

    // The link turned on while the proxy answers for the user: the badge shows.
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": true })));
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(true), "the badge shows while the proxy is on");
    // A new avatar starts from its defaults: the badge goes again.
    run.opened.last().vrchat_sends("/avatar/change", Vec::new());
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(true), "sent again after the avatar changed");
    ui.ok("/set/disable/talk_ai_proxy", None);
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(false), "cleared when it ends");
    eventually("the session ends", || run.status()["phase"] == "idle");
    assert_eq!(proxy_parameter(vrchat, Duration::from_millis(500)), None, "cleared only once");

    // The badge's switch off: what it had sent is reset once, and a session sends nothing.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "proxy": false })));
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(false), "the part's reset");
    run.start_proxy();
    assert_eq!(proxy_parameter(vrchat, Duration::from_millis(1500)), None);
    ui.ok("/set/disable/talk_ai_proxy", None);
    run.ui.stop();
}

/// #1566: while the proxy answers for the user, the badge goes back to false once whenever it can
/// no longer show it: its name changes, the avatar link is turned off, the proxy's experimental
/// feature is turned off or the app quits. Otherwise the avatar would keep saying that an AI
/// answers after it has stopped.
#[test]
fn the_badge_goes_back_when_it_can_no_longer_show_the_proxy() {
    let run = BadgeRun::start();
    let ui = &run.ui;
    let sent = |names: &[&str], count: usize| badge_values(&run.vrchat, names, count, Duration::from_millis(500));
    let value = |name: &str, on: bool| (name.to_string(), on);
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": true })));
    assert_eq!(sent(&["ASTAROT/Proxy"], 1), [value("ASTAROT/Proxy", false)], "off while no proxy answers");
    run.start_proxy();
    assert_eq!(sent(&["ASTAROT/Proxy"], 1), [value("ASTAROT/Proxy", true)]);

    // A new name while it shows: the new name shows it, and the old one goes back once.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "proxy": "Badge/AI" } })));
    assert_eq!(sent(&["ASTAROT/Proxy", "Badge/AI"], 2), [value("Badge/AI", true), value("ASTAROT/Proxy", false)], "renamed");

    // The link turned off while it shows, then on again.
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": false })));
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", false)], "the link off");
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": true })));
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", true)], "the link on again");

    // The proxy's experimental feature turned off ends the session (#1563).
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_proxy": false })));
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", false)], "the proxy's feature off");
    eventually("the session ends", || run.status()["phase"] == "idle");

    // The app quits while it shows: the badge goes back before OSC closes. The session ends
    // first, so the link may send false for that and again as it stops: once or twice, never
    // more, and never true.
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_proxy": true })));
    run.start_proxy();
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", true)], "a new session");
    ui.ok("/run/shutdown", None);
    let quit = sent(&["Badge/AI"], 1);
    assert!(matches!(quit.len(), 1 | 2) && quit.iter().all(|(_, on)| !on), "the app quit: {quit:?}");
    run.ui.stop();
}
