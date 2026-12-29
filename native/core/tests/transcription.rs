//! Speech recognition through the recorder (#278): the microphone and speaker switches with the
//! cloud engines, the volume meters, recognition errors, a lost device, mic mute
//! sync, the engines' keys and the start-up check, and shutdown.
//!
//! The behaviours are those of `src-python/test/test_controller_transcription_*.py`,
//! `test_model_audio_session*.py`, [`test_transcription_providers.py`],
//! [`test_credential_commits.py`] (recognition) and the transcription parts of
//! [`test_endpoints.py`]. Devices are `common::fake_capture` (PCM paced like a device at 48 and
//! 44.1 kHz) and `common::fake_audio`; the engines are `common::fake_asr` on 127.0.0.1.
//!
//! [`test_transcription_providers.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_transcription_providers.py
//! [`test_credential_commits.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_credential_commits.py
//! [`test_endpoints.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_endpoints.py

mod common;

use common::fake_asr::{FakeAsr, KEY};
use common::fake_audio::{FakeAudio, windows};
use common::fake_capture::{FakeCapture, quiet, speech};
use common::net::eventually;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::net::UdpSocket;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use astarot_adapters::osc::{OscArg, PARAMETER_MUTE_SELF, decode_packet};
use astarot_audio_routing::manager::Topology;
use astarot_core::config::Platform;
use astarot_transcription::capture::Source;

const VRCHAT: &str = "127.0.0.1";

struct Run {
    ui: Ui,
    capture: FakeCapture,
    asr: FakeAsr,
    audio: FakeAudio,
    chatbox: UdpSocket,
    osc: common::fake_osc::Opened,
}

fn devices() -> astarot_audio_routing::snapshot::RawLists {
    windows(&[("Mic A", "{a}"), ("Mic B", "{b}")], Some("{a}"), &[("Speakers", "{s}"), ("Headphones", "{h}")], Some("{s}"))
}

fn start(saved: Value) -> Run {
    start_with(saved, devices())
}

fn start_with(saved: Value, lists: astarot_audio_routing::snapshot::RawLists) -> Run {
    start_waiting(saved, lists, astarot_transcription::recorder::STOP_WAIT)
}

/// [`start_with`], with `stop_wait` for how long turning a recorder off waits for its engine.
///
/// The user has turned "Send message to VRChat" on, unless `saved` says otherwise: what stays off
/// the chatbox in these tests is held back by something else. [`start_as_saved`] leaves the switch
/// as a new install has it.
fn start_waiting(mut saved: Value, lists: astarot_audio_routing::snapshot::RawLists, stop_wait: Duration) -> Run {
    if saved.get("SEND_MESSAGE_TO_VRC").is_none() {
        saved["SEND_MESSAGE_TO_VRC"] = json!(true);
    }
    start_as_saved(saved, lists, stop_wait)
}

/// As [`start_waiting`], with nothing added to `saved` about sending to the chatbox.
fn start_as_saved(saved: Value, lists: astarot_audio_routing::snapshot::RawLists, stop_wait: Duration) -> Run {
    let asr = FakeAsr::start();
    let capture = FakeCapture::new();
    let audio = FakeAudio::with(lists);
    let chatbox = UdpSocket::bind((VRCHAT, 0)).unwrap();
    let mut saved = saved;
    saved["OSC_IP_ADDRESS"] = json!(VRCHAT);
    saved["OSC_PORT"] = json!(chatbox.local_addr().unwrap().port());
    let (osc, opened) = common::fake_osc::factory(false);
    let services = Setup::default().services.with(|s| {
        s.adapters.osc = osc;
        s.audio = audio.platform();
        s.transcription.capture = capture.factory();
        s.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at(&asr.base());
        s.transcription.recorder_stop_wait = stop_wait;
    });
    let ui = Ui::with(Setup { saved: Some(saved), services, platform: Platform::Windows, ..Setup::default() });
    ui.ready();
    Run { ui, capture, asr, audio, chatbox, osc: opened }
}

impl Run {
    fn chatbox_text(&self, wait: Duration) -> Option<String> {
        self.chatbox.set_read_timeout(Some(wait)).unwrap();
        let mut buffer = [0u8; 4096];
        loop {
            let (size, _) = self.chatbox.recv_from(&mut buffer).ok()?;
            for message in decode_packet(&buffer[..size]).unwrap() {
                if let ("/chatbox/input", Some(OscArg::String(text))) = (message.address.as_str(), message.args.first()) {
                    return Some(text.clone());
                }
            }
        }
    }

    fn process_log(&self) -> String {
        self.ui.flush_log();
        std::fs::read_to_string(self.ui.dir.join("logs").join("process.log")).unwrap_or_default()
    }

    /// The UI line on `endpoint` after `mark`, waiting for it.
    fn heard(&self, mark: usize, endpoint: &str) -> Value {
        self.ui.wait_endpoint(mark, endpoint)
    }
}

/// A cloud engine the fake serves: OpenAI's Whisper API with a key it accepts.
fn cloud() -> Value {
    json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "OpenAI_Whisper",
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": null, "OpenAI_Whisper": KEY, "Custom_Whisper": null, "Deepgram": null },
    })
}

/// [`cloud`] with more saved settings.
fn cloud_and(extra: Value) -> Value {
    let mut saved = cloud();
    for (key, value) in extra.as_object().unwrap() {
        saved[key] = value.clone();
    }
    saved
}

#[test]
fn a_switch_needs_an_engine_and_a_device() {
    let run = start(json!({ "SELECTED_TRANSCRIPTION_ENGINE": null }));
    let answer = run.ui.request("/set/enable/transcription_send", None);
    assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "TRANSCRIPTION_ENGINE_NOT_SELECTED"));
    assert_eq!(answer["result"]["data"], false);
    run.ui.stop();

    // No device to open: the switch is turned off again and the UI hears why.
    let run = start_with(cloud(), astarot_audio_routing::snapshot::RawLists::none());
    let mark = run.ui.send("/set/enable/transcription_receive", None);
    assert_eq!(run.ui.wait_endpoint(mark, "/set/enable/transcription_receive")["result"], false);
    assert_eq!(run.ui.on(mark, "/set/disable/transcription_receive")[0]["result"], false);
    assert_eq!(error_code(&run.heard(mark, "/run/error_device")), "DEVICE_NO_SPEAKER");
    assert_eq!(run.capture.opened(), vec![]);
    // The microphone's recognition alone is turned off again without a device notice, as in
    // Python (decision 15 (2)); its volume meter tells it (the test below).
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(run.ui.wait_endpoint(mark, "/set/enable/transcription_send")["result"], false);
    assert_eq!(run.ui.on(mark, "/set/disable/transcription_send")[0]["result"], false);
    std::thread::sleep(Duration::from_millis(300));
    assert!(run.ui.on(mark, "/run/error_device").is_empty(), "the microphone's recognition told a missing device");
    run.ui.stop();
}

// CT-30 (docs/spec/contracts.md): recognised text stays out of the diagnostic log.
#[test]
fn a_recognised_utterance_reaches_the_ui_the_chatbox_and_the_log_but_not_the_diagnostics() {
    let run = start(cloud_and(json!({ "LOGGER_FEATURE": true })));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    assert_eq!(run.capture.opened(), vec![(Source::Mic, "{a}".to_string())], "the chosen microphone, by its endpoint");
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[quiet(200), speech(900), quiet(1200)]);
    let message = run.heard(mark, "/run/transcription_send_mic_message");
    assert_eq!(message["result"]["original"]["message"], "こんにちは");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    // The request named the model the start-up check chose and the language of the own slot.
    let fields = run.asr.fields.lock().unwrap().clone();
    assert!(fields.iter().any(|f| f == "model=distil-whisper&language=ja&response_format=verbose_json"), "{fields:?}");
    assert!(run.asr.requested("POST /openai/v1/audio/transcriptions") >= 1);
    // The message has gone everywhere once the flow panel has its trace; turned off before that,
    // what was still being delivered is revoked and never counted.
    run.ui.wait_from(mark, "the flow panel's trace", |l| l["endpoint"] == "/run/io_trace" && l["result"]["input"] == "voice");

    // Off: the capture stops and nothing more is delivered.
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.ui.ok("/get/data/mic_word_filter", None), json!([]));
    // Decision 15 (`utterance_diagnostics`): a quick utterance writes no line of its own; its
    // timings are counted and written, without the text, when recognition stops. A message
    // whose count comes just after the stop is written when the transcriber ends: the parts may
    // be in two summaries.
    let summaries = || -> String {
        run.process_log().lines().filter(|line| line.contains("[utterance-summary][mic] reason=stop")).collect::<Vec<_>>().join("\n")
    };
    eventually("the message is counted", || summaries().contains("message="));
    let summary = summaries();
    for part in ["asr_success=", "audio_chunk=", "message=", "asr_ms(n=", "queue_ms(n=", "total_ms(n="] {
        assert!(summary.contains(part), "{part} in {summary}");
    }
    let log = run.process_log();
    assert!(!log.contains("[latency][mic]") && !log.contains("[ASR-stats]"), "{log}");
    assert!(!log.contains("こんにちは"), "recognised text reached process.log");
    run.ui.stop();
}

// CT-18 (docs/spec/contracts.md): the settings screen's Start turns `transcription_send` on and
// asks for nothing else, so "Send message to VRChat" is what stands between a new install and the
// chatbox. It starts off.
#[test]
fn starting_recognition_on_a_new_install_sends_nothing_to_the_chatbox_until_sending_is_turned_on() {
    let run = start_as_saved(cloud(), devices(), astarot_transcription::recorder::STOP_WAIT);
    assert_eq!(run.ui.ok("/get/data/send_message_to_vrc", None), false);
    // The routes under the switch are on, as a new install has them: the switch alone holds.
    assert_eq!(run.ui.ok("/get/data/route_switches", None)["mic_chatbox"], json!({ "on": true, "translate": true }));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[quiet(200), speech(900), quiet(1200)]);
    // The line is shown, and its row says a setting kept it from VRChat.
    assert_eq!(run.heard(mark, "/run/transcription_send_mic_message")["result"], json!({
        "original": { "message": "こんにちは", "transliteration": [] }, "translations": [], "delivery_reason": "vrchat_off", "desktop_caption": false,
    }));
    run.ui.wait_from(mark, "the flow panel's trace", |l| l["endpoint"] == "/run/io_trace" && l["result"]["input"] == "voice");

    // The user turns sending on. The first text the chatbox gets is the line heard after that:
    // the one before it was never sent.
    assert_eq!(run.ui.ok("/set/enable/send_message_to_vrc", None), true);
    *run.asr.behaviour.text.lock().unwrap() = "おはよう".into();
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[quiet(200), speech(900), quiet(1200)]);
    let message = run.heard(mark, "/run/transcription_send_mic_message")["result"].clone();
    assert_eq!(message["original"]["message"], "おはよう");
    assert!(message.get("delivery_reason").is_none(), "{message}");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("おはよう"));
    run.ui.stop();
}

#[test]
fn a_recognised_utterance_waits_for_the_message_box_while_lines_are_checked_before_they_are_sent() {
    // #1622: the recorder's line goes to the UI as a row that says it waits in the message box,
    // untranslated, and nowhere else. The speaker is not held.
    let run = start(cloud_and(json!({ "MIC_CONFIRM_BEFORE_SEND": true, "LOGGER_FEATURE": true })));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[quiet(200), speech(900), quiet(1200)]);
    let message = run.heard(mark, "/run/transcription_send_mic_message")["result"].clone();
    assert_eq!(message, json!({
        "original": { "message": "こんにちは", "transliteration": [] }, "translations": [], "delivery_reason": "held",
    }));
    assert_eq!(run.chatbox_text(Duration::from_millis(500)), None, "a held line reached the chatbox");
    assert!(run.ui.on(mark, "/run/io_trace").is_empty(), "a held line went on through the outputs");
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);

    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Speaker, &[quiet(200), speech(900), quiet(1200)]);
    let received = run.heard(mark, "/run/transcription_receive_speaker_message")["result"].clone();
    assert_eq!(received["original"]["message"], "こんにちは");
    assert!(received.get("delivery_reason").is_none(), "{received}");
    run.ui.stop();
}

#[test]
fn an_utterance_the_engine_did_not_understand_is_written_at_once_without_text() {
    // `test_no_match_and_provider_failure_remain_visible` (decision 15): a call that heard
    // nothing is not left to the summary.
    let run = start(cloud());
    *run.asr.behaviour.text.lock().unwrap() = String::new();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.capture.hear(Source::Mic, &[quiet(200), speech(900), quiet(1200)]);
    eventually("the no-match line", || run.process_log().contains("[ASR-stats][mic][OpenAI_Whisper] this_call=failure attempts=1 successes=0 rate=0.0% asr="));
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    let log = run.process_log();
    let summary = log.lines().find(|line| line.contains("[utterance-summary][mic] reason=stop")).expect("the summary at the stop");
    assert!(summary.contains("asr_failure=") && !summary.contains("asr_success="), "{summary}");
    run.ui.stop();
}

#[test]
fn turning_recognition_off_waits_for_the_engine_and_drops_what_it_answers() {
    // Decision 15 (1): `_stop` joined the transcript thread for up to 15 s.
    let run = start(cloud());
    *run.asr.behaviour.transcription_hold.lock().unwrap() = Duration::from_millis(1500);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[quiet(200), speech(900), quiet(1200)]);
    eventually("the request reached the engine", || run.asr.requested("POST /openai/v1/audio/transcriptions") == 1);
    let asked = Instant::now();
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    let waited = asked.elapsed();
    assert!(waited >= Duration::from_millis(1200), "the switch answered before the engine: {waited:?}");
    assert_eq!(run.capture.running(Source::Mic), 0, "the capture stopped before the wait");
    std::thread::sleep(Duration::from_millis(300));
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty(), "the answer after the switch went off was shown");
    assert!(run.chatbox_text(Duration::from_millis(200)).is_none(), "the answer after the switch went off was sent");
    run.ui.stop();
}

#[test]
fn a_request_that_outlasts_the_wait_keeps_realtime_off_that_source_until_it_ends() {
    // `stop_for_handoff` stayed false while a transcript thread that outlasted its wait ran.
    let run = start_waiting(cloud(), devices(), Duration::from_millis(200));
    // The realtime server is the same fake as the engine.
    run.ui.ok(
        "/set/data/realtime_asr_settings",
        Some(json!({
            "version": 1, "server": "external", "start_server": true, "base_url": run.asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        })),
    );
    run.capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    run.capture.set_default(Source::Mic, Some("alsa.mic"));
    let hold = Duration::from_millis(2500);
    *run.asr.behaviour.transcription_hold.lock().unwrap() = hold;
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[quiet(200), speech(900), quiet(1200)]);
    eventually("the request reached the engine", || run.asr.requested("POST /openai/v1/audio/transcriptions") == 1);
    let asked = Instant::now();

    let answer = run.ui.request("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(answer["result"]["error_code"], "realtime_legacy_stop_failed", "{answer}");
    assert!(asked.elapsed() < hold, "the start waited for the request: {:?}", asked.elapsed());
    assert!(run.process_log().contains("mic: an engine request did not end within the stop's wait"));

    // Once the request ends, the source can be handed over; its answer is dropped, and its
    // time is written then.
    std::thread::sleep(hold.saturating_sub(asked.elapsed()) + Duration::from_millis(300));
    eventually("the late summary", || {
        run.process_log().lines().filter(|line| line.contains("[utterance-summary][mic] reason=stop") && line.contains("asr_success=1")).count() == 1
    });
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(state["mic"]["requested"], true, "{state}");
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty(), "the late answer was shown");
    run.ui.stop();
}

#[test]
fn the_speaker_is_heard_through_a_whisper_api_at_44_1_khz() {
    let run = start(json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "Groq_Whisper",
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": KEY, "OpenAI_Whisper": null, "Custom_Whisper": null, "Deepgram": null },
    }));
    // The start-up check listed the transcription models of the key and chose one.
    assert_eq!(run.ui.ok("/get/data/selectable_groq_whisper_model_list", None), json!(["distil-whisper", "whisper-large-v3"]));
    run.capture.set_format(Source::Speaker, 44100, 2);
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Speaker, &[speech(1000), quiet(1500)]);
    let message = run.heard(mark, "/run/transcription_receive_speaker_message");
    // The noise segment below the thresholds was left out.
    assert_eq!(message["result"]["original"]["message"], "こんにちは");
    let fields = run.asr.fields.lock().unwrap().clone();
    // One target language (the default English): the request names it.
    assert!(fields.iter().any(|f| f == "model=distil-whisper&language=en&response_format=verbose_json"), "{fields:?}");
    assert!(run.chatbox_text(Duration::from_millis(500)).is_none(), "received messages stay off the chatbox by default");
    // What was heard is timed too, from the start of its recognition. That it did not go to the
    // chatbox is what the user expects, and is not told.
    let trace = run.ui.wait_from(mark, "the line's times", |l| l["endpoint"] == "/run/io_trace")["result"].clone();
    assert_eq!((trace["input"].as_str(), trace["origin"].as_str(), trace["text"].as_str()), (Some("speaker"), Some("recognition"), Some("こんにちは")));
    assert!(trace["stages"]["recognition"].is_u64() && trace["stages"]["deliver"].is_u64(), "{trace}");
    assert_eq!(trace["outputs"], json!({}), "{trace}");
    assert!(!run.process_log().contains("こんにちは"), "recognised text reached process.log");
    run.ui.stop();
}

#[test]
fn the_volume_meter_reports_levels_and_needs_a_device() {
    let run = start(cloud());
    run.capture.hear(Source::Mic, &[speech(300)]);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/check_mic_threshold", None), true);
    eventually("a loud level", || run.ui.on(mark, "/run/check_mic_volume").iter().any(|l| l["result"].as_u64() == Some(3000)));
    assert_eq!(run.ui.ok("/set/disable/check_mic_threshold", None), false);
    eventually("the meter's capture stopped", || run.capture.running(Source::Mic) == 0);
    // The meter and recognition share one capture of the device.
    assert_eq!(run.ui.ok("/set/enable/check_speaker_threshold", None), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    assert_eq!(run.capture.running(Source::Speaker), 1);
    run.ui.ok("/set/disable/transcription_receive", None);
    assert_eq!(run.capture.running(Source::Speaker), 1, "the meter keeps listening");
    run.ui.stop();

    let run = start_with(cloud(), astarot_audio_routing::snapshot::RawLists::none());
    let mark = run.ui.send("/set/enable/check_mic_threshold", None);
    assert_eq!(run.ui.wait_endpoint(mark, "/set/enable/check_mic_threshold")["result"], false);
    assert_eq!(error_code(&run.heard(mark, "/run/error_device")), "DEVICE_NO_MIC");
    run.ui.stop();
}

#[test]
fn turning_mic_input_off_leaves_the_volume_meter_reporting() {
    // RR-01 (#1999): turning Mic input off cuts off what its recorder hands in at once, before it
    // waits for the source. The volume meter shares that recorder, and still reports levels after
    // the off, whether Mic input was on or already off: Talk AI turns it off each time it takes the
    // microphone.
    for recognising in [true, false] {
        let run = start(cloud());
        assert_eq!(run.ui.ok("/set/enable/check_mic_threshold", None), true);
        if recognising {
            assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        }
        assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
        let mark = run.ui.lines().len();
        run.capture.hear(Source::Mic, &[speech(300)]);
        eventually("a loud level after the off", || {
            run.ui.on(mark, "/run/check_mic_volume").iter().any(|l| l["result"].as_u64() == Some(3000))
        });
        run.ui.stop();
    }
}

#[test]
fn mic_input_reports_how_loud_the_recorder_hears_the_microphone() {
    // #1622: Mic input's meter on the recorder, as realtime captions report theirs (#1516): the
    // loudest audio of the last half second, on the volume meter's scale, while it recognises.
    let run = start(cloud());
    let levels = || run.ui.ok("/get/data/recorder_level", None);
    assert_eq!(levels(), json!({ "mic": null, "speaker": null }));
    // The volume meter alone recognises nothing: no level here, the meter has its own.
    assert_eq!(run.ui.ok("/set/enable/check_mic_threshold", None), true);
    assert_eq!(levels()["mic"], Value::Null);
    assert_eq!(run.ui.ok("/set/disable/check_mic_threshold", None), false);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    assert_eq!(levels()["mic"], 0, "nothing heard yet");
    run.capture.hear(Source::Mic, &[speech(900), quiet(1200)]);
    eventually("the speech's level", || levels()["mic"] == 3000);
    eventually("quiet again", || levels()["mic"] == 0);
    assert_eq!(levels()["speaker"], Value::Null);
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    assert_eq!(levels(), json!({ "mic": null, "speaker": null }));
    run.ui.stop();
}

#[test]
fn changing_the_engine_stops_the_recorder_that_used_the_old_one() {
    // #394: the recorder kept sending to the engine it started with.
    let run = start(json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "Groq_Whisper",
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": KEY, "OpenAI_Whisper": KEY, "Custom_Whisper": null, "Deepgram": null },
    }));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/data/selected_transcription_engine", Some(json!("OpenAI_Whisper"))), "OpenAI_Whisper");
    assert_eq!(run.heard(mark, "/set/disable/transcription_send")["result"], false);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    // The speaker was off: it stays off and says nothing.
    assert!(run.ui.on(mark, "/set/disable/transcription_receive").is_empty());

    // On again: the newly selected engine hears it.
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(900), quiet(1200)]);
    run.heard(mark, "/run/transcription_send_mic_message");
    assert!(run.asr.requested("POST /openai/") >= 1);
    assert_eq!(run.asr.requested("POST /groq/"), 0, "nothing went to the engine no longer selected");

    // Choosing the same engine again leaves recognition running.
    let mark = run.ui.lines().len();
    run.ui.ok("/set/data/selected_transcription_engine", Some(json!("OpenAI_Whisper")));
    assert_eq!(run.capture.running(Source::Mic), 1);
    assert!(run.ui.on(mark, "/set/disable/transcription_send").is_empty());
    run.ui.stop();
}

#[test]
fn a_value_that_is_not_an_engine_is_refused_and_recognition_goes_on() {
    // Python's setter raised and the request answered 500; the spec refuses the value.
    let run = start(cloud());
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    for value in [json!("Whisper"), json!("unknown"), json!(""), json!(1), Value::Null] {
        let answer = run.ui.request("/set/data/selected_transcription_engine", Some(value.clone()));
        assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "VALIDATION_CONFIG_VALUE_INVALID"), "{value}");
        assert_eq!(answer["result"]["data"], "OpenAI_Whisper", "{value}");
    }
    assert!(run.ui.on(mark, "/set/disable/transcription_send").is_empty(), "the switch stays on");
    assert_eq!(run.capture.running(Source::Mic), 1);
    run.capture.hear(Source::Mic, &[speech(900), quiet(1200)]);
    assert_eq!(run.heard(mark, "/run/transcription_send_mic_message")["result"]["original"]["message"], "こんにちは");
    run.ui.stop();
}

#[test]
fn a_failing_engine_turns_recognition_off_with_its_code() {
    let run = start(cloud_and(json!({ "ENABLE_CHECK_ENERGY_SEND": false })));
    run.asr.behaviour.fail.store(true, Ordering::SeqCst);
    assert_eq!(run.ui.ok("/set/enable/check_mic_threshold", None), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(800), quiet(1200)]);
    let error = run.heard(mark, "/run/transcription_recognition_error")["result"].clone();
    assert_eq!(
        error,
        json!({
            "text": "", "language": null, "recognition_error": true, "error_code": "ASR_ERROR", "stage": "asr",
            "source": "mic", "message": "Speech recognition failed", "recoverable": false,
            // The engine answered 500: the UI says why, the code stays Python's.
            "cause": "TRANSCRIPTION_API_SERVER_ERROR",
        })
    );
    // Both switches went off first, the meter at zero.
    assert_eq!(run.ui.on(mark, "/set/disable/transcription_send")[0]["result"], false);
    assert_eq!(run.ui.on(mark, "/set/disable/check_mic_threshold")[0]["result"], false);
    assert_eq!(run.ui.on(mark, "/run/check_mic_volume").last().unwrap()["result"], 0);
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty());
    run.ui.stop();
}

#[test]
fn an_unusable_engine_is_refused_before_the_device_opens() {
    // A custom server whose address is not usable.
    let run = start(json!({ "SELECTED_TRANSCRIPTION_ENGINE": "Custom_Whisper", "TRANSCRIPTION_CUSTOM_URL": "" }));
    let mark = run.ui.send("/set/enable/transcription_send", None);
    let answer = run.ui.wait_from(mark, "the answer", |l| l["endpoint"] == "/set/enable/transcription_send" && l["status"] == 200);
    assert_eq!(answer["result"], false);
    let notice = run.ui.wait_from(mark, "the engine error", |l| l["endpoint"] == "/set/enable/transcription_send" && l["status"] == 400);
    assert_eq!((error_code(&notice), notice["result"]["data"].clone()), ("TRANSCRIPTION_ENGINE_UNAVAILABLE", json!(false)));
    assert!(run.capture.opened().is_empty());
    run.ui.stop();
}

#[test]
fn a_lost_device_moves_the_capture_to_another_or_stops_it() {
    let run = start(cloud());
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let mark = run.ui.lines().len();
    // Mic A is unplugged: its read fails and the list no longer has it.
    run.audio.set(windows(&[("Mic B", "{b}")], Some("{b}"), &[("Speakers", "{s}")], Some("{s}")));
    run.capture.break_device(Source::Mic);
    run.audio.event(Topology::DeviceChanged);
    let switched = run.heard(mark, "/run/audio_device_switched")["result"].clone();
    assert_eq!((switched["old_device"]["name"].clone(), switched["new_device"]["name"].clone()), (json!("Mic A"), json!("Mic B")));
    eventually("the capture moved", || run.capture.opened().last() == Some(&(Source::Mic, "{b}".to_string())));
    assert_eq!(run.ui.ok("/get/data/selected_mic_device", None), "Mic B");

    // The last microphone goes: recognition stops and says why.
    let mark = run.ui.lines().len();
    run.audio.set(windows(&[], None, &[("Speakers", "{s}")], Some("{s}")));
    run.audio.event(Topology::DeviceChanged);
    eventually("the switch went off", || !run.ui.on(mark, "/set/disable/transcription_send").is_empty());
    eventually("the capture stopped", || run.capture.running(Source::Mic) == 0);
    run.ui.stop();
}

#[test]
fn a_read_error_on_a_device_that_is_still_there_stops_recognition() {
    let run = start(cloud());
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    let mark = run.ui.lines().len();
    run.capture.break_device(Source::Speaker);
    let error = run.heard(mark, "/run/transcription_recognition_error")["result"].clone();
    assert_eq!((error["error_code"].clone(), error["stage"].clone(), error["source"].clone()), (json!("AUDIO_READ_ERROR"), json!("recording"), json!("speaker")));
    assert_eq!(run.ui.on(mark, "/set/disable/transcription_receive")[0]["result"], false);
    run.ui.stop();
}

#[test]
fn a_device_that_does_not_open_falls_back_to_another() {
    let run = start(cloud());
    run.capture.refuse("{a}");
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    assert_eq!(run.capture.opened(), vec![(Source::Mic, "{b}".to_string())]);
    let switched = run.heard(mark, "/run/audio_device_switched")["result"].clone();
    assert_eq!(switched["new_device"]["name"], "Mic B");
    run.ui.stop();

    let run = start(cloud());
    run.capture.refuse("{s}");
    run.capture.refuse("{h}");
    let mark = run.ui.send("/set/enable/transcription_receive", None);
    assert_eq!(run.ui.wait_endpoint(mark, "/set/enable/transcription_receive")["result"], false);
    assert_eq!(run.heard(mark, "/run/transcription_recognition_error")["result"]["error_code"], "AUDIO_OPEN_ERROR");
    run.ui.stop();
}

#[test]
fn mute_sync_holds_the_microphone_back_and_losing_it_stops_recognition() {
    let run = start(cloud());
    // Mute sync needs OSCQuery, which starts in the background: wait until it says it runs.
    assert_eq!(run.ui.wait_endpoint(0, "/run/enable_osc_query")["result"]["data"], true);
    assert_eq!(run.ui.ok("/set/enable/vrc_mic_mute_sync", None), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let osc = run.osc.last();
    // Muted in VRChat: nothing heard while it lasts.
    osc.vrchat_sends(PARAMETER_MUTE_SELF, vec![OscArg::Bool(true)]);
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(800), quiet(1500)]);
    std::thread::sleep(Duration::from_millis(2600));
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty(), "held back while muted");
    assert_eq!(run.asr.requested("POST /openai"), 0, "nothing was even sent to the engine");
    // Unmuted (confirmed by OSCQuery): heard again.
    *osc.mute.lock().unwrap() = Some(false);
    osc.vrchat_sends(PARAMETER_MUTE_SELF, vec![OscArg::Bool(false)]);
    std::thread::sleep(Duration::from_millis(300));
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(800), quiet(1500)]);
    run.heard(mark, "/run/transcription_send_mic_message");

    // Mute sync is lost (OSC turned to a remote destination): the microphone stops.
    let mark = run.ui.lines().len();
    run.ui.ok("/set/data/osc_ip_address", Some(json!("127.0.0.3")));
    eventually("the recognition stopped", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.ui.on(mark, "/set/disable/transcription_send")[0]["result"], false);
    run.ui.stop();
}

// RR-03 (#1999): losing mute sync writes Mic input off and leaves the recorder's stop to a thread
// that waits for the source's lock. A start of Mic input that held the lock then, waiting for the
// microphone to open, answered on once it opened; the thread then closed the microphone and told
// nothing, so the switch showed on with nothing recording. The loss now wins over a start under
// way: the start closes what it opened and answers off. Turning Mic input on again after that
// keeps it on, whether that start or the loss's thread takes the lock first.
#[test]
fn a_start_under_way_when_mute_sync_is_lost_answers_off_and_a_start_after_it_stays_on() {
    // With the volume meter on, the start's stop leaves the meter reporting levels.
    for meter in [false, true] {
        let run = start(cloud());
        assert_eq!(run.ui.wait_endpoint(0, "/run/enable_osc_query")["result"]["data"], true);
        assert_eq!(run.ui.ok("/set/enable/vrc_mic_mute_sync", None), true);
        if meter {
            assert_eq!(run.ui.ok("/set/enable/check_mic_threshold", None), true);
        }
        // Mic input starts, and the microphone's open waits, as Windows waits for its permission
        // question to be answered.
        run.capture.hold("{a}");
        let mark = run.ui.send("/set/enable/transcription_send", None);
        eventually("the start waits for the microphone", || run.capture.waiting("{a}"));

        // Mute sync is lost meanwhile (OSC turned to a remote destination).
        let lost = run.ui.lines().len();
        run.ui.ok("/set/data/osc_ip_address", Some(json!("127.0.0.3")));
        assert_eq!(run.ui.on(lost, "/set/disable/transcription_send")[0]["result"], false);
        run.capture.let_go("{a}");
        assert_eq!(
            run.ui.wait_endpoint(mark, "/set/enable/transcription_send")["result"],
            false,
            "the start answered on after mute sync was lost (meter: {meter})"
        );
        if meter {
            assert_eq!(run.capture.running(Source::Mic), 1, "the meter's capture");
            let mark = run.ui.lines().len();
            run.capture.hear(Source::Mic, &[speech(300)]);
            eventually("a loud level after the stop", || {
                run.ui.on(mark, "/run/check_mic_volume").iter().any(|l| l["result"].as_u64() == Some(3000))
            });
        } else {
            assert_eq!(run.capture.running(Source::Mic), 0, "the microphone the start opened stayed open");
        }

        // Turned on again: it stays on and recognizes.
        let mark = run.ui.lines().len();
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        run.capture.hear(Source::Mic, &[speech(800), quiet(1500)]);
        run.heard(mark, "/run/transcription_send_mic_message");
        assert_eq!(run.capture.running(Source::Mic), 1);
        assert!(
            run.ui.on(mark, "/set/disable/transcription_send").is_empty(),
            "the switch was told off after it was turned on again (meter: {meter})"
        );
        run.ui.stop();
    }
}

#[test]
fn keys_are_checked_with_their_service_and_a_refusal_keeps_the_saved_one() {
    let run = start(json!({}));
    let refused = |endpoint: &str, data: Value| {
        let answer = run.ui.request(endpoint, Some(data));
        assert_eq!(answer["status"], 400, "{endpoint}: {answer}");
        (error_code(&answer).to_string(), answer["result"]["data"].clone())
    };
    assert_eq!(refused("/set/data/groq_whisper_auth_key", json!("wrong")), ("TRANSCRIPTION_API_AUTH_FAILED".into(), Value::Null));
    assert_eq!(refused("/set/data/groq_whisper_auth_key", json!("  ")), ("TRANSCRIPTION_API_AUTH_FAILED".into(), Value::Null));

    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/data/groq_whisper_auth_key", Some(json!(format!(" {KEY} ")))), KEY);
    // Only transcription models, sorted, without the diarization one.
    assert_eq!(run.ui.on(mark, "/run/selectable_groq_whisper_model_list")[0]["result"], json!(["distil-whisper", "whisper-large-v3"]));
    assert_eq!(run.ui.on(mark, "/run/selected_groq_whisper_model")[0]["result"], "distil-whisper");
    assert!(run.ui.ok("/get/data/selectable_transcription_engines", None).as_array().unwrap().contains(&json!("Groq_Whisper")));
    // A wrong key now is refused with the saved one to roll back to.
    assert_eq!(refused("/set/data/groq_whisper_auth_key", json!("wrong")), ("TRANSCRIPTION_API_AUTH_FAILED".into(), json!(KEY)));
    assert_eq!(run.ui.ok("/set/data/openai_whisper_auth_key", Some(json!(KEY))), KEY);

    // Deepgram lists its batch models with their languages.
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/data/deepgram_auth_key", Some(json!(KEY))), KEY);
    assert_eq!(run.ui.on(mark, "/run/selectable_deepgram_model_list")[0]["result"], json!(["nova-2", "nova-3"]));
    assert_eq!(refused("/set/data/deepgram_auth_key", json!("wrong")), ("TRANSCRIPTION_API_AUTH_FAILED".into(), json!(KEY)));

    // The custom server: the URL first, then a key for it; or both at once.
    let custom = format!("{}/custom/v1", run.asr.base());
    assert_eq!(refused("/set/data/custom_whisper_auth_key", json!(KEY)), ("TRANSCRIPTION_API_AUTH_FAILED".into(), Value::Null));
    assert_eq!(run.ui.ok("/set/data/custom_whisper_url", Some(json!(custom))), json!(custom));
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/data/custom_whisper_auth_key", Some(json!(KEY))), KEY);
    assert_eq!(run.ui.on(mark, "/run/selectable_custom_whisper_model_list")[0]["result"].as_array().unwrap().len(), 4, "not filtered");
    assert_eq!(
        refused("/set/data/custom_whisper_auth_key_and_url", json!({ "url": "ftp://x", "auth_key": KEY })),
        ("CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID".into(), json!(custom))
    );
    assert_eq!(
        refused("/set/data/custom_whisper_auth_key_and_url", json!({ "url": custom })),
        ("TRANSCRIPTION_API_AUTH_FAILED".into(), json!(KEY))
    );
    assert_eq!(
        refused("/set/data/custom_whisper_auth_key_and_url", json!({ "url": custom, "auth_key": "wrong" })),
        ("TRANSCRIPTION_API_AUTH_FAILED".into(), json!(KEY))
    );
    assert_eq!(
        run.ui.ok("/set/data/custom_whisper_auth_key_and_url", Some(json!({ "url": custom, "auth_key": KEY }))),
        json!({ "url": custom, "auth_key": KEY })
    );
    // No key: the URL changes and the key goes.
    let other = format!("{}/other/v1", run.asr.base());
    assert_eq!(
        run.ui.ok("/set/data/custom_whisper_auth_key_and_url", Some(json!({ "url": other, "auth_key": null }))),
        json!({ "url": other, "auth_key": null })
    );
    assert_eq!(run.ui.ok("/get/data/custom_whisper_auth_key", None), Value::Null);

    run.ui.ok("/run/shutdown", None);
    let file = run.ui.saved();
    assert_eq!(run.ui.kept_key("TRANSCRIPTION_AUTH_KEYS", "Groq_Whisper"), KEY);
    assert_eq!(run.ui.kept_key("TRANSCRIPTION_AUTH_KEYS", "Deepgram"), KEY);
    assert_eq!(file["TRANSCRIPTION_CUSTOM_URL"], json!(other));
    assert!(!run.process_log().contains(KEY), "a key reached the log");
    run.ui.stop();
}

// CT-14 (docs/spec/contracts.md): a saved key alone contacts no service; a chosen engine is contacted.
#[test]
fn the_start_up_asks_only_the_selected_service_and_checks_another_when_it_is_selected() {
    // #457: a saved key alone sends nothing at start-up; a server at a loopback address is
    // still checked.
    let run = start(json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "Deepgram",
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": KEY, "OpenAI_Whisper": "wrong", "Custom_Whisper": KEY, "Deepgram": KEY },
        "TRANSCRIPTION_CUSTOM_URL": "http://127.0.0.1:9/v1",
        "SELECTED_DEEPGRAM_MODEL": "nova-3",
        "SELECTED_OPENAI_WHISPER_MODEL": "whisper-1",
    }));
    let offered = || -> Vec<String> {
        let mut offered: Vec<String> = serde_json::from_value(run.ui.ok("/get/data/selectable_transcription_engines", None)).unwrap();
        offered.sort();
        offered
    };
    assert_eq!(offered(), ["Deepgram", "Groq_Whisper", "OpenAI_Whisper", "SpeechCpp"]);
    assert_eq!(run.ui.ok("/get/data/selected_deepgram_model", None), "nova-3", "a listed choice stays");
    assert!(run.asr.requested("GET /deepgram/v1/auth/token") >= 1);
    assert_eq!(run.asr.requested("GET /groq/") + run.asr.requested("GET /openai/"), 0, "an engine not selected was asked");

    // A key the service refuses: the engine is not selected, and is no longer offered.
    assert_eq!(run.ui.ok("/set/data/selected_transcription_engine", Some(json!("OpenAI_Whisper"))), "Deepgram");
    assert_eq!(offered(), ["Deepgram", "Groq_Whisper", "SpeechCpp"]);
    assert_eq!(run.ui.ok("/get/data/selected_openai_whisper_model", None), Value::Null, "a failed check forgets the choice");
    assert_eq!(run.ui.ok("/get/data/openai_whisper_auth_key", None), "wrong", "and keeps the key");

    // An accepted key: selected, with its models.
    assert_eq!(run.ui.ok("/set/data/selected_transcription_engine", Some(json!("Groq_Whisper"))), "Groq_Whisper");
    assert_eq!(run.ui.ok("/get/data/selectable_groq_whisper_model_list", None), json!(["distil-whisper", "whisper-large-v3"]));
    run.ui.stop();
}

#[test]
fn a_key_deleted_while_its_engine_is_checked_does_not_come_back_with_the_old_key_s_models() {
    // RV-06 (`docs/spec/atomicity.md`): selecting an engine the start-up left unchecked asks its
    // service outside the credential lock, so a deletion of the key is not held up meanwhile.
    // What the service then found for the old key is not kept: the deletion decided that the
    // engine has no models and cannot be used.
    let run = start(json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "Deepgram",
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": KEY, "OpenAI_Whisper": null, "Custom_Whisper": null, "Deepgram": KEY },
        "SELECTED_DEEPGRAM_MODEL": "nova-3",
    }));
    let (open, gate) = std::sync::mpsc::channel();
    *run.asr.behaviour.compatible_models_gate.lock().unwrap() = Some(gate);
    let mark = run.ui.send("/set/data/selected_transcription_engine", Some(json!("Groq_Whisper")));
    eventually("Groq asked for its models", || run.asr.requested("GET /groq/") >= 1);
    assert_eq!(run.ui.ok("/delete/data/groq_whisper_auth_key", None), Value::Null);
    open.send(()).unwrap();
    let answer = run.ui.wait_endpoint(mark, "/set/data/selected_transcription_engine");
    assert_eq!(answer["status"], 200, "{answer}");

    assert_eq!(run.ui.ok("/get/data/groq_whisper_auth_key", None), Value::Null);
    assert_eq!(run.ui.ok("/get/data/selectable_groq_whisper_model_list", None), json!([]), "the old key's models came back");
    assert_eq!(run.ui.ok("/get/data/selected_groq_whisper_model", None), Value::Null);
    let offered = run.ui.ok("/get/data/selectable_transcription_engines", None);
    assert!(!offered.as_array().unwrap().contains(&json!("Groq_Whisper")), "Groq is offered without a key: {offered}");
    run.ui.stop();
}

#[test]
fn a_saved_google_engine_loads_as_none_and_google_is_not_offered() {
    // A config.json of 0.4 or earlier with the retired Google web speech engine.
    let run = start(json!({ "SELECTED_TRANSCRIPTION_ENGINE": "Google", "LOCAL_ASR_MIGRATION": 2 }));
    assert_eq!(run.ui.ok("/get/data/selected_transcription_engine", None), Value::Null, "the user chooses again");
    let offered = run.ui.ok("/get/data/selectable_transcription_engines", None);
    assert!(!offered.as_array().unwrap().contains(&json!("Google")), "{offered}");
    assert_eq!(offered, json!(["SpeechCpp"]), "no key saved: only the local engine is ready");
    // Google cannot be chosen again.
    let answer = run.ui.request("/set/data/selected_transcription_engine", Some(json!("Google")));
    assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "VALIDATION_CONFIG_VALUE_INVALID"));
    assert_eq!(answer["result"]["data"], Value::Null);
    // A switch asks for an engine, as on a first start, and sends nothing anywhere.
    let answer = run.ui.request("/set/enable/transcription_send", None);
    assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "TRANSCRIPTION_ENGINE_NOT_SELECTED"));
    assert!(run.asr.requests.lock().unwrap().is_empty(), "nothing was sent");
    // Another engine can be chosen and is kept.
    assert_eq!(run.ui.ok("/set/data/selected_transcription_engine", Some(json!("SpeechCpp"))), "SpeechCpp");
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["SELECTED_TRANSCRIPTION_ENGINE"], "SpeechCpp");
    run.ui.stop();

    // Left as it loaded, the file no longer names Google.
    let run = start(json!({ "SELECTED_TRANSCRIPTION_ENGINE": "Google", "LOCAL_ASR_MIGRATION": 2 }));
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["SELECTED_TRANSCRIPTION_ENGINE"], Value::Null);
    run.ui.stop();
}

#[test]
fn shutdown_stops_every_capture() {
    let run = start(cloud());
    run.ui.ok("/set/enable/transcription_send", None);
    run.ui.ok("/set/enable/check_speaker_threshold", None);
    assert_eq!((run.capture.running(Source::Mic), run.capture.running(Source::Speaker)), (1, 1));
    run.ui.ok("/run/shutdown", None);
    eventually("every capture stopped", || run.capture.running(Source::Mic) + run.capture.running(Source::Speaker) == 0);
    run.ui.stop();
}

#[test]
fn losing_the_only_speaker_before_the_first_monitor_pass_stops_listening() {
    let run = start_with(cloud(), windows(&[], None, &[("Speakers", "{s}")], Some("{s}")));
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    eventually("speaker opened", || run.capture.running(Source::Speaker) == 1);
    let mark = run.ui.lines().len();
    // No simulated read failure: the list notification alone must stop capture.
    run.audio.set(windows(&[], None, &[], None));
    run.audio.event(Topology::DeviceChanged);
    eventually("speaker stopped", || run.capture.running(Source::Speaker) == 0);
    run.audio.settle();
    assert_eq!(run.ui.on(mark, "/run/selectable_speaker_device_list").len(), 1);
    assert_eq!(run.ui.wait_endpoint(mark, "/set/disable/transcription_receive")["result"], false);
    run.ui.stop();
}

#[test]
fn the_first_monitor_pass_reports_an_unchanged_speaker_once_and_keeps_listening() {
    let run = start_with(cloud(), windows(&[], None, &[("Speakers", "{s}")], Some("{s}")));
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    eventually("speaker opened", || run.capture.running(Source::Speaker) == 1);
    let mark = run.ui.lines().len();
    run.audio.settle();
    assert_eq!(run.ui.on(mark, "/run/selectable_speaker_device_list").len(), 1);
    assert!(run.ui.on(mark, "/set/disable/transcription_receive").is_empty());
    assert_eq!(run.capture.running(Source::Speaker), 1);
    run.ui.stop();
}

#[test]
fn a_manual_mic_that_does_not_open_never_tries_a_second_device() {
    let run = start(cloud());
    run.ui.ok("/set/disable/auto_mic_select", None);
    run.capture.refuse("{a}");
    let mark = run.ui.send("/set/enable/transcription_send", None);
    assert_eq!(run.ui.wait_endpoint(mark, "/set/enable/transcription_send")["result"], false);
    assert!(run.capture.opened().is_empty());
    assert_eq!(run.ui.ok("/get/data/selected_mic_device", None), "Mic A");
    run.ui.stop();
}

#[test]
fn captured_mic_audio_triggers_a_phrase_without_opening_a_volume_meter() {
    let run = start(cloud_and(json!({"SEND_MESSAGE_TO_VRC": true})));
    common::fake_capture::apply_mic_level_workflow(&run.ui);
    assert!(run.capture.opened().is_empty());
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.capture.hear(Source::Mic, &[quiet(100), speech(200)]);
    assert_eq!(run.chatbox_text(Duration::from_secs(4)).as_deref(), Some("level"));
    assert_eq!(run.chatbox_text(Duration::from_millis(300)), None);
    run.ui.stop();
}
